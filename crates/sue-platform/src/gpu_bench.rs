//! What this machine's GPUs can do for a picture program, measured: the
//! adapters wgpu offers and the limits that matter, and how long a GPU
//! takes to lay layers over each other, to take pixels up and to give
//! them back. Benchmarks, ignored by default; run them in a release
//! build:
//!
//! ```text
//! cargo test --release -p sue-platform gpu_bench -- --ignored --nocapture --test-threads 1
//! ```
//!
//! The compositing pass is a stand in for a GPU compositor, not one: every
//! layer covers every pixel (the worst case; a real one passes over the
//! tiles a layer leaves clear, as the CPU compositor does), and the blend
//! is the CPU compositor's formula for Normal, with every fifth layer
//! laid by Overlay, in straight alpha.

use crate::time::Instant;

use crate::gpu::{GpuContext, GpuPreference, device_kind};

/// The layers the pass reads, side by side in one texture array; layer
/// `i` of a stack reads slot `i % SLOTS`.
const SLOTS: u32 = 8;

const COMPOSITE_WGSL: &str = r"
struct Info {
    origin: vec2<i32>,
    count: u32,
    pad: u32,
    // x: blend (0 Normal, 1 Overlay), y: opacity in thousandths.
    layers: array<vec4<u32>, 128>,
};

@group(0) @binding(0) var pixels: texture_2d_array<f32>;
@group(0) @binding(1) var<uniform> info: Info;
// Each layer's settings, one texel a layer: x blend, y opacity.
@group(0) @binding(2) var settings: texture_2d<u32>;

@vertex
fn cover(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    var spots = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(spots[corner], 0.0, 1.0);
}

fn overlay(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
    let low = 2.0 * b * s;
    let high = 1.0 - 2.0 * (1.0 - b) * (1.0 - s);
    return select(high, low, b <= vec3<f32>(0.5));
}

fn lay(back: vec4<f32>, front: vec4<f32>, mode: u32) -> vec4<f32> {
    let a_s = front.a;
    let a_b = back.a;
    if (a_s <= 0.0) {
        return back;
    }
    let a = a_s + a_b * (1.0 - a_s);
    var mixed = front.rgb;
    if (mode == 1u && a_b > 0.0) {
        mixed = overlay(back.rgb, front.rgb);
    }
    let shown = (1.0 - a_b) * front.rgb + a_b * mixed;
    let pre = a_s * shown + a_b * back.rgb * (1.0 - a_s);
    return vec4<f32>(clamp(pre / a, vec3<f32>(0.0), vec3<f32>(1.0)), min(a, 1.0));
}

@fragment
fn composite(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy) + info.origin;
    var color = vec4<f32>(1.0, 1.0, 1.0, 1.0);
    for (var i = 0u; i < info.count; i = i + 1u) {
        let layer = textureLoad(settings, vec2<i32>(i32(i), 0), 0);
        var front = textureLoad(pixels, p, i32(i % 8u), 0);
        front.a = front.a * f32(layer.y) / 1000.0;
        color = lay(color, front, layer.x);
    }
    return color;
}
";

/// The pass's shader. `SUE_GPU_VARIANT=uniform` reads each layer's
/// settings from an array in the uniform buffer instead of a texture:
/// Direct3D's old shader compiler (FXC, what wgpu uses when no
/// `dxcompiler.dll` is found) makes that loop over ten times slower.
fn shader_text() -> String {
    let variant = std::env::var("SUE_GPU_VARIANT").unwrap_or_default();
    if variant == "uniform" {
        return COMPOSITE_WGSL.replace(
            "textureLoad(settings, vec2<i32>(i32(i), 0), 0)",
            "info.layers[i]",
        );
    }
    COMPOSITE_WGSL.to_owned()
}

/// Waits until the GPU has done everything submitted.
fn finish(gpu: &GpuContext) {
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
}

/// The median and the worst of `runs` timings of `work`, in milliseconds.
fn timed(runs: usize, mut work: impl FnMut()) -> (f64, f64) {
    let mut times: Vec<f64> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            work();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    (times[times.len() / 2], times[times.len() - 1])
}

fn layer_bytes(width: u32, height: u32, slot: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        for x in 0..width {
            let band = (x + y + slot * 300) % 900 < 400;
            let v = ((x * 7 + y * 3 + slot * 50) % 256) as u8;
            bytes.extend_from_slice(&[v, 255 - v, (slot * 30) as u8, if band { 200 } else { 0 }]);
        }
    }
    bytes
}

#[test]
#[ignore = "prints this machine's GPUs as wgpu sees them"]
fn gpu_bench_facts() {
    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
    for adapter in adapters {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let features = adapter.features();
        let downlevel = adapter.get_downlevel_capabilities();
        println!(
            "{} | {} GPU | {:?} | driver {} {}",
            info.name,
            device_kind(info.device_type),
            info.backend,
            info.driver,
            info.driver_info
        );
        println!(
            "  max 2D texture {} px, array layers {}, buffer {} MB, storage binding {} MB, \
             bind groups {}, sampled textures a stage {}, workgroup storage {} KB, color \
             attachment bytes a sample {}",
            limits.max_texture_dimension_2d,
            limits.max_texture_array_layers,
            limits.max_buffer_size >> 20,
            limits.max_storage_buffer_binding_size >> 20,
            limits.max_bind_groups,
            limits.max_sampled_textures_per_shader_stage,
            limits.max_compute_workgroup_storage_size >> 10,
            limits.max_color_attachment_bytes_per_sample,
        );
        println!(
            "  compute {}, view formats {}, webgpu compliant {}, timestamps {}, f32 filterable {}, \
             f16 shaders {}, binding arrays {}",
            downlevel
                .flags
                .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS),
            downlevel.flags.contains(wgpu::DownlevelFlags::VIEW_FORMATS),
            downlevel.is_webgpu_compliant(),
            features.contains(wgpu::Features::TIMESTAMP_QUERY),
            features.contains(wgpu::Features::FLOAT32_FILTERABLE),
            features.contains(wgpu::Features::SHADER_F16),
            features.contains(wgpu::Features::TEXTURE_BINDING_ARRAY),
        );
    }
    match GpuContext::headless() {
        Ok(gpu) => println!("headless device for tests: {}", gpu.adapter_label()),
        Err(error) => println!("no headless device: {error}"),
    }
}

/// Everything the compositing pass needs on one device.
struct Pass {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    info: wgpu::Buffer,
}

fn composite_pass(gpu: &GpuContext, layers: &wgpu::Texture, format: wgpu::TextureFormat) -> Pass {
    let device = &gpu.device;
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bench-composite"),
        source: wgpu::ShaderSource::Wgsl(shader_text().into()),
    });
    let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bench-composite"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bench-composite"),
        bind_group_layouts: &[Some(&inputs)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bench-composite"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("cover"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("composite"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let info = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bench-composite"),
        size: 16 + 128 * 16,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let view = layers.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let settings = texture(
        gpu,
        [128, 1],
        1,
        wgpu::TextureFormat::Rgba32Uint,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    let settings_bytes: Vec<u8> = info_bytes([0, 0], 0)[16..].to_vec();
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &settings,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &settings_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(128 * 16),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 128,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let settings_view = settings.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bench-composite"),
        layout: &inputs,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: info.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&settings_view),
            },
        ],
    });
    Pass {
        pipeline,
        group,
        info,
    }
}

fn info_bytes(origin: [i32; 2], count: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(16 + 128 * 16);
    bytes.extend_from_slice(&origin[0].to_le_bytes());
    bytes.extend_from_slice(&origin[1].to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    for i in 0..128_u32 {
        let mode = u32::from(i % 5 == 4);
        for word in [mode, 800, 0, 0] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
    }
    bytes
}

fn texture(
    gpu: &GpuContext,
    size: [u32; 2],
    layers: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn write(
    gpu: &GpuContext,
    texture: &wgpu::Texture,
    origin: [u32; 3],
    size: [u32; 2],
    bytes: &[u8],
) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: origin[0],
                y: origin[1],
                z: origin[2],
            },
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size[0] * 4),
            rows_per_image: Some(size[1]),
        },
        wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
    );
}

/// Reads `size` pixels of `texture` (4 bytes each) back to the CPU.
fn read_back(gpu: &GpuContext, texture: &wgpu::Texture, size: [u32; 2]) -> Vec<u8> {
    let [width, height] = size;
    let unpadded = width * 4;
    let padded =
        unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bench-readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    finish(gpu);
    let mut out = Vec::with_capacity((unpadded * height) as usize);
    if let Ok(mapped) = buffer.get_mapped_range(..) {
        for row in mapped.chunks(padded as usize) {
            out.extend_from_slice(&row[..unpadded as usize]);
        }
    }
    buffer.unmap();
    out
}

#[test]
#[ignore = "a benchmark of compositing, uploads and readback on each GPU"]
fn gpu_bench_composite() {
    let size = [4000_u32, 3000];
    let only = std::env::var("SUE_GPU").unwrap_or_default();
    for preference in [GpuPreference::Discrete, GpuPreference::Integrated] {
        if !only.is_empty() && !format!("{preference:?}").eq_ignore_ascii_case(&only) {
            continue;
        }
        let Ok(gpu) = GpuContext::headless_on(preference) else {
            println!("{preference:?}: no device");
            continue;
        };
        println!("== {}", gpu.adapter_label());
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let copy = wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC;
        let layers = texture(
            &gpu,
            size,
            SLOTS,
            format,
            wgpu::TextureUsages::TEXTURE_BINDING | copy,
        );
        let whole: Vec<Vec<u8>> = (0..SLOTS)
            .map(|slot| layer_bytes(size[0], size[1], slot))
            .collect();
        let (median, worst) = timed(5, || {
            write(&gpu, &layers, [0, 0, 0], size, &whole[0]);
            finish(&gpu);
        });
        println!(
            "upload one whole 4000x3000 layer (48 MB): median {median:.2} ms, worst {worst:.2} ms"
        );
        for (slot, bytes) in whole.iter().enumerate() {
            write(&gpu, &layers, [0, 0, slot as u32], size, bytes);
        }
        finish(&gpu);
        let tile = vec![128_u8; 64 * 64 * 4];
        for count in [1_u32, 16, 100] {
            let start = Instant::now();
            for i in 0..count {
                write(
                    &gpu,
                    &layers,
                    [(i % 60) * 64, (i / 60) * 64, 0],
                    [64, 64],
                    &tile,
                );
            }
            let queued = start.elapsed().as_secs_f64() * 1000.0;
            finish(&gpu);
            let done = start.elapsed().as_secs_f64() * 1000.0;
            println!("upload {count} tiles of 64x64: CPU {queued:.3} ms, done {done:.3} ms");
        }
        let target = texture(
            &gpu,
            size,
            1,
            format,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let pass = composite_pass(&gpu, &layers, format);
        let run = |count: u32, rect: [u32; 4]| {
            gpu.queue
                .write_buffer(&pass.info, 0, &info_bytes([0, 0], count));
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut render = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("bench-composite"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                render.set_pipeline(&pass.pipeline);
                render.set_bind_group(0, Some(&pass.group), &[]);
                // The rectangle only: the viewport moves the triangle there
                // and the scissor keeps it in.
                render.set_viewport(
                    rect[0] as f32,
                    rect[1] as f32,
                    (rect[2] - rect[0]) as f32,
                    (rect[3] - rect[1]) as f32,
                    0.0,
                    1.0,
                );
                render.set_scissor_rect(rect[0], rect[1], rect[2] - rect[0], rect[3] - rect[1]);
                render.draw(0..3, 0..1);
            }
            gpu.queue.submit([encoder.finish()]);
            finish(&gpu);
        };
        // The shader reads `origin` + its pixel; with the viewport moved,
        // its pixel is already the picture pixel.
        let (empty, _) = timed(10, || run(0, [0, 0, 1, 1]));
        println!("an empty pass, submitted and waited for: {empty:.3} ms");
        // One layer over the whole picture, to guess what a run would
        // take: a pass that holds the GPU for seconds makes the system
        // reset it (the device is lost), so those are left out.
        let (one, _) = timed(3, || run(1, [0, 0, 4000, 3000]));
        for count in [1_u32, 20, 25, 100] {
            for (name, rect) in [
                ("whole 4000x3000", [0, 0, 4000, 3000]),
                ("screen 2560x1440", [700, 700, 3260, 2140]),
                ("dirty 512x512", [1000, 1000, 1512, 1512]),
            ] {
                let area = f64::from((rect[2] - rect[0]) * (rect[3] - rect[1])) / 12e6;
                let guess = one * f64::from(count) * area;
                if guess > 700.0 {
                    println!(
                        "composite {count:>3} layers, {name:<17}: left out, about {guess:.0} ms in one pass"
                    );
                    continue;
                }
                let (median, worst) = timed(9, || run(count, rect));
                println!(
                    "composite {count:>3} layers, {name:<17}: median {median:>7.3} ms, worst {worst:>7.3} ms"
                );
            }
        }
        for side in [[1600_u32, 1200], [4000, 3000]] {
            let (median, worst) = timed(5, || {
                let _ = read_back(&gpu, &target, side);
            });
            println!(
                "read back {}x{} (RGBA8): median {median:.2} ms, worst {worst:.2} ms",
                side[0], side[1]
            );
        }
    }
}

#[test]
#[ignore = "a benchmark of drawing the canvas through egui while the view moves"]
fn gpu_bench_canvas_draw() {
    use crate::paint::{EguiPainter, TextureUpload};
    let only = std::env::var("SUE_GPU").unwrap_or_default();
    for preference in [GpuPreference::Discrete, GpuPreference::Integrated] {
        if !only.is_empty() && !format!("{preference:?}").eq_ignore_ascii_case(&only) {
            continue;
        }
        let Ok(gpu) = GpuContext::headless_on(preference) else {
            continue;
        };
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut painter = EguiPainter::new(&gpu, format);
        let size = [4000_u32, 3000];
        let pixels = layer_bytes(size[0], size[1], 1);
        let start = Instant::now();
        let texture = painter
            .texture(1, 1, size, 4, &pixels, false)
            .expect("a texture");
        finish(&gpu);
        println!(
            "== {}: first upload of a 4000x3000 canvas with its mip chain {:.2} ms",
            gpu.adapter_label(),
            start.elapsed().as_secs_f64() * 1000.0
        );
        let screen = [2560_u32, 1440];
        let target = texture_2d(&gpu, screen, format);
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(screen[0] as f32, screen[1] as f32),
        );
        for (name, zoom) in [("fit (0.4)", 0.4_f32), ("100%", 1.0), ("400%", 4.0)] {
            let mut times = Vec::new();
            let mut cpu = Vec::new();
            for frame in 0..30 {
                let angle = frame as f32 * 0.03;
                let raw = egui::RawInput {
                    screen_rect: Some(rect),
                    ..egui::RawInput::default()
                };
                let output = ctx.run_ui(raw, |ui| {
                    let center = rect.center() + egui::vec2(frame as f32 * 5.0, 0.0);
                    let (sin, cos) = angle.sin_cos();
                    let half = egui::vec2(size[0] as f32, size[1] as f32) * zoom / 2.0;
                    let mut mesh = egui::Mesh::with_texture(texture);
                    for (corner, uv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                        .into_iter()
                        .zip([[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
                    {
                        let x = corner.0 * half.x;
                        let y = corner.1 * half.y;
                        mesh.vertices.push(egui::epaint::Vertex {
                            pos: center + egui::vec2(x * cos - y * sin, x * sin + y * cos),
                            uv: egui::pos2(uv[0], uv[1]),
                            color: egui::Color32::WHITE,
                        });
                    }
                    mesh.indices = vec![0, 1, 2, 0, 2, 3];
                    ui.painter().add(egui::Shape::mesh(mesh));
                });
                let start = Instant::now();
                painter.paint(
                    &ctx,
                    &view,
                    screen,
                    egui::Color32::GRAY,
                    output.shapes,
                    output.textures_delta,
                    output.pixels_per_point,
                );
                let queued = start.elapsed().as_secs_f64() * 1000.0;
                finish(&gpu);
                cpu.push(queued);
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(f64::total_cmp);
            cpu.sort_by(f64::total_cmp);
            println!(
                "draw the canvas turned and moved at {name}, 2560x1440: median {:.3} ms (CPU {:.3} ms), worst {:.3} ms",
                times[times.len() / 2],
                cpu[cpu.len() / 2],
                times[times.len() - 1]
            );
        }
    }
}

fn texture_2d(gpu: &GpuContext, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    texture(
        gpu,
        size,
        1,
        format,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    )
}

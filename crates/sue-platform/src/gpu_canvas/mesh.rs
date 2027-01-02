//! Triangles drawn into a layer's pages on the GPU, with no readback: a
//! 3D layer shown while something on it is dragged.
//!
//! A mesh program (its text from the picture engine, after
//! [`MESH_PRELUDE`]) runs in up to five passes over a rectangle of the
//! canvas, each into textures kept for the next drag frame:
//!
//! 1. `shadow_vertex` and `shadow_fragment`: the model as its light sees
//!    it, the nearest surface to the light (the greatest depth wins),
//!    into the shadow map (when the job asks for one);
//! 2. `mesh_vertex` and `mesh_fragment`: the model as the camera sees it,
//!    nearest first, into three surface targets (`g_surface`, half
//!    floats; `g_depth`, one full float; `g_color`, bytes);
//! 3. `guide_vertex` and `guide_fragment`: lines lying on the surface,
//!    one quad each, the most ink wins (when the job has any);
//! 4. `edge_fragment`: where lines are, and what else the finish reads
//!    round each pixel, over the whole rectangle, four half floats a
//!    pixel (`g_edge`);
//! 5. `finish_fragment`: the layer's straight RGBA.
//!
//! The finished rectangle is copied square by square into the color
//! pages the job names, which the composite program reads like any
//! layer's. Nothing in the job names a GPU library.

use std::collections::HashMap;

use super::{CanvasGpuError, GpuCanvas, PAGE, Page, PageKind, place};

/// What a mesh program draws, as plain data (see the module).
#[derive(Clone, Copy, Debug)]
pub struct MeshJob<'a> {
    /// The canvas pixels drawn, `[x0, y0, x1, y1]`; the passes see
    /// pixels from the rectangle's corner (`@builtin(position)`).
    pub rect: [u32; 4],
    /// A number for the vertices, indices, guides and relief below: a job
    /// with the last one's number has the very same, which are on the GPU
    /// already (0: ones that come once).
    pub solid: u64,
    /// Floats a vertex takes, a multiple of 4: the vertex entry points
    /// read them as `vec4<f32>` at locations 0, 1, and on.
    pub stride: u32,
    /// The vertices, `stride` floats each.
    pub vertices: &'a [f32],
    /// Three a triangle.
    pub indices: &'a [u32],
    /// Lines on the surface, two `vec4<f32>` each (locations 0 and 1 of
    /// `guide_vertex`, one quad of six vertices a line).
    pub guides: &'a [[f32; 8]],
    /// The program's parameters, at most [`MESH_PARAMS`].
    pub params: &'a [[f32; 4]],
    /// The side of the shadow map, or `None` for no shadow pass.
    pub shadow: Option<u32>,
    /// A table of floats the program reads (`relief_map`), its width and
    /// height and its values row by row.
    pub relief: Option<([u32; 2], &'a [f32])>,
    /// The canvas squares (in pages from the canvas's corner) copied into
    /// these color pages.
    pub pages: &'a [([u32; 2], Page)],
}

/// How many `vec4<f32>` parameters a mesh program may have.
pub const MESH_PARAMS: usize = 64;

/// What a mesh program may use, ahead of its own text.
pub const MESH_PRELUDE: &str = r"
@group(0) @binding(0) var<uniform> params: array<vec4<f32>, 64>;
@group(0) @binding(1) var shadow_map: texture_2d<f32>;
@group(0) @binding(2) var relief_map: texture_2d<f32>;
@group(0) @binding(3) var g_surface: texture_2d<f32>;
@group(0) @binding(4) var g_depth: texture_2d<f32>;
@group(0) @binding(5) var g_color: texture_2d<f32>;
@group(0) @binding(6) var g_guide: texture_2d<f32>;
@group(0) @binding(7) var g_edge: texture_2d<f32>;

struct SurfaceOut {
    @location(0) surface: vec4<f32>,
    @location(1) depth: vec4<f32>,
    @location(2) color: vec4<f32>,
}

@vertex
fn fullscreen_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}
";

/// The formats of the passes' targets.
const SURFACE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH_OUT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const GUIDE: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;
const EDGE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SHADOW: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const RELIEF: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// The five pipelines of one mesh program.
pub(super) struct Programs {
    shadow: wgpu::RenderPipeline,
    mesh: wgpu::RenderPipeline,
    guide: wgpu::RenderPipeline,
    edge: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
}

/// The textures the passes draw into, kept from frame to frame and made
/// larger when a rectangle needs more.
struct Targets {
    size: [u32; 2],
    surface: wgpu::Texture,
    depth_out: wgpu::Texture,
    color: wgpu::Texture,
    guide: wgpu::Texture,
    edge: wgpu::Texture,
    out: wgpu::Texture,
    depth: wgpu::Texture,
}

/// What the mesh passes keep on a [`GpuCanvas`].
pub(super) struct MeshState {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    programs: HashMap<u64, Programs>,
    making: HashMap<u64, std::sync::mpsc::Receiver<Result<Programs, CanvasGpuError>>>,
    targets: Option<Targets>,
    shadow: Option<(u32, wgpu::Texture, wgpu::Texture)>,
    /// The data of the last job with a number.
    solid: Option<(u64, Solid)>,
    /// One pixel of each format, bound where a pass draws into the
    /// texture itself.
    dummies: HashMap<wgpu::TextureFormat, wgpu::Texture>,
}

/// What a mesh is drawn from, on the GPU.
#[derive(Clone)]
struct Solid {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    guides: Option<wgpu::Buffer>,
    relief: Option<wgpu::Texture>,
}

impl Solid {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, job: &MeshJob<'_>) -> Self {
        use wgpu::util::DeviceExt;
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let vertex = wgpu::BufferUsages::VERTEX;
        Self {
            vertices: buffer("sue-mesh-vertices", &bytes_of(job.vertices), vertex),
            indices: buffer(
                "sue-mesh-indices",
                &words_of(job.indices, |index| index.to_le_bytes()),
                wgpu::BufferUsages::INDEX,
            ),
            guides: (!job.guides.is_empty()).then(|| {
                let lines = bytes_of(job.guides.as_flattened());
                buffer("sue-mesh-guides", &lines, vertex)
            }),
            relief: job.relief.map(|(size, values)| {
                let made = texture(
                    device,
                    size,
                    RELIEF,
                    wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                );
                queue.write_texture(
                    made.as_image_copy(),
                    &bytes_of(values),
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
                made
            }),
        }
    }
}

/// `values` as the GPU reads them.
fn words_of<T: Copy>(values: &[T], word: impl Fn(T) -> [u8; 4]) -> Vec<u8> {
    let mut bytes = vec![0; values.len() * 4];
    for (to, value) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        *to = word(*value);
    }
    bytes
}

fn bytes_of(values: &[f32]) -> Vec<u8> {
    words_of(values, f32::to_le_bytes)
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sue-mesh"),
        size: wgpu::Extent3d {
            width: size[0].max(1),
            height: size[1].max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// A target the passes draw into and read.
fn target(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
    texture(
        device,
        size,
        format,
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
    )
}

impl MeshState {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let read = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        entries.extend((1..=7).map(read));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sue-mesh"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sue-mesh"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let dummies = [SHADOW, SURFACE, COLOR, GUIDE, EDGE, DEPTH_OUT]
            .into_iter()
            .map(|format| {
                (
                    format,
                    texture(device, [1, 1], format, wgpu::TextureUsages::TEXTURE_BINDING),
                )
            })
            .collect();
        Self {
            layout,
            pipeline_layout,
            programs: HashMap::new(),
            making: HashMap::new(),
            targets: None,
            shadow: None,
            solid: None,
            dummies,
        }
    }
}

/// Makes the pipelines of mesh program `source` (vertices of `stride`
/// floats).
fn make_programs(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
    stride: u32,
) -> Result<Programs, CanvasGpuError> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let text = format!("{MESH_PRELUDE}\n{source}");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sue-mesh"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let attributes: Vec<wgpu::VertexAttribute> = (0..stride / 4)
        .map(|location| wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: u64::from(location) * 16,
            shader_location: location,
        })
        .collect();
    let vertices = [Some(wgpu::VertexBufferLayout {
        array_stride: u64::from(stride) * 4,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &attributes,
    })];
    let line_attributes = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x4,
            offset: 16,
            shader_location: 1,
        },
    ];
    let lines = [Some(wgpu::VertexBufferLayout {
        array_stride: 32,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &line_attributes,
    })];
    let pipeline = |vertex: &str,
                    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
                    fragment: &str,
                    targets: &[Option<wgpu::ColorTargetState>],
                    depth: Option<wgpu::CompareFunction>| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sue-mesh"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets,
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth.map(|compare| wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(compare),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let plain = |format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let most = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Max,
    };
    let programs = Programs {
        shadow: pipeline(
            "shadow_vertex",
            &vertices,
            "shadow_fragment",
            &[plain(SHADOW)],
            Some(wgpu::CompareFunction::Greater),
        ),
        mesh: pipeline(
            "mesh_vertex",
            &vertices,
            "mesh_fragment",
            &[plain(SURFACE), plain(DEPTH_OUT), plain(COLOR)],
            Some(wgpu::CompareFunction::Less),
        ),
        guide: pipeline(
            "guide_vertex",
            &lines,
            "guide_fragment",
            &[Some(wgpu::ColorTargetState {
                format: GUIDE,
                blend: Some(wgpu::BlendState {
                    color: most,
                    alpha: most,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            None,
        ),
        edge: pipeline(
            "fullscreen_vertex",
            &[],
            "edge_fragment",
            &[plain(EDGE)],
            None,
        ),
        finish: pipeline(
            "fullscreen_vertex",
            &[],
            "finish_fragment",
            &[plain(OUT)],
            None,
        ),
    };
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(CanvasGpuError::Program(error.to_string()));
    }
    Ok(programs)
}

/// `view` drawn into, cleared to `clear` first.
fn attach(
    view: &wgpu::TextureView,
    clear: wgpu::Color,
) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(clear),
            store: wgpu::StoreOp::Store,
        },
    })
}

/// `view` as the depth of a pass, cleared to `clear` first.
fn depth_attach(
    view: &wgpu::TextureView,
    clear: f32,
) -> Option<wgpu::RenderPassDepthStencilAttachment<'_>> {
    Some(wgpu::RenderPassDepthStencilAttachment {
        view,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(clear),
            store: wgpu::StoreOp::Discard,
        }),
        stencil_ops: None,
    })
}

impl GpuCanvas {
    /// See [`super::CanvasGpu::mesh_ready`].
    pub(super) fn mesh_program_ready(
        &mut self,
        key: u64,
        source: &str,
        stride: u32,
    ) -> Result<bool, CanvasGpuError> {
        self.check()?;
        let device = self.device.clone();
        let state = self.mesh.get_or_insert_with(|| MeshState::new(&device));
        if state.programs.contains_key(&key) {
            return Ok(true);
        }
        if cfg!(target_arch = "wasm32") {
            let made = make_programs(&device, &state.pipeline_layout, source, stride)?;
            state.programs.insert(key, made);
            return Ok(true);
        }
        if let Some(making) = state.making.get(&key) {
            return match making.try_recv() {
                Ok(made) => {
                    state.making.remove(&key);
                    state.programs.insert(key, made?);
                    Ok(true)
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => Ok(false),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    state.making.remove(&key);
                    Err(CanvasGpuError::Lost)
                }
            };
        }
        // On a thread of its own; the web has none for wgpu (its objects
        // stay on the page's thread), so it is made there and then.
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (send, receive) = std::sync::mpsc::channel();
            let (layout, text, there) = (
                state.pipeline_layout.clone(),
                source.to_owned(),
                device.clone(),
            );
            let started = std::thread::Builder::new()
                .name("sue-mesh-program".to_owned())
                .spawn(move || {
                    let _ = send.send(make_programs(&there, &layout, &text, stride));
                });
            if started.is_ok() {
                state.making.insert(key, receive);
                return Ok(false);
            }
        }
        let made = make_programs(&device, &state.pipeline_layout, source, stride)?;
        state.programs.insert(key, made);
        Ok(true)
    }

    /// See [`super::CanvasGpu::draw_mesh`].
    #[expect(
        clippy::too_many_lines,
        reason = "the five passes and the copies, in the order they run"
    )]
    pub(super) fn run_mesh(&mut self, key: u64, job: &MeshJob<'_>) -> Result<(), CanvasGpuError> {
        use wgpu::util::DeviceExt;
        self.check()?;
        let [x0, y0, x1, y1] = job.rect;
        if x1 <= x0 || y1 <= y0 || job.stride == 0 || !job.stride.is_multiple_of(4) {
            return Err(CanvasGpuError::Unknown);
        }
        if job.params.len() > MESH_PARAMS || !job.vertices.len().is_multiple_of(job.stride as usize)
        {
            return Err(CanvasGpuError::Unknown);
        }
        let size = [x1 - x0, y1 - y0];
        let device = self.device.clone();
        let queue = self.queue.clone();
        let flushed = !self.waiting.is_empty();
        if flushed {
            self.flush();
        }
        let state = self.mesh.get_or_insert_with(|| MeshState::new(&device));
        if !state.programs.contains_key(&key) {
            return Err(CanvasGpuError::Unknown);
        }
        // Targets large enough, kept for the next frame.
        if state
            .targets
            .as_ref()
            .is_none_or(|t| t.size[0] < size[0] || t.size[1] < size[1])
        {
            let grown = state
                .targets
                .as_ref()
                .map_or(size, |t| [t.size[0].max(size[0]), t.size[1].max(size[1])]);
            state.targets = Some(Targets {
                size: grown,
                surface: target(&device, grown, SURFACE),
                depth_out: target(&device, grown, DEPTH_OUT),
                color: target(&device, grown, COLOR),
                guide: target(&device, grown, GUIDE),
                edge: target(&device, grown, EDGE),
                out: target(&device, grown, OUT),
                depth: texture(
                    &device,
                    grown,
                    DEPTH,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
            });
        }
        if let Some(side) = job.shadow
            && state.shadow.as_ref().is_none_or(|(s, _, _)| *s != side)
        {
            state.shadow = Some((
                side,
                target(&device, [side, side], SHADOW),
                texture(
                    &device,
                    [side, side],
                    DEPTH,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                ),
            ));
        }
        let Some(targets) = state.targets.as_ref() else {
            return Err(CanvasGpuError::Unknown);
        };
        let programs = &state.programs[&key];
        let mut params = vec![[0.0_f32; 4]; MESH_PARAMS];
        params[..job.params.len()].copy_from_slice(job.params);
        let params = bytes_of(params.as_flattened());
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("sue-mesh-params"),
            contents: &params,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let solid = match &state.solid {
            Some((number, solid)) if *number == job.solid => solid.clone(),
            _ => {
                let solid = Solid::new(&device, &queue, job);
                state.solid = (job.solid != 0).then(|| (job.solid, solid.clone()));
                solid
            }
        };
        let Solid {
            vertices,
            indices,
            guides,
            relief,
        } = &solid;
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let dummy = |format| view(&state.dummies[&format]);
        let shadow_view = state
            .shadow
            .as_ref()
            .filter(|_| job.shadow.is_some())
            .map_or_else(|| dummy(SHADOW), |(_, map, _)| view(map));
        let relief_view = relief.as_ref().map_or_else(|| dummy(SHADOW), view);
        let surface_view = view(&targets.surface);
        let depth_view_out = view(&targets.depth_out);
        let color_view = view(&targets.color);
        let guide_view = view(&targets.guide);
        let edge_view = view(&targets.edge);
        let out_view = view(&targets.out);
        let depth_view = view(&targets.depth);
        // Each pass reads all but what it draws into.
        let group =
            |shadow: &wgpu::TextureView,
             surface: &wgpu::TextureView,
             light: &wgpu::TextureView,
             color: &wgpu::TextureView,
             guide: &wgpu::TextureView,
             edge: &wgpu::TextureView| {
                let views = [shadow, &relief_view, surface, light, color, guide, edge];
                let mut entries = vec![wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                }];
                entries.extend(views.iter().enumerate().map(|(index, view)| {
                    wgpu::BindGroupEntry {
                        binding: index as u32 + 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    }
                }));
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("sue-mesh"),
                    layout: &state.layout,
                    entries: &entries,
                })
            };
        let (no_surface, no_color, no_guide, no_edge) =
            (dummy(SURFACE), dummy(COLOR), dummy(GUIDE), dummy(EDGE));
        let no_shadow = dummy(SHADOW);
        let no_depth = dummy(DEPTH_OUT);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sue-mesh"),
        });
        let count = job.indices.len() as u32;
        let region = |pass: &mut wgpu::RenderPass<'_>| {
            pass.set_viewport(0.0, 0.0, size[0] as f32, size[1] as f32, 0.0, 1.0);
            pass.set_scissor_rect(0, 0, size[0], size[1]);
        };
        let empty = wgpu::Color::TRANSPARENT;
        if let (Some(side), Some((_, map, depth))) = (job.shadow, state.shadow.as_ref()) {
            let bind = group(
                &no_shadow,
                &surface_view,
                &depth_view_out,
                &color_view,
                &guide_view,
                &edge_view,
            );
            let (map, depth) = (view(map), view(depth));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sue-mesh-shadow"),
                color_attachments: &[attach(
                    &map,
                    wgpu::Color {
                        r: -1.0e30,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                )],
                depth_stencil_attachment: depth_attach(&depth, 0.0),
                ..Default::default()
            });
            pass.set_viewport(0.0, 0.0, side as f32, side as f32, 0.0, 1.0);
            pass.set_pipeline(&programs.shadow);
            pass.set_bind_group(0, Some(&bind), &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, 0..1);
        }
        {
            let bind = group(
                &shadow_view,
                &no_surface,
                &no_depth,
                &no_color,
                &guide_view,
                &edge_view,
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sue-mesh-surface"),
                color_attachments: &[
                    attach(&surface_view, empty),
                    attach(&depth_view_out, empty),
                    attach(&color_view, empty),
                ],
                depth_stencil_attachment: depth_attach(&depth_view, 1.0),
                ..Default::default()
            });
            region(&mut pass);
            pass.set_pipeline(&programs.mesh);
            pass.set_bind_group(0, Some(&bind), &[]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, 0..1);
        }
        {
            let bind = group(
                &shadow_view,
                &surface_view,
                &depth_view_out,
                &color_view,
                &no_guide,
                &edge_view,
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sue-mesh-guides"),
                color_attachments: &[attach(&guide_view, empty)],
                ..Default::default()
            });
            region(&mut pass);
            if let Some(lines) = guides {
                pass.set_pipeline(&programs.guide);
                pass.set_bind_group(0, Some(&bind), &[]);
                pass.set_vertex_buffer(0, lines.slice(..));
                pass.draw(0..6, 0..job.guides.len() as u32);
            }
        }
        for (pipeline, into, label) in [
            (&programs.edge, &edge_view, "sue-mesh-edges"),
            (&programs.finish, &out_view, "sue-mesh-finish"),
        ] {
            let finishing = std::ptr::eq(into, &out_view);
            let bind = group(
                &shadow_view,
                &surface_view,
                &depth_view_out,
                &color_view,
                &guide_view,
                if finishing { &edge_view } else { &no_edge },
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[attach(into, empty)],
                ..Default::default()
            });
            region(&mut pass);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, Some(&bind), &[]);
            pass.draw(0..3, 0..1);
        }
        // The rectangle into the layer's pages, square by square.
        for (square, page) in job.pages {
            let (sx, sy) = (square[0] * PAGE, square[1] * PAGE);
            let (cx0, cy0) = (sx.max(x0), sy.max(y0));
            let (cx1, cy1) = ((sx + PAGE).min(x1), (sy + PAGE).min(y1));
            if cx1 <= cx0 || cy1 <= cy0 {
                continue;
            }
            let Some((pages, layer)) = self.color.texture_of(page.0) else {
                continue;
            };
            let ([px, py], _) = place(page.0);
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &targets.out,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: cx0 - x0,
                        y: cy0 - y0,
                        z: 0,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: pages,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: px + cx0 - sx,
                        y: py + cy0 - sy,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: cx1 - cx0,
                    height: cy1 - cy0,
                    depth_or_array_layers: 1,
                },
            );
        }
        let _ = PageKind::Color;
        queue.submit([encoder.finish()]);
        self.check()
    }

    /// Gives back what the mesh passes keep (their targets, shadow map and
    /// the last mesh) until the next job.
    pub(super) fn mesh_targets_done(&mut self) {
        if let Some(state) = self.mesh.as_mut() {
            state.targets = None;
            state.shadow = None;
            state.solid = None;
        }
    }

    /// Reads the finished rectangle of the last mesh job back, four
    /// bytes a pixel (for tests).
    pub(super) fn read_mesh_target(&mut self, size: [u32; 2]) -> Result<Vec<u8>, CanvasGpuError> {
        let texture = self
            .mesh
            .as_ref()
            .and_then(|state| state.targets.as_ref())
            .map(|targets| targets.out.clone())
            .ok_or(CanvasGpuError::Unknown)?;
        self.read_texture(&texture, [0, 0, size[0], size[1]])
    }
}

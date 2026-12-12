//! A filter run over a layer's pages on the GPU, into other pages, with
//! no readback: a filter's dialog previewed while a setting is dragged.
//!
//! A filter program (its text from the picture engine, after
//! [`FILTER_PRELUDE`]) runs in passes over the whole layer:
//!
//! 1. `filter_pass`, as many times as the job says (perhaps none): reads
//!    the layer's
//!    pixels (`source`, gathered from its pages, bytes) and what the pass
//!    before wrote (`across`, four 32 bit whole numbers a pixel, a
//!    `texture_2d<u32>`, which may hold the bits of floats; nothing for
//!    the first) and writes four; `params[63].x` is the pass's number,
//!    from 0;
//! 2. `filter_finish`: reads the last pass's `across` and `source` and
//!    writes the layer's straight RGBA, bytes.
//!
//! A job may be drawn in parts ([`super::CanvasGpu::draw_filter_part`]):
//! bands of rows of a pass, each submit at most [`SUBMIT_READS`] pixel
//! reads (from the reads a pixel the job names), so that none keeps even
//! an integrated GPU long: one of seconds has the system reset the GPU.
//! A call sends a share of such submits and the next sends more only
//! once the GPU is done with them, the share doubled while the GPU is
//! done with them soon and halved while it is late, so the screen waits
//! behind a frame's worth of the filter at most.
//!
//! The result is copied square by square into the color pages the job
//! names, which the composite program reads like any layer's. A table of
//! floats (`weights`, one row) is there for the program to read, a
//! blur's kernel say, and a byte a pixel of the layer (`mask`, read as 0
//! to 1) when the job gives one, a selection say; `params[62].x` is then
//! 1. Nothing in the job names a GPU library.

use std::collections::HashMap;

use super::{CanvasGpuError, GpuCanvas, PAGE, Page, place};

/// What a filter program does, as plain data (see the module).
#[derive(Clone, Copy, Debug)]
pub struct FilterJob<'a> {
    /// The layer's width and height in pixels; the passes see the
    /// layer's pixels (`@builtin(position)`).
    pub size: [u32; 2],
    /// The layer's pages, by their square (in pages from its corner);
    /// squares not named are clear.
    pub sources: &'a [([u32; 2], Page)],
    /// The program's parameters, at most [`FILTER_PARAMS`] less two (the
    /// last holds the pass's number, the one before it whether there is
    /// a mask).
    pub params: &'a [[f32; 4]],
    /// How many times `filter_pass` runs; with none, `filter_finish`
    /// does all the work (and `across` holds nothing).
    pub passes: u32,
    /// About how many pixels a pass reads for each pixel it writes, the
    /// most of any pass: what a part of the job drawn in parts costs.
    pub reads: u32,
    /// A row of floats the program reads (`weights`); at least one.
    pub weights: &'a [f32],
    /// The squares of the result copied into these color pages.
    pub pages: &'a [([u32; 2], Page)],
    /// A byte a pixel of the layer (`size`, rows from the top), by a
    /// number that stays the same while the bytes do, so they are sent
    /// to the GPU once.
    pub mask: Option<(u64, &'a [u8])>,
}

/// How many `vec4<f32>` parameters a filter program may have.
pub const FILTER_PARAMS: usize = 64;

/// What a filter program may use, ahead of its own text.
pub const FILTER_PRELUDE: &str = r"
@group(0) @binding(0) var<uniform> params: array<vec4<f32>, 64>;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var across: texture_2d<u32>;
@group(0) @binding(3) var weights: texture_2d<f32>;
@group(0) @binding(4) var mask: texture_2d<f32>;

@vertex
fn fullscreen_vertex(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
}
";

const SOURCE: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const ACROSS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
const OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const WEIGHTS: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// The most pixel reads one submit of a job drawn in parts takes: about
/// 15 ms on an integrated GPU for a straight blur, 30 ms turning round
/// (a read 0.15 to 0.3 ns on the Radeon in a Ryzen 7000).
pub const SUBMIT_READS: f64 = 1.0e8;
/// A call's share of submits is doubled when the GPU was done with the
/// last one within this many milliseconds of its sending (the frame's own
/// work after it counted in),
const SOON_MS: f64 = 30.0;
/// and halved when it took longer than this.
const LATE_MS: f64 = 70.0;

/// The two pipelines of one filter program.
pub(super) struct Programs {
    pass: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
}

/// The layer-sized textures the passes use, kept while a dialog is open.
struct Targets {
    size: [u32; 2],
    source: wgpu::Texture,
    /// As many as the job's passes need (none, one, or two each pass
    /// reading one and writing the other).
    across: Vec<wgpu::Texture>,
    out: wgpu::Texture,
}

/// What the filter passes keep on a [`GpuCanvas`].
pub(super) struct FilterState {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    programs: HashMap<u64, Programs>,
    making: HashMap<u64, std::sync::mpsc::Receiver<Result<Programs, CanvasGpuError>>>,
    targets: Option<Targets>,
    /// One pixel of `across`, bound where the first pass reads none.
    dummy: wgpu::Texture,
    /// One pixel of `mask`, bound when the job has none.
    no_mask: wgpu::Texture,
    /// The last job's mask, by its number.
    mask: Option<(u64, wgpu::Texture)>,
    /// The next pass (the job's passes for the finish) and row of the job
    /// being drawn in parts.
    progress: Option<[u32; 2]>,
    /// The part sent and not yet done.
    sent: Option<Sent>,
    /// How many submits of [`SUBMIT_READS`] a call sends (less than one:
    /// one that much smaller).
    share: f64,
}

/// A part of a job sent to the GPU.
struct Sent {
    at: crate::time::Instant,
    /// It was its whole share (not a job's short end), so its time says
    /// whether the share suits the GPU.
    full: bool,
    /// When the GPU was found done with it.
    landed: std::sync::Arc<std::sync::Mutex<Option<crate::time::Instant>>>,
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sue-filter"),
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

impl FilterState {
    fn new(device: &wgpu::Device) -> Self {
        let read = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: if binding == 2 {
                    wgpu::TextureSampleType::Uint
                } else {
                    wgpu::TextureSampleType::Float { filterable: false }
                },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let mut entries = vec![wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }];
        entries.extend((1..=4).map(read));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sue-filter"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sue-filter"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Self {
            layout,
            pipeline_layout,
            programs: HashMap::new(),
            making: HashMap::new(),
            targets: None,
            dummy: texture(device, [1, 1], ACROSS, wgpu::TextureUsages::TEXTURE_BINDING),
            no_mask: texture(device, [1, 1], MASK, wgpu::TextureUsages::TEXTURE_BINDING),
            mask: None,
            progress: None,
            sent: None,
            share: 1.0,
        }
    }
}

fn make_programs(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
) -> Result<Programs, CanvasGpuError> {
    // A driver's compiler failing is an internal error, not a validation
    // one: both are caught, so neither takes the device down.
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let text = format!("{FILTER_PRELUDE}\n{source}");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sue-filter"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let pipeline = |fragment: &str, format| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sue-filter"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("fullscreen_vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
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
        })
    };
    let programs = Programs {
        pass: pipeline("filter_pass", ACROSS),
        finish: pipeline("filter_finish", OUT),
    };
    let invalid = pollster::block_on(scope.pop());
    let failed = pollster::block_on(internal.pop());
    if let Some(error) = invalid.or(failed) {
        return Err(CanvasGpuError::Program(error.to_string()));
    }
    Ok(programs)
}

impl GpuCanvas {
    /// See [`super::CanvasGpu::filter_ready`].
    pub(super) fn filter_program_ready(
        &mut self,
        key: u64,
        source: &str,
    ) -> Result<bool, CanvasGpuError> {
        self.check()?;
        let device = self.device.clone();
        let state = self.filter.get_or_insert_with(|| FilterState::new(&device));
        if state.programs.contains_key(&key) {
            return Ok(true);
        }
        if cfg!(target_arch = "wasm32") {
            let made = make_programs(&device, &state.pipeline_layout, source)?;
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
                .name("sue-filter-program".to_owned())
                .spawn(move || {
                    let _ = send.send(make_programs(&there, &layout, &text));
                });
            if started.is_ok() {
                state.making.insert(key, receive);
                return Ok(false);
            }
        }
        let made = make_programs(&device, &state.pipeline_layout, source)?;
        state.programs.insert(key, made);
        Ok(true)
    }

    /// See [`super::CanvasGpu::draw_filter`].
    pub(super) fn run_filter(
        &mut self,
        key: u64,
        job: &FilterJob<'_>,
    ) -> Result<(), CanvasGpuError> {
        self.filter_step(key, job, None).map(|_| ())
    }

    /// See [`super::CanvasGpu::draw_filter_part`].
    pub(super) fn run_filter_part(
        &mut self,
        key: u64,
        job: &FilterJob<'_>,
        start: bool,
    ) -> Result<bool, CanvasGpuError> {
        self.filter_step(key, job, Some(start))
    }

    /// The whole of `job` in one submit (`part` `None`), or its next part
    /// (`Some(true)` starting it over); `true` when it is all drawn.
    #[expect(
        clippy::too_many_lines,
        reason = "the gathering, the passes in bands and the copies, in the order they run"
    )]
    fn filter_step(
        &mut self,
        key: u64,
        job: &FilterJob<'_>,
        part: Option<bool>,
    ) -> Result<bool, CanvasGpuError> {
        use wgpu::util::DeviceExt;
        self.check()?;
        let [w, h] = job.size;
        let largest = self.device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > largest || h > largest || job.params.len() > FILTER_PARAMS - 2 {
            return Err(CanvasGpuError::Unknown);
        }
        if job.weights.is_empty() || job.weights.len() as u32 > largest {
            return Err(CanvasGpuError::Unknown);
        }
        if job
            .mask
            .is_some_and(|(_, bytes)| bytes.len() != w as usize * h as usize)
        {
            return Err(CanvasGpuError::Unknown);
        }
        let device = self.device.clone();
        let queue = self.queue.clone();
        if !self.waiting.is_empty() {
            self.flush();
        }
        let state = self.filter.get_or_insert_with(|| FilterState::new(&device));
        if !state.programs.contains_key(&key) {
            return Err(CanvasGpuError::Unknown);
        }
        if part != Some(false) {
            state.progress = None;
        }
        if part.is_some() {
            // One part at a time: the screen waits behind one at most.
            let _ = device.poll(wgpu::PollType::Poll);
            if let Some(sent) = &state.sent {
                let landed = *sent
                    .landed
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(landed) = landed else {
                    return Ok(false);
                };
                if sent.full {
                    let took = landed.duration_since(sent.at).as_secs_f64() * 1000.0;
                    if took < SOON_MS {
                        state.share = (state.share * 2.0).min(64.0);
                    } else if took > LATE_MS {
                        state.share = (state.share / 2.0).max(0.125);
                    }
                }
                state.sent = None;
            }
        }
        let wanted = job.passes.min(2) as usize;
        if state
            .targets
            .as_ref()
            .is_none_or(|t| t.size != job.size || t.across.len() < wanted)
        {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST;
            state.targets = None;
            state.targets = Some(Targets {
                size: job.size,
                source: texture(&device, job.size, SOURCE, usage),
                across: (0..wanted)
                    .map(|_| texture(&device, job.size, ACROSS, usage))
                    .collect(),
                out: texture(&device, job.size, OUT, usage),
            });
            state.progress = None;
        }
        match job.mask {
            Some((number, bytes)) => {
                if state.mask.as_ref().is_none_or(|(had, texture)| {
                    *had != number || texture.width() != w || texture.height() != h
                }) {
                    let made = texture(
                        &device,
                        job.size,
                        MASK,
                        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    );
                    queue.write_texture(
                        made.as_image_copy(),
                        bytes,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(w),
                            rows_per_image: Some(h),
                        },
                        wgpu::Extent3d {
                            width: w,
                            height: h,
                            depth_or_array_layers: 1,
                        },
                    );
                    state.mask = Some((number, made));
                    state.progress = None;
                }
            }
            None => state.mask = None,
        }
        let Some(targets) = state.targets.as_ref() else {
            return Err(CanvasGpuError::Unknown);
        };
        let programs = &state.programs[&key];
        let as_bytes = |values: &[f32]| -> Vec<u8> {
            values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect()
        };
        let params_of = |pass: u32| {
            let mut params = vec![[0.0_f32; 4]; FILTER_PARAMS];
            params[..job.params.len()].copy_from_slice(job.params);
            params[FILTER_PARAMS - 1][0] = pass as f32;
            params[FILTER_PARAMS - 2][0] = if job.mask.is_some() { 1.0 } else { 0.0 };
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sue-filter-params"),
                contents: &as_bytes(params.as_flattened()),
                usage: wgpu::BufferUsages::UNIFORM,
            })
        };
        let count = job.weights.len() as u32;
        let weights = texture(
            &device,
            [count, 1],
            WEIGHTS,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        queue.write_texture(
            weights.as_image_copy(),
            &as_bytes(job.weights),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(count * 4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: count,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let view =
            |texture: &wgpu::Texture| texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (source_view, out_view, weights_view, no_across) = (
            view(&targets.source),
            view(&targets.out),
            view(&weights),
            view(&state.dummy),
        );
        let mask_view = view(
            state
                .mask
                .as_ref()
                .map_or(&state.no_mask, |(_, texture)| texture),
        );
        let across_views: Vec<wgpu::TextureView> = targets.across.iter().map(view).collect();
        let group = |params: &wgpu::Buffer, across: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sue-filter"),
                layout: &state.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&source_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(across),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&weights_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&mask_view),
                    },
                ],
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sue-filter"),
        });
        let attach = |view, load| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let extent = |x: u32, y: u32| ((x + PAGE).min(w) - x, (y + PAGE).min(h) - y);
        let mut progress = state.progress.unwrap_or_default();
        if state.progress.is_none() {
            // The layer's pixels gathered from its pages, clear elsewhere.
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sue-filter-clear"),
                color_attachments: &[attach(
                    &source_view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                )],
                ..Default::default()
            }));
            for (square, page) in job.sources {
                let (sx, sy) = (square[0] * PAGE, square[1] * PAGE);
                if sx >= w || sy >= h {
                    continue;
                }
                let Some((pages, layer)) = self.color.texture_of(page.0) else {
                    continue;
                };
                let ([px, py], _) = place(page.0);
                let (width, height) = extent(sx, sy);
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: pages,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: px,
                            y: py,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &targets.source,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: sx, y: sy, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        // Bands of rows, pass by pass (the finish last), as many as this
        // submit's share of reads allows: at least one.
        let (budget, each) = match part {
            Some(_) => (
                state.share * SUBMIT_READS,
                SUBMIT_READS.min(state.share * SUBMIT_READS),
            ),
            None => (f64::INFINITY, f64::INFINITY),
        };
        let row_cost = f64::from(job.reads.max(1)) * f64::from(w);
        let (mut spent, mut in_submit) = (0.0, 0.0);
        while progress[0] <= job.passes {
            let [pass, row] = progress;
            let mut rows = ((budget - spent) / row_cost).floor().min(f64::from(h)) as u32;
            if rows == 0 {
                if spent > 0.0 {
                    break;
                }
                rows = 1;
            }
            rows = rows.min(h - row);
            // A submit of its own past `each` reads.
            let cost = f64::from(rows) * row_cost;
            if in_submit > 0.0 && in_submit + cost > each {
                let full = std::mem::replace(
                    &mut encoder,
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("sue-filter"),
                    }),
                );
                queue.submit([full.finish()]);
                in_submit = 0.0;
            }
            if in_submit == 0.0 && cost > each {
                rows = ((each / row_cost).floor() as u32).clamp(1, rows);
            }
            let read_of = |pass: u32| {
                if pass == 0 {
                    &no_across
                } else {
                    &across_views[(pass as usize - 1) % 2]
                }
            };
            let (pipeline, into, read, label) = if pass < job.passes {
                (
                    &programs.pass,
                    &across_views[pass as usize % 2],
                    read_of(pass),
                    "sue-filter-pass",
                )
            } else {
                (
                    &programs.finish,
                    &out_view,
                    read_of(pass),
                    "sue-filter-finish",
                )
            };
            let params = params_of(pass);
            let bind = group(&params, read);
            let mut drawn = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[attach(into, wgpu::LoadOp::Load)],
                ..Default::default()
            });
            drawn.set_pipeline(pipeline);
            drawn.set_bind_group(0, Some(&bind), &[]);
            drawn.set_scissor_rect(0, row, w, rows);
            drawn.draw(0..3, 0..1);
            drop(drawn);
            spent += f64::from(rows) * row_cost;
            in_submit += f64::from(rows) * row_cost;
            progress = if row + rows >= h {
                [pass + 1, 0]
            } else {
                [pass, row + rows]
            };
        }
        let done = progress[0] > job.passes;
        if done {
            for (square, page) in job.pages {
                let (sx, sy) = (square[0] * PAGE, square[1] * PAGE);
                if sx >= w || sy >= h {
                    continue;
                }
                let Some((pages, layer)) = self.color.texture_of(page.0) else {
                    continue;
                };
                let ([px, py], _) = place(page.0);
                let (width, height) = extent(sx, sy);
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &targets.out,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: sx, y: sy, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: pages,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: px,
                            y: py,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        queue.submit([encoder.finish()]);
        let Some(state) = self.filter.as_mut() else {
            return Err(CanvasGpuError::Unknown);
        };
        state.progress = (!done).then_some(progress);
        if part.is_some() {
            let landed = std::sync::Arc::new(std::sync::Mutex::new(None));
            let mark = landed.clone();
            queue.on_submitted_work_done(move || {
                *mark
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(crate::time::Instant::now());
            });
            state.sent = Some(Sent {
                at: crate::time::Instant::now(),
                full: spent >= budget / 2.0,
                landed,
            });
        }
        self.check()?;
        Ok(done)
    }

    /// Gives back the layer-sized textures until the next job.
    pub(super) fn filter_targets_done(&mut self) {
        if let Some(state) = self.filter.as_mut() {
            state.targets = None;
            state.mask = None;
            state.progress = None;
            state.sent = None;
        }
    }

    /// Reads the last filter job's whole result back, four bytes a pixel
    /// (for tests).
    pub(super) fn read_filter_target(&mut self) -> Result<Vec<u8>, CanvasGpuError> {
        let (texture, [w, h]) = self
            .filter
            .as_ref()
            .and_then(|state| state.targets.as_ref())
            .map(|targets| (targets.out.clone(), targets.size))
            .ok_or(CanvasGpuError::Unknown)?;
        self.read_texture(&texture, [0, 0, w, h])
    }
}

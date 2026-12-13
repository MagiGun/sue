//! A filter run over a layer's pages on the GPU, into other pages, with
//! no readback: a filter's dialog previewed while a setting is dragged.
//!
//! A filter program (its text from the picture engine, after
//! [`FILTER_PRELUDE`]) runs in passes over the part of the layer a job
//! names and what lies within the passes' reach of it, strip after strip
//! of rows so the passes' own textures stay small:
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
//! The textures a strip reads hold its rows only: `params[60]` is the
//! layer pixel of their corner and their size, `params[61]` the layer
//! pixel of the corner of the texture drawn into and the layer's size
//! (so `@builtin(position)` plus `params[61].xy` is the layer pixel).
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
    /// The part of the layer drawn, `[left, top, right, bottom]` in its
    /// pixels; the pages keep what they held elsewhere.
    pub area: [u32; 4],
    /// How far round a pixel the passes and the finish read, all told,
    /// across and down (the layer's size or more: anywhere).
    pub reach: [u32; 2],
    /// The strips' rows and columns start at multiples of this (Mosaic's
    /// blocks); 1 for any.
    pub align: u32,
    /// The layer's width and height in pixels; the passes see the
    /// layer's pixels (`@builtin(position)`).
    pub size: [u32; 2],
    /// The layer's pages, by their square (in pages from its corner);
    /// squares not named are clear.
    pub sources: &'a [([u32; 2], Page)],
    /// The program's parameters, at most [`FILTER_PARAMS`] less four
    /// (the last holds the pass's number, the one before it whether there
    /// is a mask, the two before those the places, see the module).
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

/// The most pixel reads one submit of a job drawn in parts takes on a
/// computer: about 15 ms on an integrated GPU for a straight blur, 30 ms
/// turning round (a read 0.15 to 0.3 ns on the Radeon in a Ryzen 7000).
pub const SUBMIT_READS: f64 = 1.0e8;

/// The most pixel reads of one submit on a GPU whose pages may take
/// `budget` bytes ([`super::CanvasGpu::budget`]): a phone's or tablet's
/// ([`super::BUDGET_MOBILE`] or less) a quarter of [`SUBMIT_READS`].
#[must_use]
pub fn submit_reads(budget: u64) -> f64 {
    if budget <= super::BUDGET_MOBILE {
        SUBMIT_READS / 4.0
    } else {
        SUBMIT_READS
    }
}

/// The most bytes the textures one strip of a job reads may take on a
/// GPU whose pages may take `budget` bytes: 128 MiB, 48 MiB on a phone.
#[must_use]
pub fn strip_bytes(budget: u64) -> u64 {
    if budget <= super::BUDGET_MOBILE {
        48 << 20
    } else {
        128 << 20
    }
}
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

/// The textures the passes use, kept while a dialog is open: a strip's
/// worth of the layer and the area's result.
struct Targets {
    /// The size of `source` and `across`.
    size: [u32; 2],
    source: wgpu::Texture,
    /// As many as the job's passes need (none, one, or two each pass
    /// reading one and writing the other).
    across: Vec<wgpu::Texture>,
    /// The area's result, its size.
    out: wgpu::Texture,
}

/// The rows of output a strip draws and the part of the layer it reads,
/// `[left, top, right, bottom]` in layer pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Strip {
    pub(super) rows: [u32; 2],
    pub(super) reads: [u32; 4],
}

fn down_to(value: u32, align: u32) -> u32 {
    value - value % align.max(1)
}

fn up_to(value: u32, align: u32) -> u32 {
    value.div_ceil(align.max(1)) * align.max(1)
}

/// The columns every strip of `job` reads.
fn columns(job: &FilterJob<'_>) -> [u32; 2] {
    let [w, _] = job.size;
    if job.reach[0] >= w {
        return [0, w];
    }
    [
        down_to(job.area[0].saturating_sub(job.reach[0]), job.align),
        up_to(job.area[2] + job.reach[0], job.align).min(w),
    ]
}

/// How many rows of output a strip of `job` draws when its textures may
/// take `bytes`: what fits less the reach above and below; the whole
/// area when the passes read anywhere down.
pub(super) fn strip_rows(job: &FilterJob<'_>, bytes: u64) -> u32 {
    let [_, h] = job.size;
    let area = job.area[3] - job.area[1];
    if job.reach[1] >= h {
        return area.max(1);
    }
    let [left, right] = columns(job);
    let per_row = u64::from(right - left) * (4 + 16 * u64::from(job.passes.min(2)));
    let fit = (bytes / per_row.max(1)).min(u64::from(h)) as u32;
    let rows = fit.saturating_sub(2 * job.reach[1] + 2 * job.align);
    down_to(rows.max(64).max(job.align), job.align).clamp(1, area.max(1))
}

/// The strip of `job` whose output starts at row `top`, `rows` high at
/// most.
pub(super) fn strip(job: &FilterJob<'_>, top: u32, rows: u32) -> Strip {
    let [_, h] = job.size;
    let bottom = (top + rows).min(job.area[3]);
    let [left, right] = columns(job);
    let (first, last) = if job.reach[1] >= h {
        (0, h)
    } else {
        (
            down_to(top.saturating_sub(job.reach[1]), job.align),
            up_to(bottom + job.reach[1], job.align).min(h),
        )
    };
    Strip {
        rows: [top, bottom],
        reads: [left, first, right, last],
    }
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
    /// The first row of the strip, the next pass (the job's passes for
    /// the finish) and row in it of the job being drawn in parts.
    progress: Option<[u32; 3]>,
    /// The part sent and not yet done.
    sent: Option<Sent>,
    /// How many submits of [`SUBMIT_READS`] a call sends (less than one:
    /// one that much smaller).
    share: f64,
    /// What a strip's textures may take, in place of [`strip_bytes`]
    /// (for tests).
    strip: Option<u64>,
    /// The most bytes the textures took since the last
    /// [`super::CanvasGpu::filter_done`].
    most: u64,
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
    /// The bytes the textures take now.
    fn memory(&self) -> u64 {
        let bytes = |texture: &wgpu::Texture, each: u64| {
            u64::from(texture.width()) * u64::from(texture.height()) * each
        };
        let targets = self.targets.as_ref().map_or(0, |t| {
            bytes(&t.source, 4)
                + t.across.iter().map(|a| bytes(a, 16)).sum::<u64>()
                + bytes(&t.out, 4)
        });
        targets + self.mask.as_ref().map_or(0, |(_, m)| bytes(m, 1))
    }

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
            strip: None,
            most: 0,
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
        reason = "the strips, their gathering, the passes in bands and the copies, in the order they run"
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
        let [ax0, ay0, ax1, ay1] = job.area;
        let largest = self.device.limits().max_texture_dimension_2d;
        if w == 0
            || h == 0
            || w > largest
            || h > largest
            || job.params.len() > FILTER_PARAMS - 4
            || ax0 >= ax1
            || ay0 >= ay1
            || ax1 > w
            || ay1 > h
        {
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
        let budget_bytes = self.budget;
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
            // One share at a time: the screen waits behind one at most.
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
        let rows = strip_rows(job, state.strip.unwrap_or(strip_bytes(budget_bytes)));
        let [left, right] = columns(job);
        let first = strip(job, ay0, rows);
        let tall = (0..)
            .map(|n| ay0 + n * rows)
            .take_while(|top| *top < ay1)
            .map(|top| {
                let reads = strip(job, top, rows).reads;
                reads[3] - reads[1]
            })
            .max()
            .unwrap_or(first.reads[3] - first.reads[1]);
        let size = [right - left, tall];
        let area_size = [ax1 - ax0, ay1 - ay0];
        let wanted = job.passes.min(2) as usize;
        if state.targets.as_ref().is_none_or(|t| {
            t.size != size || t.across.len() != wanted || t.out.size() != extent_of(area_size)
        }) {
            let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST;
            state.targets = None;
            state.targets = Some(Targets {
                size,
                source: texture(&device, size, SOURCE, usage),
                across: (0..wanted)
                    .map(|_| texture(&device, size, ACROSS, usage))
                    .collect(),
                out: texture(&device, area_size, OUT, usage),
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
        let params_of = |pass: u32, into: [u32; 2], reads: [u32; 4]| {
            let mut params = vec![[0.0_f32; 4]; FILTER_PARAMS];
            params[..job.params.len()].copy_from_slice(job.params);
            params[FILTER_PARAMS - 1][0] = pass as f32;
            params[FILTER_PARAMS - 2][0] = if job.mask.is_some() { 1.0 } else { 0.0 };
            params[FILTER_PARAMS - 3] = [into[0] as f32, into[1] as f32, w as f32, h as f32];
            params[FILTER_PARAMS - 4] = [
                reads[0] as f32,
                reads[1] as f32,
                (reads[2] - reads[0]) as f32,
                (reads[3] - reads[1]) as f32,
            ];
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
        let new_encoder = || {
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sue-filter"),
            })
        };
        let mut encoder = new_encoder();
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
        // The part of page square `square` within `rect` (layer pixels).
        let within = |square: [u32; 2], rect: [u32; 4]| {
            let (sx, sy) = (square[0] * PAGE, square[1] * PAGE);
            let x0 = sx.max(rect[0]);
            let y0 = sy.max(rect[1]);
            let x1 = (sx + PAGE).min(rect[2]).min(w);
            let y1 = (sy + PAGE).min(rect[3]).min(h);
            (x0 < x1 && y0 < y1).then(|| ([x0 - sx, y0 - sy], [x0, y0], [x1 - x0, y1 - y0]))
        };
        let mut progress = state.progress.unwrap_or([ay0, 0, 0]);
        // Bands of rows, strip by strip and pass by pass (the finish
        // last), as many as this call's share of reads allows: at least
        // one; a submit of its own past `each` reads.
        let (budget, each) = match part {
            Some(_) => {
                let one = submit_reads(budget_bytes);
                (state.share * one, one.min(state.share * one))
            }
            None => (f64::INFINITY, f64::INFINITY),
        };
        let (mut spent, mut in_submit) = (0.0, 0.0);
        while progress[0] < ay1 {
            let [top, pass, row] = progress;
            let strip = strip(job, top, rows);
            let reads = strip.reads;
            if pass == 0 && row == 0 {
                // A strip begun: its part of the layer gathered from its pages,
                // clear elsewhere.
                drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sue-filter-clear"),
                    color_attachments: &[attach(
                        &source_view,
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    )],
                    ..Default::default()
                }));
                for (square, page) in job.sources {
                    let Some((inside, at, [width, height])) = within(*square, reads) else {
                        continue;
                    };
                    let Some((pages, layer)) = self.color.texture_of(page.0) else {
                        continue;
                    };
                    let ([px, py], _) = place(page.0);
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: pages,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: px + inside[0],
                                y: py + inside[1],
                                z: layer,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &targets.source,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: at[0] - reads[0],
                                y: at[1] - reads[1],
                                z: 0,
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
            // A pass covers the strip's reads, the finish its rows of the
            // area.
            let finish = pass >= job.passes;
            let (span, wide) = if finish {
                (strip.rows[1] - strip.rows[0], ax1 - ax0)
            } else {
                (reads[3] - reads[1], reads[2] - reads[0])
            };
            let row_cost = f64::from(job.reads.max(1)) * f64::from(wide);
            let mut rows_now = ((budget - spent) / row_cost).floor().min(f64::from(span)) as u32;
            if rows_now == 0 {
                if spent > 0.0 {
                    break;
                }
                rows_now = 1;
            }
            rows_now = rows_now.min(span - row);
            let cost = f64::from(rows_now) * row_cost;
            if in_submit > 0.0 && in_submit + cost > each {
                queue.submit([std::mem::replace(&mut encoder, new_encoder()).finish()]);
                in_submit = 0.0;
            }
            if in_submit == 0.0 && cost > each {
                rows_now = ((each / row_cost).floor() as u32).clamp(1, rows_now);
            }
            let read_of = |pass: u32| {
                if pass == 0 {
                    &no_across
                } else {
                    &across_views[(pass as usize - 1) % 2]
                }
            };
            let (pipeline, into, origin, first_row, label) = if finish {
                (
                    &programs.finish,
                    &out_view,
                    [ax0, ay0],
                    strip.rows[0] - ay0,
                    "sue-filter-finish",
                )
            } else {
                (
                    &programs.pass,
                    &across_views[pass as usize % 2],
                    [reads[0], reads[1]],
                    0,
                    "sue-filter-pass",
                )
            };
            let params = params_of(pass, origin, reads);
            let bind = group(&params, read_of(pass.min(job.passes)));
            let mut drawn = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[attach(into, wgpu::LoadOp::Load)],
                ..Default::default()
            });
            drawn.set_pipeline(pipeline);
            drawn.set_bind_group(0, Some(&bind), &[]);
            drawn.set_scissor_rect(0, first_row + row, wide, rows_now);
            drawn.draw(0..3, 0..1);
            drop(drawn);
            spent += f64::from(rows_now) * row_cost;
            in_submit += f64::from(rows_now) * row_cost;
            progress = if row + rows_now < span {
                [top, pass, row + rows_now]
            } else if !finish {
                [top, pass + 1, 0]
            } else {
                [strip.rows[1], 0, 0]
            };
        }
        let done = progress[0] >= ay1;
        if done {
            for (square, page) in job.pages {
                let Some((inside, at, [width, height])) = within(*square, job.area) else {
                    continue;
                };
                let Some((pages, layer)) = self.color.texture_of(page.0) else {
                    continue;
                };
                let ([px, py], _) = place(page.0);
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &targets.out,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: at[0] - ax0,
                            y: at[1] - ay0,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: pages,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: px + inside[0],
                            y: py + inside[1],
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
        state.most = state.most.max(state.memory());
        if done {
            // The strip's textures go back at once (made again for the
            // next change, in well under a millisecond); the result stays
            // for `read_filter`.
            if let Some(targets) = state.targets.as_mut() {
                let usage = wgpu::TextureUsages::TEXTURE_BINDING;
                targets.size = [0, 0];
                targets.source = texture(&device, [1, 1], SOURCE, usage);
                targets.across.clear();
            }
        }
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

    /// Lets a strip's textures take `bytes` (`None`: as the GPU's budget
    /// says), so a test sees a job cut into many strips.
    pub fn set_filter_strip_bytes(&mut self, bytes: Option<u64>) {
        let device = self.device.clone();
        self.filter
            .get_or_insert_with(|| FilterState::new(&device))
            .strip = bytes;
    }

    /// The most bytes the filter jobs kept on the GPU since the last
    /// [`super::CanvasGpu::filter_done`]: the strip's textures, the
    /// result and the mask.
    pub(super) fn filter_memory(&self) -> u64 {
        self.filter.as_ref().map_or(0, |state| state.most)
    }

    /// Gives back the layer-sized textures until the next job.
    pub(super) fn filter_targets_done(&mut self) {
        if let Some(state) = self.filter.as_mut() {
            state.targets = None;
            state.mask = None;
            state.progress = None;
            state.sent = None;
            state.most = 0;
        }
    }

    /// Reads the last filter job's whole result back, four bytes a pixel
    /// (for tests).
    pub(super) fn read_filter_target(&mut self) -> Result<Vec<u8>, CanvasGpuError> {
        let texture = self
            .filter
            .as_ref()
            .and_then(|state| state.targets.as_ref())
            .map(|targets| targets.out.clone())
            .ok_or(CanvasGpuError::Unknown)?;
        let [w, h] = [texture.width(), texture.height()];
        self.read_texture(&texture, [0, 0, w, h])
    }
}

fn extent_of([width, height]: [u32; 2]) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(size: [u32; 2], area: [u32; 4], reach: [u32; 2], align: u32) -> FilterJob<'static> {
        FilterJob {
            area,
            reach,
            align,
            size,
            sources: &[],
            params: &[],
            passes: 6,
            reads: 1,
            weights: &[0.0],
            pages: &[],
            mask: None,
        }
    }

    #[test]
    fn a_phone_gets_shorter_submits_and_strips() {
        use super::super::{BUDGET_DISCRETE, BUDGET_INTEGRATED, BUDGET_MOBILE};
        assert_eq!(submit_reads(BUDGET_DISCRETE), SUBMIT_READS);
        assert_eq!(submit_reads(BUDGET_INTEGRATED), SUBMIT_READS);
        assert_eq!(submit_reads(BUDGET_MOBILE), SUBMIT_READS / 4.0);
        assert_eq!(submit_reads(64 << 20), SUBMIT_READS / 4.0);
        assert!(strip_bytes(BUDGET_MOBILE) < strip_bytes(BUDGET_INTEGRATED));
        assert_eq!(strip_bytes(BUDGET_INTEGRATED), strip_bytes(BUDGET_DISCRETE));
    }

    #[test]
    fn strips_cover_the_area_and_their_reach() {
        let size = [4000, 3000];
        let whole = job(size, [0, 0, 4000, 3000], [88, 88], 1);
        let bytes = strip_bytes(super::super::BUDGET_INTEGRATED);
        let rows = strip_rows(&whole, bytes);
        let mut top = 0;
        let mut tallest = 0;
        while top < 3000 {
            let strip = strip(&whole, top, rows);
            assert_eq!(strip.rows[0], top);
            assert_eq!(strip.reads[1], top.saturating_sub(88));
            assert_eq!(strip.reads[3], (strip.rows[1] + 88).min(3000));
            assert_eq!([strip.reads[0], strip.reads[2]], [0, 4000]);
            tallest = tallest.max(strip.reads[3] - strip.reads[1]);
            top = strip.rows[1];
        }
        // The strip's textures (a source and two of floats) within the
        // bytes allowed.
        assert!(u64::from(tallest) * 4000 * 36 <= bytes, "{tallest} rows");
        // Zoomed in: the area and its reach only.
        let part = job(size, [1024, 512, 1536, 768], [10, 10], 1);
        assert_eq!(strip_rows(&part, bytes), 256);
        assert_eq!(strip(&part, 512, 256).reads, [1014, 502, 1546, 778]);
        // Reading anywhere down, one strip of the whole height; Mosaic's
        // strips start on its blocks.
        let lens = job(size, [0, 0, 4000, 3000], [u32::MAX, 30], 1);
        assert!(strip(&lens, 0, strip_rows(&lens, bytes)).reads[3] <= 3000);
        let anywhere = job(size, [100, 100, 400, 400], [u32::MAX; 2], 1);
        assert_eq!(strip_rows(&anywhere, bytes), 300);
        assert_eq!(strip(&anywhere, 100, 300).reads, [0, 0, 4000, 3000]);
        let mosaic = job(size, [1030, 1030, 1100, 1100], [0, 0], 16);
        assert_eq!(strip(&mosaic, 1030, 70).reads, [1024, 1024, 1104, 1104]);
    }
}

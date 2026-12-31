//! The egui painter: draws Sue's interface with `egui-wgpu` into the window
//! swap chain or an offscreen texture, and uploads the images it shows.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::GpuContext;
use crate::gpu_canvas::{CanvasGpu, GpuCanvas};

mod finer;
pub use finer::{FinerPart, FinerView};

/// Hands borrowed pixels to the GPU so egui can draw them, without copying
/// media buffers between modules: the arena's bytes go straight into a
/// texture upload (backbone rule 5).
pub trait TextureUpload {
    /// A texture showing `pixels`: `size[0]` by `size[1]` pixels of
    /// `channels` bytes each (1 for gray, 4 for sRGB RGBA), row-major. `key`
    /// names the image; it is uploaded again only when `version` changes.
    /// `nearest` keeps pixels crisp when magnified. `None` without a GPU.
    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
    ) -> Option<egui::TextureId>;

    /// [`Self::texture`] for an image that changes a little at a time (a
    /// canvas being painted): when the texture already holds an older
    /// version, `changed` is asked for the rectangles `[x0, y0, x1, y1]`
    /// that differ since that version and only they are sent again
    /// (`None` from it sends everything). Hosts without partial uploads
    /// send everything.
    #[expect(
        clippy::too_many_arguments,
        reason = "it is `texture` with one more argument, and a host passes them straight to its GPU upload"
    )]
    fn texture_changed(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        let _ = changed;
        self.texture(key, version, size, channels, pixels, nearest)
    }

    /// [`Self::texture_changed`] for an RGBA image drawn at about its own
    /// size whose edges meet: past its last column comes its first, and
    /// likewise down, so a view that moves over something larger sends
    /// only what comes into sight. It keeps no smaller levels. Hosts
    /// that only store images take it as any other.
    fn texture_wrapped(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        self.texture_changed(key, version, size, 4, pixels, nearest, changed)
    }

    /// The GPU that composites pictures for the screen, on the device
    /// this host draws with; `None` without one.
    fn canvas_gpu(&mut self) -> Option<&mut dyn CanvasGpu> {
        None
    }

    /// Whether compositing on the GPU may suit the device, so it is worth
    /// measuring ([`canvas_suits`]): `Some(false)` where it never does
    /// (OpenGL, WebGL), `None` without a GPU.
    fn canvas_gpu_suits(&self) -> Option<bool> {
        None
    }

    /// A GPU canvas of its own on the device [`Self::canvas_gpu`] uses,
    /// for measuring it on another thread; `None` without a GPU.
    fn canvas_gpu_probe(&self) -> Option<Box<dyn CanvasGpu + Send>> {
        None
    }

    /// The kind of GPU [`Self::canvas_gpu`] is on, as [`crate::device_kind`]
    /// names it (`discrete`, `integrated`, `software` and so on); `None`
    /// without a GPU.
    fn canvas_gpu_kind(&self) -> Option<&'static str> {
        None
    }

    /// Canvas `canvas` of [`Self::canvas_gpu`] as a texture egui draws,
    /// its smaller levels drawn again where `changed` says (everywhere
    /// with `None`). `nearest` keeps pixels crisp when magnified.
    fn canvas_texture(
        &mut self,
        canvas: u64,
        changed: Option<&[[u32; 4]]>,
        nearest: bool,
    ) -> Option<egui::TextureId> {
        let _ = (canvas, changed, nearest);
        None
    }

    /// Whether [`Self::finer`] draws anything here, so parts of a picture
    /// in more detail are worth making.
    fn draws_finer(&self) -> bool {
        false
    }

    /// Parts of a picture in more detail than its texture has, as a shape
    /// to add right after the picture: every picture pixel that shows
    /// something else by now is left out of them. Also whether some wait
    /// to be sent on the next frame. Asked with no part, it only gets
    /// ready to draw some.
    fn finer(&mut self, view: &FinerView<'_>) -> (Option<egui::Shape>, bool) {
        let _ = view;
        (None, false)
    }
}

/// Whether compositing pictures on the GPU described by `info` may beat
/// the CPU, so it is worth measuring: through Vulkan, Direct3D 12 or
/// Metal. Through OpenGL it never does. Whether it really does is for a
/// measurement to say: a laptop's integrated GPU may, the smallest of a
/// desktop processor does not.
#[must_use]
pub fn canvas_suits(info: &wgpu::AdapterInfo) -> bool {
    matches!(
        info.backend,
        wgpu::Backend::Metal | wgpu::Backend::Vulkan | wgpu::Backend::Dx12
    )
}

/// How many bytes of pages one picture may keep on the GPU `info`
/// describes, sized from what the system says of its memory
/// ([`gpu_memory`], [`canvas_budget_from`]).
#[must_use]
pub fn canvas_budget(info: &wgpu::AdapterInfo) -> u64 {
    let kind = if cfg!(any(target_os = "android", target_os = "ios")) {
        BudgetKind::Mobile
    } else if info.device_type == wgpu::DeviceType::DiscreteGpu {
        BudgetKind::Discrete
    } else {
        BudgetKind::Integrated
    };
    canvas_budget_from(kind, gpu_memory(info))
}

/// What sizes a GPU canvas's budget (see [`canvas_budget_from`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetKind {
    /// A graphics card with memory of its own.
    Discrete,
    /// A GPU that shares the computer's memory.
    Integrated,
    /// A phone's or tablet's GPU.
    Mobile,
}

/// What the system says of a GPU's memory and the computer's, in bytes;
/// `None` where it says nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuMemory {
    /// The GPU's own memory.
    pub dedicated: Option<u64>,
    /// The system memory it may share.
    pub shared: Option<u64>,
    /// What the system lets this program use of the GPU's local memory
    /// now.
    pub budget: Option<u64>,
    /// The computer's physical memory.
    pub system: Option<u64>,
}

/// What this system says of the memory of the GPU `info` describes:
/// DXGI's figures on Windows (matched by PCI ids), the physical memory
/// everywhere it is known.
#[must_use]
pub fn gpu_memory(info: &wgpu::AdapterInfo) -> GpuMemory {
    let system = crate::device::system_memory();
    #[cfg(target_os = "windows")]
    if let Some(memory) = sue_windows::memory::adapter_memory(info.vendor, info.device) {
        return GpuMemory {
            dedicated: Some(memory.dedicated).filter(|bytes| *bytes > 0),
            shared: Some(memory.shared).filter(|bytes| *bytes > 0),
            budget: memory.budget,
            system,
        };
    }
    let _ = info;
    GpuMemory {
        system,
        ..GpuMemory::default()
    }
}

/// The budget of pages one picture may keep on a GPU of `kind` with
/// `memory`: half of a graphics card's own memory (what the system lets
/// Sue use of it, where it says) between 1 and 6 GiB; a quarter of the
/// memory an integrated GPU may share (half the physical memory where
/// that is not said) between 512 MiB and 4 GiB; an eighth of a phone's or
/// tablet's memory between 256 MiB and 1 GiB. Where nothing is known,
/// [`crate::gpu_canvas::BUDGET_DISCRETE`],
/// [`crate::gpu_canvas::BUDGET_INTEGRATED`] or
/// [`crate::gpu_canvas::BUDGET_MOBILE`].
#[must_use]
pub fn canvas_budget_from(kind: BudgetKind, memory: GpuMemory) -> u64 {
    const GIB: u64 = 1 << 30;
    const MIB: u64 = 1 << 20;
    match kind {
        BudgetKind::Discrete => memory
            .budget
            .or(memory.dedicated)
            .map_or(crate::gpu_canvas::BUDGET_DISCRETE, |own| {
                (own / 2).clamp(GIB, 6 * GIB)
            }),
        BudgetKind::Integrated => memory
            .shared
            .or(memory.system.map(|system| system / 2))
            .map_or(crate::gpu_canvas::BUDGET_INTEGRATED, |shared| {
                (shared / 4).clamp(512 * MIB, 4 * GIB)
            }),
        BudgetKind::Mobile => memory
            .system
            .map_or(crate::gpu_canvas::BUDGET_MOBILE, |system| {
                (system / 8).clamp(256 * MIB, GIB)
            }),
    }
}

/// For hosts without a GPU: images draw as placeholders.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoTextures;

impl TextureUpload for NoTextures {
    fn texture(
        &mut self,
        _key: u64,
        _version: u64,
        _size: [u32; 2],
        _channels: u8,
        _pixels: &[u8],
        _nearest: bool,
    ) -> Option<egui::TextureId> {
        None
    }
}

/// How every image texture stores its pixels. Deliberately plain rather
/// than sRGB: egui's fragment shader decodes sRGB on its own, so a texture
/// the GPU had already decoded got decoded twice and showed dull, heavy
/// midtones.
const STORED: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The same bytes read as sRGB. Only the passes that build the smaller mip
/// levels look through this format: the GPU then decodes before taking a
/// mean and encodes after, so the mean is one of light. Taken over the raw
/// bytes instead, thin dark strokes on paper shrink into a far heavier gray
/// than the eye expects.
///
/// Reading a texture through a second format needs view format support,
/// which the GL backends (WebGL among them) lack. There the passes work on
/// the stored bytes; the smaller levels exist and keep a shrunken picture
/// smooth all the same.
const STORED_AS_SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Mip levels for an image of `size`, the full size counted as one: the
/// longer side's highest set bit, plus one. A degenerate size gets one.
fn level_count(size: [u32; 2]) -> u32 {
    let longer = size[0].max(size[1]).max(1);
    longer.ilog2() + 1
}

/// Shrinks one mip level into the next.
///
/// Every texel of the target is the plain mean of the two by two block of
/// the level above it (clamped at the far edges of an odd level). The
/// reads use `textureLoad`, so no sampler takes part.
///
/// Why the levels exist at all: egui samples a picture through a sampler,
/// and a picture shown smaller than it is would otherwise get one bilinear
/// tap per screen pixel, skipping most of what the pixel covers. Fine
/// strokes then broke up and their weight wandered. With the levels in
/// place the GPU reads the one that matches the zoom.
const HALVE_WGSL: &str = r"
@group(0) @binding(0) var upper: texture_2d<f32>;

@vertex
fn cover(@builtin(vertex_index) corner: u32) -> @builtin(position) vec4<f32> {
    // A triangle big enough that it covers all of clip space.
    var spots = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(spots[corner], 0.0, 1.0);
}

@fragment
fn halve(@builtin(position) pixel: vec4<f32>) -> @location(0) vec4<f32> {
    let edge = vec2<i32>(textureDimensions(upper, 0)) - vec2<i32>(1, 1);
    let first = vec2<i32>(pixel.xy) * 2;
    let lo = min(first, edge);
    let hi = min(first + vec2<i32>(1, 1), edge);
    let sum = textureLoad(upper, lo, 0)
        + textureLoad(upper, vec2<i32>(hi.x, lo.y), 0)
        + textureLoad(upper, vec2<i32>(lo.x, hi.y), 0)
        + textureLoad(upper, hi, 0);
    return sum * 0.25;
}
";

/// Fills the smaller mip levels of image textures on the GPU: one render
/// pass per level, each reading the level just above.
struct MipMaker {
    halve: wgpu::RenderPipeline,
    inputs: wgpu::BindGroupLayout,
    /// What both ends of a pass are viewed as: [`STORED_AS_SRGB`] where the
    /// device can reinterpret a texture (means of light), [`STORED`] where
    /// it cannot (means of bytes).
    pass_format: wgpu::TextureFormat,
}

/// One prepared reduction of an image: the level above, bound for reading,
/// and a view of the level it fills. Made once per texture, replayed after
/// every upload.
struct MipStep {
    read: wgpu::BindGroup,
    write: wgpu::TextureView,
}

impl MipMaker {
    /// A maker for `device`. `reinterpret` says whether the device lets a
    /// texture be viewed in another format.
    fn new(device: &wgpu::Device, reinterpret: bool) -> Self {
        use wgpu::{
            BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, ColorTargetState,
            ColorWrites, FragmentState, PipelineLayoutDescriptor, RenderPipelineDescriptor,
            ShaderModuleDescriptor, ShaderSource, ShaderStages, TextureSampleType,
            TextureViewDimension, VertexState,
        };

        let pass_format = if reinterpret { STORED_AS_SRGB } else { STORED };
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("sue-halve"),
            source: ShaderSource::Wgsl(Cow::Borrowed(HALVE_WGSL)),
        });
        let upper_texture = BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                // Read with textureLoad only, so filtering is never asked for.
                sample_type: TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let inputs = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("sue-halve"),
            entries: std::slice::from_ref(&upper_texture),
        });
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("sue-halve"),
            bind_group_layouts: &[Some(&inputs)],
            immediate_size: 0,
        });
        let output = ColorTargetState {
            format: pass_format,
            blend: None,
            write_mask: ColorWrites::ALL,
        };
        let halve = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("sue-halve"),
            layout: Some(&layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("cover"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("halve"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(output)],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Self {
            halve,
            inputs,
            pass_format,
        }
    }

    /// Whether the means are taken in light (true) or over the stored bytes.
    fn in_linear_light(&self) -> bool {
        self.pass_format == STORED_AS_SRGB
    }

    /// The extra formats an image texture must allow views in.
    fn view_formats(&self) -> &'static [wgpu::TextureFormat] {
        if self.in_linear_light() {
            &[STORED_AS_SRGB]
        } else {
            &[]
        }
    }

    /// What an image texture must allow: egui samples it, uploads copy into
    /// it, and the reduction passes draw into its smaller levels.
    fn usage() -> wgpu::TextureUsages {
        let shown_and_written =
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        let usage = shown_and_written | wgpu::TextureUsages::RENDER_ATTACHMENT;
        // The tests read the levels back.
        if cfg!(test) {
            usage | wgpu::TextureUsages::COPY_SRC
        } else {
            usage
        }
    }

    /// Prepares the reductions of `texture`, top level first. Empty for a
    /// texture with a single level.
    fn steps(&self, device: &wgpu::Device, texture: &wgpu::Texture) -> Vec<MipStep> {
        let one_level = wgpu::TextureViewDescriptor {
            label: Some("sue-halve-level"),
            format: Some(self.pass_format),
            mip_level_count: Some(1),
            ..wgpu::TextureViewDescriptor::default()
        };
        let level_view = |mip: u32| {
            let mut descriptor = one_level.clone();
            descriptor.base_mip_level = mip;
            texture.create_view(&descriptor)
        };
        let mut above = level_view(0);
        let mut steps = Vec::new();
        for level in 1..texture.mip_level_count() {
            let read = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("sue-halve"),
                layout: &self.inputs,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&above),
                }],
            });
            let write = level_view(level);
            above = write.clone();
            steps.push(MipStep { read, write });
        }
        steps
    }

    /// The commands that refill every smaller level from the full size one,
    /// in order. `None` when there is nothing to refill.
    ///
    /// With `changed` (rectangles `[x0, y0, x1, y1]` of the full size
    /// level), only the texels of each level those rectangles reach are
    /// drawn again: a stroke in a corner of a huge canvas refills a few
    /// texels a level, not the whole chain. Every texel drawn is the same
    /// mean of the same four texels as in a full refill, so the levels end
    /// up exactly as a full refill would leave them. Without `changed`,
    /// every texel of every level is drawn.
    fn encode(
        &self,
        device: &wgpu::Device,
        steps: &[MipStep],
        size: [u32; 2],
        changed: Option<&[[u32; 4]]>,
    ) -> Option<wgpu::CommandBuffer> {
        if steps.is_empty() {
            return None;
        }
        let mut reach: Option<Vec<[u32; 4]>> = changed.map(|rects| {
            rects
                .iter()
                .map(|&[x0, y0, x1, y1]| [x0, y0, x1.min(size[0]), y1.min(size[1])])
                .filter(|[x0, y0, x1, y1]| x0 < x1 && y0 < y1)
                .collect()
        });
        if reach.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        let mut commands = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sue-halve"),
        });
        let mut above = size;
        for step in steps {
            let level = [(above[0] / 2).max(1), (above[1] / 2).max(1)];
            // A texel of this level is the mean of texels 2t and 2t + 1 of
            // the level above (the last one clamped to its edge), so a
            // changed texel s above changes texel s / 2 here.
            if let Some(rects) = reach.as_mut() {
                for rect in rects.iter_mut() {
                    let [x0, y0, x1, y1] = *rect;
                    *rect = [
                        (x0 / 2).min(level[0] - 1),
                        (y0 / 2).min(level[1] - 1),
                        ((x1 - 1) / 2 + 1).min(level[0]),
                        ((y1 - 1) / 2 + 1).min(level[1]),
                    ];
                }
                gather_rects(rects);
            }
            let load = if reach.is_some() {
                // Only the reached texels are drawn; the rest stay.
                wgpu::LoadOp::Load
            } else {
                // Every texel is drawn over, so what was there does not matter.
                wgpu::LoadOp::Clear(wgpu::Color::BLACK)
            };
            let target = wgpu::RenderPassColorAttachment {
                view: &step.write,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            };
            let mut pass = commands.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("sue-halve"),
                color_attachments: &[Some(target)],
                ..Default::default()
            });
            pass.set_pipeline(&self.halve);
            pass.set_bind_group(0, Some(&step.read), &[]);
            match &reach {
                Some(rects) => {
                    for &[x0, y0, x1, y1] in rects {
                        pass.set_scissor_rect(x0, y0, x1 - x0, y1 - y0);
                        pass.draw(0..3, 0..1);
                    }
                }
                None => pass.draw(0..3, 0..1),
            }
            drop(pass);
            above = level;
        }
        Some(commands.finish())
    }
}

/// Draws fewer, larger rectangles where that costs little: many small
/// rectangles close together (a stroke's tiles, which shrink to a few
/// texels on the smaller levels) become the one rectangle around them
/// when it covers at most twice their area, and the same rectangle twice
/// is drawn once. Each draw has a cost of its own on a GPU, and drawing
/// a texel twice gives the same texel.
fn gather_rects(rects: &mut Vec<[u32; 4]>) {
    rects.sort_unstable();
    rects.dedup();
    if rects.len() < 2 {
        return;
    }
    let area = |[x0, y0, x1, y1]: [u32; 4]| u64::from(x1 - x0) * u64::from(y1 - y0);
    let around = rects
        .iter()
        .skip(1)
        .fold(rects[0], |[a, b, c, d], &[x0, y0, x1, y1]| {
            [a.min(x0), b.min(y0), c.max(x1), d.max(y1)]
        });
    let covered: u64 = rects.iter().map(|&rect| area(rect)).sum();
    if area(around) <= covered * 2 {
        *rects = vec![around];
    }
}

struct NativeImage {
    version: u64,
    size: [u32; 2],
    nearest: bool,
    /// Its edges meet, and it has no smaller levels.
    wrapped: bool,
    texture: wgpu::Texture,
    /// The prepared passes that refill its smaller mip levels.
    mips: Vec<MipStep>,
    id: egui::TextureId,
    used: bool,
    /// When a painted frame first found it unused; `None` while frames
    /// draw it.
    idle_since: Option<crate::time::Instant>,
}

/// RGBA pixels for an upload of at most `limit` pixels a side: the borrowed
/// slice itself when it already fits, else a gray expansion or a nearest
/// downscale made only for the GPU.
fn upload_pixels(
    size: [u32; 2],
    channels: u8,
    pixels: &[u8],
    limit: u32,
) -> Option<([u32; 2], Cow<'_, [u8]>)> {
    let [width, height] = size;
    let stride = usize::from(channels);
    if width == 0
        || height == 0
        || !matches!(channels, 1 | 4)
        || pixels.len() < width as usize * height as usize * stride
    {
        return None;
    }
    let step = width.max(height).div_ceil(limit.max(1)).max(1);
    if step == 1 && channels == 4 {
        let len = width as usize * height as usize * 4;
        return Some((size, Cow::Borrowed(&pixels[..len])));
    }
    let (out_w, out_h) = (width.div_ceil(step), height.div_ceil(step));
    let mut out = Vec::with_capacity(out_w as usize * out_h as usize * 4);
    for y in 0..out_h {
        for x in 0..out_w {
            let at = ((y * step) as usize * width as usize + (x * step) as usize) * stride;
            if channels == 1 {
                let value = pixels[at];
                out.extend_from_slice(&[value, value, value, 255]);
            } else {
                out.extend_from_slice(&pixels[at..at + 4]);
            }
        }
    }
    Some(([out_w, out_h], Cow::Owned(out)))
}

/// How egui should sample an image texture. Magnifying is linear, or
/// nearest when `nearest` asks for hard pixel edges (painting at 800%).
/// Shrinking always blends between mip levels, the only way a picture shown
/// small stays faithful to what each screen pixel covers.
fn image_sampler(nearest: bool, wrapped: bool) -> wgpu::SamplerDescriptor<'static> {
    let mut sampler = wgpu::SamplerDescriptor {
        label: Some("sue-image"),
        ..Default::default()
    };
    if wrapped {
        sampler.address_mode_u = wgpu::AddressMode::Repeat;
        sampler.address_mode_v = wgpu::AddressMode::Repeat;
    }
    if !nearest {
        sampler.mag_filter = wgpu::FilterMode::Linear;
    }
    sampler.min_filter = wgpu::FilterMode::Linear;
    sampler.mipmap_filter = wgpu::MipmapFilterMode::Linear;
    sampler
}

/// A canvas of the GPU compositor as egui shows it.
struct CanvasImage {
    texture: wgpu::Texture,
    size: [u32; 2],
    nearest: bool,
    mips: Vec<MipStep>,
    id: egui::TextureId,
}

/// How long an image stays after the last frame that drew it.
const IMAGE_KEEP: std::time::Duration = std::time::Duration::from_secs(2);

/// Paints egui frames with `egui-wgpu`, and keeps the textures of the images
/// the interface shows.
pub struct EguiPainter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
    images: HashMap<u64, NativeImage>,
    mips: MipMaker,
    max_side: u32,
    /// The GPU compositor's executor, made when first asked for.
    canvas: Option<GpuCanvas>,
    canvas_images: HashMap<u64, CanvasImage>,
    /// Compositing pictures on this GPU is worth measuring (see
    /// [`canvas_suits`]).
    suits: bool,
    /// Set when the device is lost.
    lost: Arc<AtomicBool>,
    /// egui's textures as last sent, to send again to a new device.
    managed: HashMap<egui::TextureId, (Arc<egui::ColorImage>, egui::TextureOptions)>,
    /// How many bytes of pages one picture may keep on it.
    budget: u64,
    /// The kind of GPU it draws on (`discrete`, `integrated` and so on).
    kind: &'static str,
    /// The composite programs its GPU canvases share (the screen's and
    /// the measurement's).
    programs: crate::gpu_canvas::Programs,
    /// What it draws into.
    #[cfg(not(target_arch = "wasm32"))]
    format: wgpu::TextureFormat,
    /// Draws parts of pictures in more detail, made when first asked for.
    #[cfg(not(target_arch = "wasm32"))]
    finer: Option<finer::Program>,
}

impl std::fmt::Debug for EguiPainter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EguiPainter")
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl EguiPainter {
    /// A painter for targets of `format`.
    #[must_use]
    pub fn new(gpu: &GpuContext, format: wgpu::TextureFormat) -> Self {
        Self {
            device: gpu.device.clone(),
            queue: gpu.queue.clone(),
            renderer: egui_wgpu::Renderer::new(
                &gpu.device,
                format,
                egui_wgpu::RendererOptions::default(),
            ),
            images: HashMap::new(),
            mips: MipMaker::new(&gpu.device, {
                let downlevel = gpu.adapter.get_downlevel_capabilities();
                downlevel.flags.contains(wgpu::DownlevelFlags::VIEW_FORMATS)
            }),
            max_side: gpu.device.limits().max_texture_dimension_2d,
            canvas: None,
            canvas_images: HashMap::new(),
            suits: canvas_suits(&gpu.adapter.get_info()),
            budget: canvas_budget(&gpu.adapter.get_info()),
            kind: crate::device_kind(gpu.adapter.get_info().device_type),
            programs: crate::gpu_canvas::Programs::new(&gpu.device),
            lost: {
                let lost = Arc::new(AtomicBool::new(false));
                let flag = Arc::clone(&lost);
                gpu.device
                    .set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));
                lost
            },
            managed: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            format,
            #[cfg(not(target_arch = "wasm32"))]
            finer: None,
        }
    }

    /// The largest texture side the device takes.
    #[must_use]
    pub fn max_texture_side(&self) -> usize {
        self.max_side as usize
    }

    /// Draws one egui frame into `target` (`size` physical pixels), cleared
    /// to `clear` first, then frees the images no frame has used for a while.
    #[allow(
        clippy::too_many_arguments,
        reason = "one frame's parts, as egui hands them over"
    )]
    pub fn paint(
        &mut self,
        ctx: &egui::Context,
        target: &wgpu::TextureView,
        size: [u32; 2],
        clear: egui::Color32,
        shapes: Vec<egui::epaint::ClippedShape>,
        mut textures: egui::TexturesDelta,
        pixels_per_point: f32,
    ) {
        let primitives = ctx.tessellate(shapes, pixels_per_point);
        self.set_textures(&textures);
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point,
        };
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("sue") });
        let mut commands = self.renderer.update_buffers(
            &self.device,
            &self.queue,
            &mut encoder,
            &primitives,
            &screen,
        );
        {
            let linear = egui::Rgba::from(clear);
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sue"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: f64::from(linear.r()),
                                g: f64::from(linear.g()),
                                b: f64::from(linear.b()),
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &primitives, &screen);
        }
        commands.push(encoder.finish());
        self.queue.submit(commands);
        self.free_textures(&textures);
        textures.clear();
        self.sweep(crate::time::Instant::now());
    }

    /// Sends egui's new and changed textures, keeping a copy of each to
    /// send again to a new device (see [`Self::renew`]).
    fn set_textures(&mut self, textures: &egui::TexturesDelta) {
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
                let egui::ImageData::Color(image) = &delta.image;
                match delta.pos {
                    None => {
                        self.managed.insert(*id, (Arc::clone(image), delta.options));
                    }
                    Some([x, y]) => {
                        if let Some((kept, options)) = self.managed.get_mut(id) {
                            let kept = Arc::make_mut(kept);
                            let [width, height] = image.size;
                            for row in 0..height {
                                let to = (y + row) * kept.size[0] + x;
                                let from = row * width;
                                if let (Some(to), Some(from)) = (
                                    kept.pixels.get_mut(to..to + width),
                                    image.pixels.get(from..from + width),
                                ) {
                                    to.copy_from_slice(from);
                                }
                            }
                            *options = delta.options;
                        }
                    }
                }
            }
        }
    }

    /// Frees the textures egui let go of.
    fn free_textures(&mut self, textures: &egui::TexturesDelta) {
        for id in &textures.free {
            self.renderer.free_texture(id);
            self.managed.remove(id);
        }
    }

    /// `true` once the device it draws with is lost: nothing it draws
    /// shows until [`Self::renew`] gives it a new one.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    /// Takes up `gpu`, a new device after the old one was lost: egui's
    /// textures are sent again from the copies kept of them, the images
    /// and the GPU canvas start over (they are sent again as they are
    /// asked for; the GPU compositor sees a new device and sends its
    /// pages again).
    /// `format` is that of the targets it draws into from now on.
    pub fn renew(&mut self, gpu: &GpuContext, format: wgpu::TextureFormat) {
        let fresh = Self::new(gpu, format);
        let managed = std::mem::take(&mut self.managed);
        *self = fresh;
        for (id, (image, options)) in &managed {
            let delta = egui::epaint::ImageDelta::full(Arc::clone(image), *options);
            self.renderer
                .update_texture(&self.device, &self.queue, *id, &delta);
        }
        self.managed = managed;
    }

    /// Frees the images no painted frame has drawn for [`IMAGE_KEEP`].
    /// Several windows paint with this one painter, each its own frame
    /// (a dialog in a window of its own, then the window under it): an
    /// image freed as soon as one frame did not draw it was freed by the
    /// dialog's frame and uploaded whole again for the window's next
    /// one, every frame the dialog was open; with a comic page that is
    /// over a hundred megabytes a frame.
    fn sweep(&mut self, now: crate::time::Instant) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(finer) = self.finer.as_mut().and_then(finer::Program::ready) {
            finer.sweep(now);
        }
        let renderer = &mut self.renderer;
        // A canvas the compositor gave back goes from egui too.
        let canvas = self.canvas.as_ref();
        self.canvas_images.retain(|key, image| {
            let kept = canvas.is_some_and(|canvas| canvas.canvas_texture(*key).is_some());
            if !kept {
                renderer.free_texture(&image.id);
            }
            kept
        });
        self.images.retain(|_, image| {
            if std::mem::take(&mut image.used) {
                image.idle_since = None;
                return true;
            }
            let since = *image.idle_since.get_or_insert(now);
            let keep = now.duration_since(since) < IMAGE_KEEP;
            if !keep {
                renderer.free_texture(&image.id);
            }
            keep
        });
    }

    /// Applies egui's texture changes without drawing (a skipped frame).
    pub fn apply_textures(&mut self, mut textures: egui::TexturesDelta) {
        self.set_textures(&textures);
        self.free_textures(&textures);
        textures.clear();
    }

    /// Renders one egui frame offscreen and reads it back as sRGB RGBA bytes.
    ///
    /// # Errors
    /// GPU mapping failures.
    pub fn paint_offscreen(
        &mut self,
        ctx: &egui::Context,
        size: [u32; 2],
        clear: egui::Color32,
        shapes: Vec<egui::epaint::ClippedShape>,
        textures: egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Result<Vec<u8>, String> {
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        self.paint_into(format, ctx, size, clear, shapes, textures, pixels_per_point)
    }

    /// [`Self::paint_offscreen`] into a target of `format`, the one it was
    /// made for, 4 bytes a pixel.
    #[expect(
        clippy::too_many_arguments,
        reason = "one frame's parts, as egui hands them over"
    )]
    fn paint_into(
        &mut self,
        format: wgpu::TextureFormat,
        ctx: &egui::Context,
        size: [u32; 2],
        clear: egui::Color32,
        shapes: Vec<egui::epaint::ClippedShape>,
        textures: egui::TexturesDelta,
        pixels_per_point: f32,
    ) -> Result<Vec<u8>, String> {
        let [width, height] = size;
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sue-offscreen"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.paint(ctx, &view, size, clear, shapes, textures, pixels_per_point);
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sue-readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sue-readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            extent,
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| error.to_string())?;
        receiver
            .recv()
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
        let mapped = readback
            .get_mapped_range(..)
            .map_err(|error| error.to_string())?;
        let mut pixels = Vec::with_capacity((unpadded * height) as usize);
        for row in mapped.chunks(padded as usize) {
            pixels.extend_from_slice(&row[..unpadded as usize]);
        }
        drop(mapped);
        readback.unmap();
        Ok(pixels)
    }
}

impl TextureUpload for EguiPainter {
    fn canvas_gpu(&mut self) -> Option<&mut dyn CanvasGpu> {
        let budget = self.budget;
        let canvas = self.canvas.get_or_insert_with(|| {
            let mut canvas = GpuCanvas::on(
                &self.device,
                &self.queue,
                self.mips.view_formats(),
                Arc::clone(&self.lost),
                self.programs.clone(),
            );
            canvas.set_budget(budget);
            canvas
        });
        Some(canvas)
    }

    fn canvas_gpu_suits(&self) -> Option<bool> {
        Some(self.suits)
    }

    // The measurement runs on a thread of its own, which the web's wgpu
    // objects may not go to: there auto keeps the processor.
    #[cfg(not(target_arch = "wasm32"))]
    fn canvas_gpu_probe(&self) -> Option<Box<dyn CanvasGpu + Send>> {
        let mut canvas = GpuCanvas::on(
            &self.device,
            &self.queue,
            &[],
            Arc::clone(&self.lost),
            self.programs.clone(),
        );
        canvas.set_budget(self.budget);
        Some(Box::new(canvas))
    }

    fn canvas_gpu_kind(&self) -> Option<&'static str> {
        Some(self.kind)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn draws_finer(&self) -> bool {
        !matches!(self.finer, Some(finer::Program::Failed))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finer(&mut self, view: &FinerView<'_>) -> (Option<egui::Shape>, bool) {
        let shown = self.images.values().map(|image| (image.id, &image.texture));
        let canvases = self.canvas_images.values();
        let shown = shown.chain(canvases.map(|image| (image.id, &image.texture)));
        let Some((_, picture)) = shown.into_iter().find(|(id, _)| *id == view.picture) else {
            return (None, false);
        };
        let (device, format) = (&self.device, self.format);
        let program = self
            .finer
            .get_or_insert_with(|| finer::Program::start(device, format));
        match program.ready() {
            Some(finer) => finer.shape(device, &self.queue, picture, view),
            None => (None, !view.parts.is_empty() && self.draws_finer()),
        }
    }

    fn canvas_texture(
        &mut self,
        canvas: u64,
        changed: Option<&[[u32; 4]]>,
        nearest: bool,
    ) -> Option<egui::TextureId> {
        let gpu = self.canvas.as_ref()?;
        if gpu.is_lost() {
            return None;
        }
        let (texture, size) = gpu.canvas_texture(canvas)?;
        let same = self.canvas_images.get(&canvas).is_some_and(|image| {
            image.texture == *texture && image.size == size && image.nearest == nearest
        });
        let mut changed = changed;
        if !same {
            if let Some(old) = self.canvas_images.remove(&canvas) {
                self.renderer.free_texture(&old.id);
            }
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let id = self.renderer.register_native_texture_with_sampler_options(
                &self.device,
                &view,
                image_sampler(nearest, false),
            );
            let mips = self.mips.steps(&self.device, texture);
            self.canvas_images.insert(
                canvas,
                CanvasImage {
                    texture: texture.clone(),
                    size,
                    nearest,
                    mips,
                    id,
                },
            );
            changed = None;
        }
        let image = self.canvas_images.get(&canvas)?;
        self.queue
            .submit(self.mips.encode(&self.device, &image.mips, size, changed));
        Some(image.id)
    }

    fn texture_changed(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        self.upload(
            key,
            version,
            size,
            channels,
            pixels,
            (nearest, false),
            changed,
        )
    }

    fn texture_wrapped(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        pixels: &[u8],
        nearest: bool,
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        self.upload(key, version, size, 4, pixels, (nearest, true), changed)
    }

    fn texture(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        nearest: bool,
    ) -> Option<egui::TextureId> {
        self.upload_whole(key, version, size, channels, pixels, (nearest, false))
    }
}

impl EguiPainter {
    /// Image `key` as a texture, sending only the rectangles `changed`
    /// answers where it can; `look` is whether magnified pixels stay
    /// crisp, and whether its edges meet (see
    /// [`TextureUpload::texture_wrapped`]).
    #[expect(
        clippy::too_many_arguments,
        reason = "the arguments of `texture_changed`, passed straight on"
    )]
    fn upload(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        look: (bool, bool),
        changed: &dyn Fn(u64) -> Option<Vec<[u32; 4]>>,
    ) -> Option<egui::TextureId> {
        // Only the changed rectangles go up when the texture holds this
        // picture at full size already: a stroke sends what it painted,
        // not the whole canvas every frame.
        let [width, height] = size;
        let partial = self.images.get(&key).and_then(|image| {
            let fits = image.size == size
                && (image.nearest, image.wrapped) == look
                && channels == 4
                && image.version != version
                && pixels.len() >= width as usize * height as usize * 4;
            fits.then(|| changed(image.version)).flatten()
        });
        let Some(rects) = partial else {
            return self.upload_whole(key, version, size, channels, pixels, look);
        };
        let image = self.images.get_mut(&key)?;
        let changed_rects = rects.clone();
        for [x0, y0, x1, y1] in rects {
            let (x1, y1) = (x1.min(width), y1.min(height));
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            let offset = (y0 as usize * width as usize + x0 as usize) * 4;
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &image.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &pixels[offset..],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(y1 - y0),
                },
                wgpu::Extent3d {
                    width: x1 - x0,
                    height: y1 - y0,
                    depth_or_array_layers: 1,
                },
            );
        }
        // The full size level just changed under the smaller ones: what
        // the rectangles reach of them is drawn again.
        if !image.mips.is_empty() {
            self.queue.submit(self.mips.encode(
                &self.device,
                &image.mips,
                size,
                Some(&changed_rects),
            ));
        }
        image.version = version;
        image.used = true;
        Some(image.id)
    }

    /// [`Self::upload`] of the whole image, unless it holds `version`.
    fn upload_whole(
        &mut self,
        key: u64,
        version: u64,
        size: [u32; 2],
        channels: u8,
        pixels: &[u8],
        look: (bool, bool),
    ) -> Option<egui::TextureId> {
        let (nearest, wrapped) = look;
        if let Some(image) = self.images.get_mut(&key)
            && image.version == version
            && (image.nearest, image.wrapped) == look
        {
            image.used = true;
            return Some(image.id);
        }
        let (upload_size, rgba) = upload_pixels(size, channels, pixels, self.max_side)?;
        let extent = wgpu::Extent3d {
            width: upload_size[0],
            height: upload_size[1],
            depth_or_array_layers: 1,
        };
        let reuse = self.images.get(&key).is_some_and(|image| {
            image.size == upload_size && (image.nearest, image.wrapped) == look
        });
        if !reuse {
            if let Some(old) = self.images.remove(&key) {
                self.renderer.free_texture(&old.id);
            }
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sue-image"),
                size: extent,
                mip_level_count: if wrapped { 1 } else { level_count(upload_size) },
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // As egui's own textures: egui's shader takes what it samples
                // as sRGB and converts it itself, so an sRGB texture (which
                // the GPU turns linear first) showed pictures too dark in the
                // middle tones, too contrasty.
                format: STORED,
                usage: MipMaker::usage(),
                view_formats: self.mips.view_formats(),
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let texture_id = self.renderer.register_native_texture_with_sampler_options(
                &self.device,
                &view,
                image_sampler(nearest, wrapped),
            );
            let mips = self.mips.steps(&self.device, &texture);
            self.images.insert(
                key,
                NativeImage {
                    version,
                    size: upload_size,
                    nearest,
                    wrapped,
                    texture,
                    mips,
                    id: texture_id,
                    used: true,
                    idle_since: None,
                },
            );
        }
        let image = self.images.get_mut(&key)?;
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &image.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(upload_size[0] * 4),
                rows_per_image: Some(upload_size[1]),
            },
            extent,
        );
        // Derive the smaller levels from the pixels just written.
        if !image.mips.is_empty() {
            self.queue.submit(
                self.mips
                    .encode(&self.device, &image.mips, upload_size, None),
            );
        }
        image.version = version;
        image.used = true;
        Some(image.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_budget_follows_the_memory_with_a_floor_and_a_ceiling() {
        const GIB: u64 = 1 << 30;
        const MIB: u64 = 1 << 20;
        let none = GpuMemory::default();
        // Nothing known: the fixed numbers.
        assert_eq!(
            canvas_budget_from(BudgetKind::Discrete, none),
            crate::gpu_canvas::BUDGET_DISCRETE
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Integrated, none),
            crate::gpu_canvas::BUDGET_INTEGRATED
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Mobile, none),
            crate::gpu_canvas::BUDGET_MOBILE
        );
        // A 12 GB card: half of what the system lets Sue use, else of
        // its memory; at most 6 GiB, at least 1.
        let card = |dedicated, budget| GpuMemory {
            dedicated: Some(dedicated),
            budget,
            ..GpuMemory::default()
        };
        assert_eq!(
            canvas_budget_from(BudgetKind::Discrete, card(12 * GIB, Some(11 * GIB))),
            11 * GIB / 2
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Discrete, card(8 * GIB, None)),
            4 * GIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Discrete, card(24 * GIB, None)),
            6 * GIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Discrete, card(GIB, None)),
            GIB
        );
        // An integrated GPU: a quarter of the shared memory, else of half
        // the physical memory; 512 MiB to 4 GiB.
        let shared = GpuMemory {
            shared: Some(8 * GIB),
            system: Some(16 * GIB),
            ..GpuMemory::default()
        };
        assert_eq!(canvas_budget_from(BudgetKind::Integrated, shared), 2 * GIB);
        let system = |bytes| GpuMemory {
            system: Some(bytes),
            ..GpuMemory::default()
        };
        assert_eq!(
            canvas_budget_from(BudgetKind::Integrated, system(8 * GIB)),
            GIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Integrated, system(2 * GIB)),
            512 * MIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Integrated, system(64 * GIB)),
            4 * GIB
        );
        // A phone: an eighth of its memory, 256 MiB to 1 GiB.
        assert_eq!(
            canvas_budget_from(BudgetKind::Mobile, system(4 * GIB)),
            512 * MIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Mobile, system(GIB)),
            256 * MIB
        );
        assert_eq!(
            canvas_budget_from(BudgetKind::Mobile, system(16 * GIB)),
            GIB
        );
    }

    #[test]
    fn this_machines_gpus_get_a_budget() {
        let Ok(gpu) = crate::GpuContext::headless_for_tests() else {
            return;
        };
        let info = gpu.adapter.get_info();
        let memory = gpu_memory(&info);
        println!(
            "{} ({:?}): {memory:?}, budget {} MiB",
            info.name,
            info.backend,
            canvas_budget(&info) >> 20
        );
        assert!(canvas_budget(&info) >= crate::gpu_canvas::BUDGET_MOBILE);
    }

    #[test]
    fn uploads_borrow_rgba_and_expand_or_shrink_only_when_needed() {
        let rgba = vec![7_u8; 4 * 4 * 4];
        let (size, pixels) = upload_pixels([4, 4], 4, &rgba, 4096).unwrap();
        assert_eq!(size, [4, 4]);
        assert!(matches!(pixels, Cow::Borrowed(_)));
        let gray = vec![9_u8; 10 * 4];
        let (size, pixels) = upload_pixels([10, 4], 1, &gray, 5).unwrap();
        assert_eq!(size, [5, 2]);
        assert_eq!(&pixels[..4], &[9, 9, 9, 255]);
        assert!(upload_pixels([4, 4], 4, &rgba[..8], 4096).is_none());
    }

    /// A picture shows on the screen in its own colors: a middle gray
    /// stays a middle gray (it came out much darker when its texture made
    /// the GPU turn it linear before egui's shader did the same again).
    #[test]
    fn a_picture_shows_in_its_own_colors() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let pixels: Vec<u8> = [128_u8, 64, 200, 255].repeat(16 * 16);
        let id = TextureUpload::texture(&mut painter, 1, 1, [16, 16], 4, &pixels, true)
            .expect("an uploaded picture");
        let ctx = egui::Context::default();
        let output = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.painter().image(
                id,
                egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16.0, 16.0)),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
        });
        let shot = painter
            .paint_offscreen(
                &ctx,
                [16, 16],
                egui::Color32::BLACK,
                output.shapes,
                output.textures_delta,
                1.0,
            )
            .unwrap();
        let middle = &shot[(8 * 16 + 8) * 4..(8 * 16 + 8) * 4 + 3];
        for (got, want) in middle.iter().zip([128_u8, 64, 200]) {
            assert!(got.abs_diff(want) <= 2, "{middle:?}");
        }
    }

    /// An image whose edges meet goes on from its other side when drawn
    /// past them, and takes only the rectangles told to have changed.
    #[test]
    fn a_wrapped_picture_goes_on_from_its_other_side() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let half = |left: [u8; 4], right: [u8; 4]| [left.repeat(8), right.repeat(8)].concat();
        let (red, blue, green) = ([200, 0, 0, 255], [0, 0, 200, 255], [0, 200, 0, 255]);
        let mut pixels = half(red, blue).repeat(16);
        let show = |painter: &mut EguiPainter, id| {
            let ctx = egui::Context::default();
            let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.painter().image(
                    id,
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(16.0, 16.0)),
                    egui::Rect::from_min_max(egui::pos2(0.5, 2.0), egui::pos2(1.5, 3.0)),
                    egui::Color32::WHITE,
                );
            });
            let shot = painter
                .paint_offscreen(
                    &ctx,
                    [16, 16],
                    egui::Color32::BLACK,
                    output.shapes,
                    output.textures_delta,
                    1.0,
                )
                .unwrap();
            [4, 12].map(|x| <[u8; 4]>::try_from(&shot[(8 * 16 + x) * 4..][..4]).unwrap())
        };
        let id = painter
            .texture_wrapped(1, 1, [16, 16], &pixels, false, &|_| None)
            .unwrap();
        let near = |got: [[u8; 4]; 2], want: [[u8; 4]; 2]| {
            let off = got.as_flattened().iter().zip(want.as_flattened());
            assert!(
                off.clone().all(|(a, b)| a.abs_diff(*b) <= 2),
                "{got:?}, not {want:?}"
            );
        };
        near(show(&mut painter, id), [blue, red]);
        // Only the rectangle told goes up: the rest stays as it was.
        pixels = half(green, green).repeat(16);
        let again = painter
            .texture_wrapped(1, 2, [16, 16], &pixels, false, &|since| {
                assert_eq!(since, 1);
                Some(vec![[0, 0, 8, 16]])
            })
            .unwrap();
        assert_eq!(id, again);
        near(show(&mut painter, id), [blue, green]);
    }

    /// A frame that does not draw a picture (a dialog's, in its own
    /// window) leaves the picture's texture for the next frame of the
    /// window that does; it goes once no frame has drawn it for a while.
    #[test]
    fn another_windows_frame_does_not_free_a_picture() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let pixels: Vec<u8> = [128_u8, 64, 200, 255].repeat(16 * 16);
        let id = TextureUpload::texture(&mut painter, 1, 1, [16, 16], 4, &pixels, true)
            .expect("an uploaded picture");
        let ctx = egui::Context::default();
        // The window's frame, then two of a dialog that draws nothing.
        for _ in 0..3 {
            let output = ctx.run_ui(egui::RawInput::default(), |_| {});
            painter
                .paint_offscreen(
                    &ctx,
                    [16, 16],
                    egui::Color32::BLACK,
                    output.shapes,
                    output.textures_delta,
                    1.0,
                )
                .unwrap();
        }
        assert!(painter.images.contains_key(&1), "the texture is kept");
        assert_eq!(
            TextureUpload::texture(&mut painter, 1, 1, [16, 16], 4, &pixels, true),
            Some(id),
            "the same texture, not uploaded again"
        );
        // Unused for longer than it is kept: freed.
        let now = crate::time::Instant::now();
        painter.sweep(now);
        painter.sweep(now);
        assert!(painter.images.contains_key(&1));
        painter.sweep(now + IMAGE_KEEP);
        assert!(!painter.images.contains_key(&1), "freed once unused");
    }

    /// A lost device (here destroyed on purpose): the painter knows, and
    /// on a new device it draws the same frame from the copies it kept
    /// of egui's textures, though egui sends nothing again.
    #[test]
    fn a_painter_takes_up_a_new_device_after_a_loss_and_draws_the_same() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let ctx = egui::Context::default();
        let size = [220_u32, 60];
        let frame = |painter: &mut EguiPainter| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32),
                )),
                ..egui::RawInput::default()
            };
            let output = ctx.run_ui(input, |ui| {
                ui.label("Sue after a lost device");
            });
            painter
                .paint_offscreen(
                    &ctx,
                    size,
                    egui::Color32::BLACK,
                    output.shapes,
                    output.textures_delta,
                    1.0,
                )
                .expect("drawn")
        };
        for _ in 0..2 {
            frame(&mut painter);
        }
        let before = frame(&mut painter);
        assert!(before.iter().any(|byte| *byte > 128), "the text shows");
        let canvas = painter.canvas_gpu().expect("a canvas").device();
        assert!(!painter.is_lost());
        gpu.device.destroy();
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        assert!(painter.is_lost(), "the loss is seen");
        let Ok(new) = crate::gpu::GpuContext::headless() else {
            return;
        };
        painter.renew(&new, wgpu::TextureFormat::Rgba8UnormSrgb);
        assert!(!painter.is_lost());
        let after = frame(&mut painter);
        assert_eq!(after, before, "the same frame on the new device");
        let renewed = painter.canvas_gpu().expect("a canvas");
        assert!(!renewed.is_lost());
        assert_ne!(renewed.device(), canvas, "a canvas on the new device");
    }

    #[test]
    fn mip_count_follows_the_longer_side() {
        let cases = [
            ([0_u32, 0_u32], 1_u32),
            ([1, 1], 1),
            ([2, 1], 2),
            ([3, 5], 3),
            ([1, 2048], 12),
            ([2047, 16], 11),
            ([1200, 1600], 11),
        ];
        for (size, want) in cases {
            assert_eq!(level_count(size), want, "{size:?}");
        }
    }

    /// Showing a picture at a quarter of its size reads its smaller mip
    /// levels, so each screen pixel is the mean of the sixteen texels under
    /// it. Here one row in four is black: a single bilinear tap in the full
    /// size level falls between two white rows and reads pure white, while
    /// the mean is an even light gray everywhere.
    #[test]
    fn a_shrunken_picture_shows_the_mean_of_what_it_covers() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let side = 64_usize;
        let mut stripes = Vec::with_capacity(side * side * 4);
        for row in 0..side {
            let shade = if row % 4 == 3 { 0_u8 } else { 255_u8 };
            for _ in 0..side {
                stripes.extend_from_slice(&[shade, shade, shade, 255]);
            }
        }
        let texture = TextureUpload::texture(&mut painter, 7, 3, [64, 64], 4, &stripes, false)
            .expect("the stripes upload");
        let ctx = egui::Context::default();
        let frame = ctx.run_ui(egui::RawInput::default(), |ui| {
            let quarter = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(16.0, 16.0));
            let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter()
                .image(texture, quarter, whole, egui::Color32::WHITE);
        });
        let shot = painter
            .paint_offscreen(
                &ctx,
                [16, 16],
                egui::Color32::BLACK,
                frame.shapes,
                frame.textures_delta,
                1.0,
            )
            .expect("an offscreen frame");
        // A quarter black over white: in light that is 0.75, which sRGB
        // encodes as about 225. Without view formats (GL, WebGL) the mean is
        // over the bytes, 255 * 0.75, about 191.
        let expected: u8 = if painter.mips.in_linear_light() {
            225
        } else {
            191
        };
        assert_eq!(shot.len(), 16 * 16 * 4);
        for (at, pixel) in shot.as_chunks::<4>().0.iter().enumerate() {
            for &channel in &pixel[..3] {
                assert!(
                    channel.abs_diff(expected) <= 12,
                    "pixel {at} reads {channel}, not near {expected}: sampled, not averaged"
                );
            }
        }
    }

    /// Reads every mip level of the texture of image `key` back, top first.
    fn read_levels(painter: &EguiPainter, key: u64) -> Vec<Vec<u8>> {
        let image = &painter.images[&key];
        let texture = &image.texture;
        let mut levels = Vec::new();
        for level in 0..texture.mip_level_count() {
            let width = (image.size[0] >> level).max(1);
            let height = (image.size[1] >> level).max(1);
            let unpadded = width * 4;
            let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
                * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
            let buffer = painter.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sue-test-levels"),
                size: u64::from(padded * height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = painter
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: level,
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
            painter.queue.submit([encoder.finish()]);
            buffer.map_async(wgpu::MapMode::Read, .., |_| {});
            painter
                .device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the GPU finishes");
            let mapped = buffer.get_mapped_range(..).expect("mapped");
            let mut bytes = Vec::with_capacity((unpadded * height) as usize);
            for row in mapped.chunks(padded as usize) {
                bytes.extend_from_slice(&row[..unpadded as usize]);
            }
            drop(mapped);
            buffer.unmap();
            levels.push(bytes);
        }
        levels
    }

    /// Changing a few rectangles of a picture refills only what they
    /// reach of the smaller levels, and leaves every level exactly as
    /// uploading the changed picture whole does, odd sizes included.
    #[test]
    fn a_partial_upload_leaves_the_levels_a_whole_one_does() {
        let Ok(gpu) = crate::gpu::GpuContext::headless() else {
            println!("skipped: no GPU adapter to test on");
            return;
        };
        let mut painter = EguiPainter::new(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb);
        let size = [301_u32, 203];
        let count = (size[0] * size[1]) as usize;
        let before: Vec<u8> = (0..count * 4)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 7) as u8)
            .collect();
        let rects = [
            [10_u32, 10, 50, 40],
            [250, 150, 301, 203],
            [123, 77, 124, 78],
            [300, 0, 301, 1],
        ];
        let mut after = before.clone();
        for [x0, y0, x1, y1] in rects {
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = ((y * size[0] + x) * 4) as usize;
                    after[at..at + 4].copy_from_slice(&[
                        255,
                        (x % 256) as u8,
                        (y % 256) as u8,
                        128,
                    ]);
                }
            }
        }
        TextureUpload::texture(&mut painter, 1, 1, size, 4, &before, false).expect("uploaded");
        TextureUpload::texture_changed(&mut painter, 1, 2, size, 4, &after, false, &|since| {
            assert_eq!(since, 1);
            Some(rects.to_vec())
        })
        .expect("uploaded again");
        TextureUpload::texture(&mut painter, 2, 1, size, 4, &after, false).expect("uploaded");
        let partial = read_levels(&painter, 1);
        let whole = read_levels(&painter, 2);
        assert_eq!(partial.len(), level_count(size) as usize);
        for (level, (got, want)) in partial.iter().zip(&whole).enumerate() {
            assert!(got == want, "level {level} differs");
        }
    }
}

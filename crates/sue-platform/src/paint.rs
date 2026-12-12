//! The egui painter: draws Sue's interface with `egui-wgpu` into the window
//! swap chain or an offscreen texture, and uploads the images it shows.

use std::borrow::Cow;
use std::collections::HashMap;

use crate::GpuContext;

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
        shown_and_written | wgpu::TextureUsages::RENDER_ATTACHMENT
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
    /// The whole chain is rebuilt after each upload, even when a stroke
    /// touched a corner of a huge canvas. Rebuilding only the texels a
    /// change reaches is the next step if this ever shows up in a profile.
    fn encode(&self, device: &wgpu::Device, steps: &[MipStep]) -> Option<wgpu::CommandBuffer> {
        if steps.is_empty() {
            return None;
        }
        let mut commands = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sue-halve"),
        });
        for step in steps {
            let target = wgpu::RenderPassColorAttachment {
                view: &step.write,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    // Every texel is drawn over, so what was there does not matter.
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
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
            pass.draw(0..3, 0..1);
        }
        Some(commands.finish())
    }
}

struct NativeImage {
    version: u64,
    size: [u32; 2],
    nearest: bool,
    texture: wgpu::Texture,
    /// The prepared passes that refill its smaller mip levels.
    mips: Vec<MipStep>,
    id: egui::TextureId,
    used: bool,
    /// When a painted frame first found it unused; `None` while frames
    /// draw it.
    idle_since: Option<std::time::Instant>,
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
fn image_sampler(nearest: bool) -> wgpu::SamplerDescriptor<'static> {
    let mut sampler = wgpu::SamplerDescriptor {
        label: Some("sue-image"),
        ..Default::default()
    };
    if !nearest {
        sampler.mag_filter = wgpu::FilterMode::Linear;
    }
    sampler.min_filter = wgpu::FilterMode::Linear;
    sampler.mipmap_filter = wgpu::MipmapFilterMode::Linear;
    sampler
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
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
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
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        textures.clear();
        self.sweep(std::time::Instant::now());
    }

    /// Frees the images no painted frame has drawn for [`IMAGE_KEEP`].
    /// Several windows paint with this one painter, each its own frame
    /// (a dialog in a window of its own, then the window under it): an
    /// image freed as soon as one frame did not draw it was freed by the
    /// dialog's frame and uploaded whole again for the window's next
    /// one, every frame the dialog was open; with a comic page that is
    /// over a hundred megabytes a frame.
    fn sweep(&mut self, now: std::time::Instant) {
        let renderer = &mut self.renderer;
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
        for (id, deltas) in &textures.set {
            for delta in deltas {
                self.renderer
                    .update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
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
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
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
        // Only the changed rectangles go up when the texture holds this
        // picture at full size already: a stroke sends what it painted,
        // not the whole canvas every frame.
        let [width, height] = size;
        let partial = self.images.get(&key).and_then(|image| {
            let fits = image.size == size
                && image.nearest == nearest
                && channels == 4
                && image.version != version
                && pixels.len() >= width as usize * height as usize * 4;
            fits.then(|| changed(image.version)).flatten()
        });
        let Some(rects) = partial else {
            return self.texture(key, version, size, channels, pixels, nearest);
        };
        let image = self.images.get_mut(&key)?;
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
        // The full size level just changed under the smaller ones.
        self.queue
            .submit(self.mips.encode(&self.device, &image.mips));
        image.version = version;
        image.used = true;
        Some(image.id)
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
        if let Some(image) = self.images.get_mut(&key)
            && image.version == version
            && image.nearest == nearest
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
        let reuse = self
            .images
            .get(&key)
            .is_some_and(|image| image.size == upload_size && image.nearest == nearest);
        if !reuse {
            if let Some(old) = self.images.remove(&key) {
                self.renderer.free_texture(&old.id);
            }
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("sue-image"),
                size: extent,
                mip_level_count: level_count(upload_size),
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
                image_sampler(nearest),
            );
            let mips = self.mips.steps(&self.device, &texture);
            self.images.insert(
                key,
                NativeImage {
                    version,
                    size: upload_size,
                    nearest,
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
        self.queue
            .submit(self.mips.encode(&self.device, &image.mips));
        image.version = version;
        image.used = true;
        Some(image.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let now = std::time::Instant::now();
        painter.sweep(now);
        painter.sweep(now);
        assert!(painter.images.contains_key(&1));
        painter.sweep(now + IMAGE_KEEP);
        assert!(!painter.images.contains_key(&1), "freed once unused");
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
}

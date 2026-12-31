//! Parts of a picture in more detail than its texture has, drawn over it.
//!
//! A part knows what the picture showed where it has something finer. The
//! shader reads the picture's texture as it is now and leaves out every
//! picture pixel that is not that any more, so what was just painted is
//! never hidden behind an older part, wherever the picture comes from
//! (this computer's processor, the graphics card, a window of a large
//! one), and nothing has to be told that it changed.

use std::borrow::Cow;
use std::collections::HashMap;

use super::IMAGE_KEEP;
use crate::time::Instant;

/// The bytes of new parts one drawing sends; the rest wait for the next.
/// A frame barely feels this much.
const PER_FRAME: usize = 4 << 20;

/// The bytes a corner of a part takes: where it is on the screen, where
/// in the part, and where the part is in the picture and how fine.
const CORNER: usize = 28;

const WGSL: &str = r"
struct View {
    // The size of the window in points.
    screen: vec2<f32>,
    // Where the picture's first pixel is in its texture.
    origin: vec2<i32>,
    // 1 where a finer pixel is as large as one of the screen.
    exact: i32,
    unused_a: i32,
    unused_b: i32,
    unused_c: i32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var picture: texture_2d<f32>;
@group(1) @binding(0) var cells: texture_2d<u32>;
@group(1) @binding(1) var detail: texture_2d<f32>;

struct Corner {
    @location(0) at: vec2<f32>,
    @location(1) inside: vec2<f32>,
    @location(2) place: vec3<i32>,
}

struct Spot {
    @builtin(position) at: vec4<f32>,
    // In picture pixels, from the part's first.
    @location(0) inside: vec2<f32>,
    // Where the part is in the picture, and how fine it is.
    @location(1) @interpolate(flat) place: vec3<i32>,
}

@vertex
fn corner(in: Corner) -> Spot {
    var out: Spot;
    out.at = vec4<f32>(
        2.0 * in.at.x / view.screen.x - 1.0,
        1.0 - 2.0 * in.at.y / view.screen.y,
        0.0,
        1.0,
    );
    out.inside = in.inside;
    out.place = in.place;
    return out;
}

fn color(known: u32) -> vec3<f32> {
    return unpack4x8unorm(known).rgb;
}

// Finer pixel `at` of the part of `size` picture pixels.
fn finer(at: vec2<i32>, size: vec2<i32>, scale: i32) -> vec3<f32> {
    let near = clamp(at, vec2<i32>(0, 0), size * scale - vec2<i32>(1, 1));
    let cell = near / scale;
    let known = textureLoad(cells, cell, 0).xy;
    if known.y == 0u {
        return color(known.x);
    }
    let block = i32(known.y) - 1;
    let across = i32(textureDimensions(detail).x) / scale;
    let first = vec2<i32>(block % across, block / across) * scale;
    return textureLoad(detail, first + near - cell * scale, 0).rgb;
}

fn seen(in: Spot) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(cells));
    let scale = in.place.z;
    let cell = clamp(vec2<i32>(floor(in.inside)), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    let known = textureLoad(cells, cell, 0).x;
    if (known >> 24u) == 0u {
        discard;
    }
    let whole = vec2<i32>(textureDimensions(picture));
    let shown = textureLoad(picture, (in.place.xy + cell + view.origin) % whole, 0).rgb;
    // Rounding may differ by a step or two between processors.
    if any(abs(shown - color(known)) > vec3<f32>(2.5 / 255.0)) {
        discard;
    }
    let at = in.inside * f32(scale);
    if view.exact == 1 {
        // A hair past the edge between two, never on it.
        return finer(vec2<i32>(floor(at + 0.00390625)), size, scale);
    }
    let low = floor(at - 0.5);
    let part = at - 0.5 - low;
    let first = vec2<i32>(low);
    let above = mix(
        finer(first, size, scale),
        finer(first + vec2<i32>(1, 0), size, scale),
        part.x,
    );
    let below = mix(
        finer(first + vec2<i32>(0, 1), size, scale),
        finer(first + vec2<i32>(1, 1), size, scale),
        part.x,
    );
    return mix(above, below, part.y);
}

// For a target that keeps the bytes of colors.
@fragment
fn as_bytes(in: Spot) -> @location(0) vec4<f32> {
    return vec4<f32>(seen(in), 1.0);
}

// For a target the GPU encodes: it takes light.
@fragment
fn as_light(in: Spot) -> @location(0) vec4<f32> {
    let bytes = seen(in);
    let low = bytes / 12.92;
    let high = pow((bytes + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(high, low, bytes <= vec3<f32>(0.04045)), 1.0);
}
";

/// A part of a picture in more detail, to draw over it.
#[derive(Clone, Copy, Debug)]
pub struct FinerPart<'a> {
    /// Tells it from every other part there is or was.
    pub key: u64,
    /// The picture pixels it is drawn over, `[x0, y0, x1, y1]`.
    pub core: [u32; 4],
    /// The picture pixels it knows: `core` and some around it.
    pub rect: [u32; 4],
    /// How many finer pixels a side a picture pixel has.
    pub scale: u32,
    /// For each picture pixel of `rect`, row by row: what the picture
    /// shows there (red in the lowest byte; the highest is 0 where this
    /// part is not to be drawn), and which block of `detail` has its finer
    /// pixels, counted from 1 (0: it is of one color).
    pub cells: &'a [[u32; 2]],
    /// The blocks, opaque RGBA8 of `scale` pixels a side each, in rows.
    pub detail: &'a [u8],
    /// The size of `detail` in pixels.
    pub detail_size: [u32; 2],
}

/// How finer parts lie over a picture on the screen.
#[derive(Clone, Copy, Debug)]
pub struct FinerView<'a> {
    /// The picture's texture, as this host gave it this frame.
    pub picture: egui::TextureId,
    /// Where in it the picture's first pixel is, across and down alike;
    /// past its edges the texture goes on from its other side.
    pub origin: u32,
    /// Where the picture's corners are on the screen, in points: top
    /// left, top right, bottom right, bottom left.
    pub corners: [egui::Pos2; 4],
    /// The picture's size.
    pub size: [u32; 2],
    /// A finer pixel is exactly as large as one of the screen, and
    /// upright: it is shown as it is, not blended with the ones beside it.
    pub exact: bool,
    /// The part of the screen the picture is shown in.
    pub clip: egui::Rect,
    /// The parts to draw.
    pub parts: &'a [FinerPart<'a>],
}

impl FinerView<'_> {
    /// Where picture position `[x, y]` is on the screen.
    fn at(&self, [x, y]: [u32; 2]) -> egui::Pos2 {
        let [from, right, _, down] = self.corners;
        from + (right - from) * (x as f32 / self.size[0].max(1) as f32)
            + (down - from) * (y as f32 / self.size[1].max(1) as f32)
    }
}

/// A part on the graphics card.
struct Sent {
    group: wgpu::BindGroup,
    used: bool,
    /// When a painted frame first found it unused.
    idle_since: Option<Instant>,
}

/// Draws finer parts and keeps the ones it was sent.
pub(super) struct Finer {
    pipeline: wgpu::RenderPipeline,
    view: wgpu::BindGroupLayout,
    part: wgpu::BindGroupLayout,
    sent: HashMap<u64, Sent>,
}

fn texture_entry(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

impl Finer {
    /// For drawing into targets of `format`.
    pub(super) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sue-finer"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(WGSL)),
        });
        let plain = wgpu::TextureSampleType::Float { filterable: false };
        let view = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sue-finer-view"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1, plain),
            ],
        });
        let part = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sue-finer-part"),
            entries: &[
                texture_entry(0, wgpu::TextureSampleType::Uint),
                texture_entry(1, plain),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sue-finer"),
            bind_group_layouts: &[Some(&view), Some(&part)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("sue-finer"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("corner"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: CORNER as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2,
                        1 => Float32x2,
                        2 => Sint32x3,
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if format.is_srgb() {
                    "as_light"
                } else {
                    "as_bytes"
                }),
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
        Self {
            pipeline,
            view,
            part,
            sent: HashMap::new(),
        }
    }

    /// The parts of `look` over `picture`, the texture that shows the
    /// picture, as a shape to add right after it; and whether some are
    /// left for the next frame.
    pub(super) fn shape(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picture: &wgpu::Texture,
        look: &FinerView<'_>,
    ) -> (Option<egui::Shape>, bool) {
        let (mut room, mut more) = (PER_FRAME, false);
        let mut corners = Vec::with_capacity(look.parts.len() * 6 * CORNER);
        let mut groups = Vec::with_capacity(look.parts.len());
        for part in look.parts {
            let Some(group) = self.group(device, queue, part, &mut room) else {
                more = true;
                continue;
            };
            groups.push(group);
            let [x0, y0, x1, y1] = part.core;
            for [x, y] in [[x0, y0], [x1, y0], [x1, y1], [x0, y0], [x1, y1], [x0, y1]] {
                let at = look.at([x, y]);
                let inside = [
                    x.wrapping_sub(part.rect[0]) as f32,
                    y.wrapping_sub(part.rect[1]) as f32,
                ];
                for value in [at.x, at.y, inside[0], inside[1]] {
                    corners.extend(value.to_le_bytes());
                }
                for value in [part.rect[0], part.rect[1], part.scale] {
                    corners.extend((value as i32).to_le_bytes());
                }
            }
        }
        if groups.is_empty() {
            return (None, more);
        }
        let buffer = |label, bytes: &[u8], usage| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: bytes.len() as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        let mut words = [0_u8; 32];
        for (index, value) in [look.origin, look.origin, u32::from(look.exact)]
            .into_iter()
            .enumerate()
        {
            words[8 + index * 4..12 + index * 4].copy_from_slice(&value.to_le_bytes());
        }
        let screen = buffer("sue-finer-view", &words, wgpu::BufferUsages::UNIFORM);
        let view = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sue-finer-view"),
            layout: &self.view,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: screen.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &picture.create_view(&wgpu::TextureViewDescriptor::default()),
                    ),
                },
            ],
        });
        let draw = Draw {
            pipeline: self.pipeline.clone(),
            corners: buffer("sue-finer", &corners, wgpu::BufferUsages::VERTEX),
            screen,
            view,
            groups,
        };
        let shape = egui_wgpu::Callback::new_paint_callback(look.clip, draw);
        (Some(shape.into()), more)
    }

    /// `part` on the graphics card, sent now if it was not and there is
    /// `room` for it.
    fn group(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        part: &FinerPart<'_>,
        room: &mut usize,
    ) -> Option<wgpu::BindGroup> {
        if let Some(sent) = self.sent.get_mut(&part.key) {
            sent.used = true;
            return Some(sent.group.clone());
        }
        let bytes = part.cells.len() * 8 + part.detail.len();
        // One larger than a frame's share goes when nothing else does.
        if bytes > *room && *room < PER_FRAME {
            return None;
        }
        *room = room.saturating_sub(bytes);
        let size = [part.rect[2] - part.rect[0], part.rect[3] - part.rect[1]];
        let cells: Vec<u8> = part
            .cells
            .iter()
            .flat_map(|[color, block]| [color.to_le_bytes(), block.to_le_bytes()])
            .flatten()
            .collect();
        let send = |label, format, size: [u32; 2], stride: u32, bytes: &[u8]| {
            let extent = wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size[0] * stride),
                    rows_per_image: Some(size[1]),
                },
                extent,
            );
            texture.create_view(&wgpu::TextureViewDescriptor::default())
        };
        let cells = send(
            "sue-finer-cells",
            wgpu::TextureFormat::Rg32Uint,
            size,
            8,
            &cells,
        );
        let detail = send(
            "sue-finer-detail",
            wgpu::TextureFormat::Rgba8Unorm,
            part.detail_size,
            4,
            part.detail,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sue-finer-part"),
            layout: &self.part,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&cells),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&detail),
                },
            ],
        });
        self.sent.insert(
            part.key,
            Sent {
                group: group.clone(),
                used: true,
                idle_since: None,
            },
        );
        Some(group)
    }

    /// Frees the parts no painted frame has drawn for a while (as
    /// `EguiPainter::sweep` does images).
    pub(super) fn sweep(&mut self, now: Instant) {
        self.sent.retain(|_, sent| {
            if std::mem::take(&mut sent.used) {
                sent.idle_since = None;
                return true;
            }
            let since = *sent.idle_since.get_or_insert(now);
            now.duration_since(since) < IMAGE_KEEP
        });
    }
}

/// One drawing of parts, ready for the frame's pass.
struct Draw {
    pipeline: wgpu::RenderPipeline,
    corners: wgpu::Buffer,
    /// What the shader knows of the view; the window's size is first.
    screen: wgpu::Buffer,
    view: wgpu::BindGroup,
    groups: Vec<wgpu::BindGroup>,
}

impl egui_wgpu::CallbackTrait for Draw {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        _resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let points = screen
            .size_in_pixels
            .map(|side| (side as f32 / screen.pixels_per_point).to_le_bytes());
        queue.write_buffer(&self.screen, 0, points.as_flattened());
        Vec::new()
    }

    fn paint(
        &self,
        info: egui::epaint::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        _resources: &egui_wgpu::CallbackResources,
    ) {
        // The corners are given for the whole window; what lies outside
        // the picture's part of it is cut off already.
        let [width, height] = info.screen_size_px.map(|side| side as f32);
        pass.set_viewport(0.0, 0.0, width, height, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.view, &[]);
        pass.set_vertex_buffer(0, self.corners.slice(..));
        for (index, group) in self.groups.iter().enumerate() {
            let first = index as u32 * 6;
            pass.set_bind_group(1, group, &[]);
            pass.draw(first..first + 6, 0..1);
        }
    }
}

#[cfg(test)]
mod tests;

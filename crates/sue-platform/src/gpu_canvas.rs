//! A GPU that composites pictures in tiles, for whoever knows how: the
//! pictures' pixels kept on the GPU as square pages, a program (WGSL)
//! that works out one pixel from a list of words, and a canvas texture
//! the program draws into, a rectangle at a time.
//!
//! The executor knows nothing of layers or blend modes. A caller (Sue's
//! picture engine) puts the pages it needs on the GPU, hands over a
//! program once, and then asks for tiles: each tile is a rectangle of a
//! canvas and the words its program reads for it. Settings travel in a
//! texture of words, never in an array of a uniform buffer, which
//! Direct3D's old shader compiler (FXC) turns into a loop over ten times
//! slower. Work is cut into short submissions, so a weak GPU is never
//! held long enough for the system to reset it; if the device is lost
//! all the same, [`CanvasGpu::is_lost`] says so and every call fails
//! until the caller starts again with a new device.
//!
//! The program is WGSL appended to [`PRELUDE`], which declares what it may
//! use and must end in a function
//! `fn composite(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32>`:
//! the color (RGBA, 0 to 1) of canvas pixel `pixel`, whose tile's words
//! are `word(first)` to `word(first + count - 1)`. What it answers is
//! written to the canvas, an `Rgba8Unorm` texture, rounded to the nearest
//! byte.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use wgpu::util::DeviceExt;

use crate::gpu::GpuContext;

mod filter;
mod mesh;

pub use filter::{FILTER_PARAMS, FILTER_PRELUDE, FilterJob};
pub use mesh::{MESH_PARAMS, MESH_PRELUDE, MeshJob};

/// The side of a page, in pixels.
pub const PAGE: u32 = 256;

/// Words in a row of the word texture.
const WORDS_WIDTH: u32 = 2048;

/// The size of a staging buffer page writes go into (one larger write
/// gets one of its own size): sent when full.
const STAGING_BYTES: u64 = 32 << 20;

/// The largest write sent through the queue directly when nothing is
/// staged (see `write_page`).
const DIRECT_BYTES: u64 = 64 << 10;

/// The size of the first staging buffer of a frame: each next one is
/// twice as big, up to [`STAGING_BYTES`], so a frame that sends one tile
/// does not make (and clear) 32 MiB for it.
const STAGING_FIRST: u64 = 256 << 10;

/// How much work one submission may hold: pixels times words, summed
/// over its tiles. About 2 ms on a small integrated GPU.
const BATCH_COST: u64 = 1 << 25;

/// What the program may use, ahead of its own source:
///
/// - `word(index) -> vec4<u32>`: the job's words;
/// - `color_texel(page, at) -> vec4<f32>`: pixel `at` (0 to 255 each way)
///   of a color page, straight RGBA, each byte read as `byte / 255`;
/// - `gray_texel(page, at) -> f32`: the same of a gray page;
/// - `coverage_texel(page, at) -> u32`: the same of a coverage page, 0
///   to 65535.
pub const PRELUDE: &str = r"
struct CanvasInfo {
    size: vec2<f32>,
    words_width: u32,
    pad: u32,
};

@group(0) @binding(2) var words: texture_2d<u32>;
@group(0) @binding(3) var<uniform> canvas: CanvasInfo;
@group(0) @binding(10) var color_pages_0: texture_2d_array<f32>;
@group(0) @binding(11) var color_pages_1: texture_2d_array<f32>;
@group(0) @binding(12) var color_pages_2: texture_2d_array<f32>;
@group(0) @binding(13) var color_pages_3: texture_2d_array<f32>;
@group(0) @binding(14) var color_pages_4: texture_2d_array<f32>;
@group(0) @binding(15) var color_pages_5: texture_2d_array<f32>;
@group(0) @binding(16) var color_pages_6: texture_2d_array<f32>;
@group(0) @binding(20) var gray_pages_0: texture_2d_array<f32>;
@group(0) @binding(21) var gray_pages_1: texture_2d_array<f32>;
@group(0) @binding(22) var gray_pages_2: texture_2d_array<f32>;
@group(0) @binding(23) var gray_pages_3: texture_2d_array<f32>;
@group(0) @binding(30) var coverage_pages_0: texture_2d_array<u32>;
@group(0) @binding(31) var coverage_pages_1: texture_2d_array<u32>;
@group(0) @binding(32) var coverage_pages_2: texture_2d_array<u32>;

fn word(index: u32) -> vec4<u32> {
    let width = canvas.words_width;
    return textureLoad(words, vec2<i32>(i32(index % width), i32(index / width)), 0);
}

// Where a page is: 256 pages a layer, in Morton order (see `place`).
fn page_spread(bits: u32) -> u32 {
    return (bits & 1u) | ((bits >> 1u) & 2u) | ((bits >> 2u) & 4u) | ((bits >> 3u) & 8u);
}

fn page_texel(page: u32, at: vec2<i32>) -> vec3<i32> {
    let cell = page & 255u;
    let corner = vec2<i32>(i32(page_spread(cell)), i32(page_spread(cell >> 1u))) * 256;
    return vec3<i32>(corner + at, i32(page >> 8u));
}

// Which texture array a layer of pages is in and its layer there (see
// `chunk_of`).
fn page_chunk(layer: u32) -> vec2<u32> {
    if (layer < 2u) {
        return vec2<u32>(0u, layer);
    }
    let c = firstLeadingBit(layer);
    return vec2<u32>(c, layer - (1u << c));
}

fn color_texel(page: u32, at: vec2<i32>) -> vec4<f32> {
    let p = page_texel(page, at);
    let k = page_chunk(u32(p.z));
    let l = i32(k.y);
    switch k.x {
        case 0u: {
            return textureLoad(color_pages_0, p.xy, l, 0);
        }
        case 1u: {
            return textureLoad(color_pages_1, p.xy, l, 0);
        }
        case 2u: {
            return textureLoad(color_pages_2, p.xy, l, 0);
        }
        case 3u: {
            return textureLoad(color_pages_3, p.xy, l, 0);
        }
        case 4u: {
            return textureLoad(color_pages_4, p.xy, l, 0);
        }
        case 5u: {
            return textureLoad(color_pages_5, p.xy, l, 0);
        }
        default: {
            return textureLoad(color_pages_6, p.xy, l, 0);
        }
    }
}

fn gray_texel(page: u32, at: vec2<i32>) -> f32 {
    let p = page_texel(page, at);
    let k = page_chunk(u32(p.z));
    let l = i32(k.y);
    switch k.x {
        case 0u: {
            return textureLoad(gray_pages_0, p.xy, l, 0).r;
        }
        case 1u: {
            return textureLoad(gray_pages_1, p.xy, l, 0).r;
        }
        case 2u: {
            return textureLoad(gray_pages_2, p.xy, l, 0).r;
        }
        default: {
            return textureLoad(gray_pages_3, p.xy, l, 0).r;
        }
    }
}

fn coverage_texel(page: u32, at: vec2<i32>) -> u32 {
    let p = page_texel(page, at);
    let k = page_chunk(u32(p.z));
    let l = i32(k.y);
    switch k.x {
        case 0u: {
            return textureLoad(coverage_pages_0, p.xy, l, 0).r;
        }
        case 1u: {
            return textureLoad(coverage_pages_1, p.xy, l, 0).r;
        }
        default: {
            return textureLoad(coverage_pages_2, p.xy, l, 0).r;
        }
    }
}

struct TileOut {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) ops: vec2<u32>,
};

// Each tile is drawn as two triangles over its rectangle; its header word
// says where the rectangle is and where its words are.
@vertex
fn tile_vertex(
    @builtin(vertex_index) corner: u32,
    @builtin(instance_index) tile: u32,
) -> TileOut {
    let head = word(tile);
    let x0 = f32(head.x & 0xffffu);
    let y0 = f32(head.x >> 16u);
    let x1 = f32(head.y & 0xffffu);
    let y1 = f32(head.y >> 16u);
    var xs = array<f32, 6>(x0, x1, x0, x0, x1, x1);
    var ys = array<f32, 6>(y0, y0, y1, y1, y0, y1);
    var out: TileOut;
    let at = vec2<f32>(xs[corner], ys[corner]);
    out.position = vec4<f32>(
        at.x / canvas.size.x * 2.0 - 1.0,
        1.0 - at.y / canvas.size.y * 2.0,
        0.0,
        1.0,
    );
    out.ops = head.zw;
    return out;
}

@fragment
fn tile_fragment(input: TileOut) -> @location(0) vec4<f32> {
    return composite(vec2<i32>(input.position.xy), input.ops.x, input.ops.y);
}
";

/// What a page holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageKind {
    /// Four bytes a pixel, straight RGBA.
    Color,
    /// One byte a pixel.
    Gray,
    /// Two bytes a pixel, little end first: a brush stroke's coverage.
    Coverage,
}

impl PageKind {
    fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::Color => wgpu::TextureFormat::Rgba8Unorm,
            Self::Gray => wgpu::TextureFormat::R8Unorm,
            Self::Coverage => wgpu::TextureFormat::R16Uint,
        }
    }

    /// How many texture arrays its pages may take (see [`chunk_of`]): as
    /// many as keep the program under 16 textures.
    const fn chunks(self) -> u32 {
        match self {
            Self::Color => 7,
            Self::Gray => 4,
            Self::Coverage => 3,
        }
    }

    /// The first binding of its texture arrays.
    const fn first_binding(self) -> u32 {
        match self {
            Self::Color => 10,
            Self::Gray => 20,
            Self::Coverage => 30,
        }
    }

    /// Bytes a pixel.
    #[must_use]
    pub fn bytes(self) -> u32 {
        match self {
            Self::Color => 4,
            Self::Gray => 1,
            Self::Coverage => 2,
        }
    }
}

/// A page of one kind, by its place on the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Page(pub u32);

/// One tile of a job: a rectangle `[x0, y0, x1, y1]` of the canvas and
/// the words its program reads for it.
#[derive(Clone, Copy, Debug)]
pub struct Tile<'a> {
    /// Canvas pixels.
    pub rect: [u32; 4],
    /// The program's words for every pixel of it.
    pub words: &'a [[u32; 4]],
}

/// Why the GPU did not do what was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CanvasGpuError {
    /// The device is gone (reset, removed, out of memory).
    Lost,
    /// The program did not compile, with the compiler's words.
    Program(String),
    /// No such program or canvas, or a rectangle outside its canvas.
    Unknown,
    /// No room for another page.
    Full,
    /// The GPU said no, with its words.
    Failed(String),
}

impl std::fmt::Display for CanvasGpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lost => write!(f, "the GPU device is lost"),
            Self::Program(words) => write!(f, "the GPU program does not compile: {words}"),
            Self::Unknown => write!(f, "no such GPU program, canvas or place"),
            Self::Full => write!(f, "no room on the GPU for another page"),
            Self::Failed(words) => write!(f, "the GPU failed: {words}"),
        }
    }
}

impl std::error::Error for CanvasGpuError {}

/// A GPU that composites in tiles (see the module). Nothing in it names a
/// GPU library, so the picture engine and the studios use it without one.
pub trait CanvasGpu {
    /// A page of `kind` to write to; what it holds is unknown until it is
    /// written.
    ///
    /// # Errors
    /// [`CanvasGpuError::Full`] when the GPU has no room for it.
    fn alloc_page(&mut self, kind: PageKind) -> Result<Page, CanvasGpuError>;

    /// Gives `page` back.
    fn free_page(&mut self, kind: PageKind, page: Page);

    /// How many pages of `kind` are in use.
    fn pages_used(&self, kind: PageKind) -> u32;

    /// Writes `size` pixels of `bytes` (rows `stride` bytes apart, as
    /// many bytes a pixel as `kind` takes) to `page` at pixel `at`. The
    /// writes wait to be sent together with the next job.
    fn write_page(
        &mut self,
        kind: PageKind,
        page: Page,
        at: [u32; 2],
        size: [u32; 2],
        bytes: &[u8],
        stride: usize,
    );

    /// Makes program `key` from `source` (see [`PRELUDE`]), unless it is
    /// made already.
    ///
    /// # Errors
    /// [`CanvasGpuError::Program`] when it does not compile.
    fn program(&mut self, key: u64, source: &str) -> Result<(), CanvasGpuError>;

    /// Whether program `key` is made, starting to make it from `source`
    /// beside the caller when it is not (making a program can take a
    /// second, which a frame must not wait for). `false` until it is.
    ///
    /// # Errors
    /// As [`Self::program`], once making it failed.
    fn program_ready(&mut self, key: u64, source: &str) -> Result<bool, CanvasGpuError> {
        self.program(key, source).map(|()| true)
    }

    /// Starts making program `key` from `source` beside the interface,
    /// for later, where programs are made on a thread of their own; does
    /// nothing where they are made then and there (the browser), so it
    /// never makes the interface wait.
    fn program_soon(&mut self, key: u64, source: &str) {
        let _ = (key, source);
    }

    /// How many bytes of pages one picture may keep on this GPU; a
    /// picture that needs more is left to the CPU.
    fn budget(&self) -> u64 {
        BUDGET_INTEGRATED
    }

    /// Makes canvas `key` of `size` pixels, or makes it again (cleared)
    /// at another size; `true` when it was made (what it holds is new).
    ///
    /// # Errors
    /// When the GPU cannot.
    fn canvas(&mut self, key: u64, size: [u32; 2]) -> Result<bool, CanvasGpuError>;

    /// Draws `tiles` into canvas `canvas` with program `program`, in as
    /// many short submissions as they need. What the tiles leave out of
    /// the canvas stays as it was.
    ///
    /// # Errors
    /// An unknown program or canvas, a tile outside the canvas, or a lost
    /// device.
    fn run(&mut self, program: u64, canvas: u64, tiles: &[Tile<'_>]) -> Result<(), CanvasGpuError>;

    /// Reads `rect` of canvas `canvas` back, four bytes a pixel, row by
    /// row (for tests; it waits for the GPU).
    ///
    /// # Errors
    /// An unknown canvas, a rectangle outside it, or a lost device.
    fn read(&mut self, canvas: u64, rect: [u32; 4]) -> Result<Vec<u8>, CanvasGpuError>;

    /// `true` once the device is lost: everything fails from then on.
    fn is_lost(&self) -> bool;

    /// Waits until the GPU has done everything it was given (to time
    /// it; the interface never waits).
    fn finish(&mut self) {}

    /// A number naming this canvas and its device: another one (a new
    /// device after a loss) holds none of the pages sent to this one.
    fn device(&self) -> u64 {
        0
    }

    /// Gives canvas `key` back.
    fn free_canvas(&mut self, key: u64);

    /// About how many bytes of GPU memory its pages and canvases take.
    fn memory(&self) -> u64;

    /// Makes mesh program `key` from `source` (after [`MESH_PRELUDE`]),
    /// its vertices `stride` floats each, beside the caller as
    /// [`Self::program_ready`] does; `true` once it can draw.
    ///
    /// # Errors
    /// A program that does not compile, or a GPU that draws no meshes.
    fn mesh_ready(&mut self, key: u64, source: &str, stride: u32) -> Result<bool, CanvasGpuError> {
        let _ = (key, source, stride);
        Err(CanvasGpuError::Unknown)
    }

    /// Draws `job` with mesh program `key` and copies the result into
    /// the color pages it names, with no readback.
    ///
    /// # Errors
    /// An unknown program, a malformed job, or a lost device.
    fn draw_mesh(&mut self, key: u64, job: &MeshJob<'_>) -> Result<(), CanvasGpuError> {
        let _ = (key, job);
        Err(CanvasGpuError::Unknown)
    }

    /// Reads the top left `size` of the last mesh job's result back,
    /// four bytes a pixel (for tests; it waits for the GPU).
    ///
    /// # Errors
    /// No mesh job yet, or a lost device.
    fn read_mesh(&mut self, size: [u32; 2]) -> Result<Vec<u8>, CanvasGpuError> {
        let _ = size;
        Err(CanvasGpuError::Unknown)
    }

    /// Gives back the memory mesh jobs keep from one to the next (a drag
    /// ended).
    fn mesh_done(&mut self) {}

    /// Makes filter program `key` from `source` (after
    /// [`FILTER_PRELUDE`]) beside the caller, as [`Self::program_ready`]
    /// does; `true` once it can run.
    ///
    /// # Errors
    /// A program that does not compile, or a GPU that runs no filters.
    fn filter_ready(&mut self, key: u64, source: &str) -> Result<bool, CanvasGpuError> {
        let _ = (key, source);
        Err(CanvasGpuError::Unknown)
    }

    /// Runs `job` with filter program `key` and copies the result into
    /// the color pages it names, with no readback.
    ///
    /// # Errors
    /// An unknown program, a malformed job (a layer larger than the GPU
    /// takes), or a lost device.
    fn draw_filter(&mut self, key: u64, job: &FilterJob<'_>) -> Result<(), CanvasGpuError> {
        let _ = (key, job);
        Err(CanvasGpuError::Unknown)
    }

    /// Draws the next part of `job` as [`Self::draw_filter`] draws all of
    /// it: a band of rows of a pass, a submit of its own short enough
    /// that the screen hardly waits behind it, and nothing while the part
    /// before is still on the GPU. `start` begins the job again (it, or
    /// the layer, changed); a half drawn one is dropped. `true` once all
    /// of it is drawn and copied into its pages, which keep what they
    /// held until then. Call it again, a frame later say, until then.
    ///
    /// # Errors
    /// As [`Self::draw_filter`].
    fn draw_filter_part(
        &mut self,
        key: u64,
        job: &FilterJob<'_>,
        start: bool,
    ) -> Result<bool, CanvasGpuError> {
        let _ = start;
        self.draw_filter(key, job).map(|()| true)
    }

    /// Reads the last filter job's whole result back, four bytes a pixel
    /// (for tests; it waits for the GPU).
    ///
    /// # Errors
    /// No filter job yet, or a lost device.
    fn read_filter(&mut self) -> Result<Vec<u8>, CanvasGpuError> {
        Err(CanvasGpuError::Unknown)
    }

    /// Gives back the memory filter jobs keep from one to the next (a
    /// filter's dialog closed).
    fn filter_done(&mut self) {}

    /// The most bytes filter jobs kept on the GPU (their textures) since
    /// the last [`Self::filter_done`].
    fn filter_bytes(&self) -> u64 {
        0
    }
}

/// What one picture's pages may take on a discrete GPU.
pub const BUDGET_DISCRETE: u64 = 2 << 30;
/// What one picture's pages may take on an integrated GPU, which shares
/// the computer's memory.
pub const BUDGET_INTEGRATED: u64 = 512 << 20;
/// What one picture's pages may take on a phone or tablet.
pub const BUDGET_MOBILE: u64 = 256 << 20;

/// A program being made beside the interface.
type Making = std::sync::mpsc::Receiver<Result<wgpu::RenderPipeline, CanvasGpuError>>;

/// The composite programs of every [`GpuCanvas`] on one device, and the
/// layout of what they read: made once and shared, so the canvas that
/// measures the GPU at launch (`TextureUpload::canvas_gpu_probe`) and the
/// canvas that shows pictures never make the same program twice.
#[derive(Clone)]
pub(crate) struct Programs(Arc<ProgramsInner>);

struct ProgramsInner {
    inputs: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    made: std::sync::Mutex<HashMap<u64, wgpu::RenderPipeline>>,
    making: std::sync::Mutex<HashMap<u64, Making>>,
}

impl Programs {
    /// The layout of the inputs and no program yet, on `device`.
    #[cfg_attr(
        target_arch = "wasm32",
        expect(
            clippy::arc_with_non_send_sync,
            reason = "the web has one thread; elsewhere wgpu's objects are Send"
        )
    )]
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let texture = |binding, sample_type, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: if binding == 2 {
                wgpu::ShaderStages::VERTEX_FRAGMENT
            } else {
                wgpu::ShaderStages::FRAGMENT
            },
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let mut entries = vec![
            texture(
                2,
                wgpu::TextureSampleType::Uint,
                wgpu::TextureViewDimension::D2,
            ),
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ];
        for kind in [PageKind::Color, PageKind::Gray, PageKind::Coverage] {
            let sample = if kind == PageKind::Coverage {
                wgpu::TextureSampleType::Uint
            } else {
                float
            };
            for chunk in 0..kind.chunks() {
                entries.push(texture(
                    kind.first_binding() + chunk,
                    sample,
                    wgpu::TextureViewDimension::D2Array,
                ));
            }
        }
        let inputs = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sue-canvas"),
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sue-canvas"),
            bind_group_layouts: &[Some(&inputs)],
            immediate_size: 0,
        });
        Self(Arc::new(ProgramsInner {
            inputs,
            layout,
            made: std::sync::Mutex::new(HashMap::new()),
            making: std::sync::Mutex::new(HashMap::new()),
        }))
    }

    fn made(&self) -> std::sync::MutexGuard<'_, HashMap<u64, wgpu::RenderPipeline>> {
        self.0
            .made
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn making(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Making>> {
        self.0
            .making
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Program `key`, if it is made.
    fn get(&self, key: u64) -> Option<wgpu::RenderPipeline> {
        self.made().get(&key).cloned()
    }

    /// Program `key` on `device` from `source`, made now when nobody has
    /// made or started it (waiting for one being made).
    fn make(
        &self,
        device: &wgpu::Device,
        key: u64,
        source: &str,
    ) -> Result<wgpu::RenderPipeline, CanvasGpuError> {
        if let Some(made) = self.get(key) {
            return Ok(made);
        }
        let started = self.making().remove(&key);
        let pipeline = match started {
            Some(making) => making.recv().map_err(|_| CanvasGpuError::Lost)??,
            None => make_program(device, &self.0.layout, source)?,
        };
        self.made().insert(key, pipeline.clone());
        Ok(pipeline)
    }

    /// Whether program `key` is made, starting to make it from `source`
    /// on a thread of its own when nobody has.
    fn ready(&self, device: &wgpu::Device, key: u64, source: &str) -> Result<bool, CanvasGpuError> {
        if self.made().contains_key(&key) {
            return Ok(true);
        }
        // On the web wgpu's objects stay on the page's thread: made there
        // and then.
        #[cfg(target_arch = "wasm32")]
        return self.make(device, key, source).map(|_| true);
        #[cfg(not(target_arch = "wasm32"))]
        self.ready_beside(device, key, source)
    }

    /// [`Self::ready`] where threads may hold wgpu's objects.
    #[cfg(not(target_arch = "wasm32"))]
    fn ready_beside(
        &self,
        device: &wgpu::Device,
        key: u64,
        source: &str,
    ) -> Result<bool, CanvasGpuError> {
        let mut making = self.making();
        if let Some(started) = making.get(&key) {
            return match started.try_recv() {
                Ok(made) => {
                    making.remove(&key);
                    drop(making);
                    self.made().insert(key, made?);
                    Ok(true)
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => Ok(false),
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    making.remove(&key);
                    Err(CanvasGpuError::Lost)
                }
            };
        }
        let (send, receive) = std::sync::mpsc::channel();
        let (device_owned, layout, text) =
            (device.clone(), self.0.layout.clone(), source.to_owned());
        let started = std::thread::Builder::new()
            .name("sue-canvas-program".to_owned())
            .spawn(move || {
                let _ = send.send(make_program(&device_owned, &layout, &text));
            });
        if started.is_err() {
            drop(making);
            return self.make(device, key, source).map(|_| true);
        }
        making.insert(key, receive);
        Ok(false)
    }
}

/// Makes the render pipeline of a composite program from `source`.
fn make_program(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    source: &str,
) -> Result<wgpu::RenderPipeline, CanvasGpuError> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let text = format!("{PRELUDE}\n{source}");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sue-canvas"),
        source: wgpu::ShaderSource::Wgsl(text.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sue-canvas"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("tile_vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("tile_fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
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
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(CanvasGpuError::Program(error.to_string()));
    }
    Ok(pipeline)
}

/// Pages a layer of the page texture holds at most: 16 by 16.
const PAGES_A_LAYER: u32 = 256;

/// Where page `page` is: its top left pixel and its layer. A layer's
/// pages go in Morton order, so the first 4, 16 and 64 pages fill the top
/// left 2, 4 and 8 pages square and a texture can grow without moving
/// any page.
fn place(page: u32) -> ([u32; 2], u32) {
    let cell = page % PAGES_A_LAYER;
    let spread = |bits: u32| (bits & 1) | ((bits >> 1) & 2) | ((bits >> 2) & 4) | ((bits >> 3) & 8);
    (
        [spread(cell) * PAGE, spread(cell >> 1) * PAGE],
        page / PAGES_A_LAYER,
    )
}

/// Which texture array (chunk) layer `layer` of the pages is in, and its
/// layer there: chunk 0 holds layers 0 and 1 and grows in size, chunk `c`
/// from 1 on holds layers `2^c` to `2^(c+1) - 1` at full size. Pages
/// grow by making the next chunk, so nothing is ever copied but chunk
/// 0's first few megabytes.
fn chunk_of(layer: u32) -> (u32, u32) {
    if layer < 2 {
        (0, layer)
    } else {
        let chunk = 31 - layer.leading_zeros();
        (chunk, layer - (1 << chunk))
    }
}

/// The layers chunk `chunk` holds.
const fn chunk_layers(chunk: u32) -> u32 {
    if chunk == 0 { 2 } else { 1 << chunk }
}

/// The pages of one kind: texture arrays of square layers (see
/// [`chunk_of`]) made as pages are taken.
struct Pages {
    /// Chunk 0 first; `None` for those not needed yet.
    chunks: Vec<Option<wgpu::Texture>>,
    /// What a chunk not made yet is bound as.
    spare: wgpu::Texture,
    /// Chunk 0's side.
    side: u32,
    /// Pages a layer may hold (fewer than [`PAGES_A_LAYER`] on a GPU
    /// whose textures are smaller than 4096 pixels).
    per_layer: u32,
    max_side: u32,
    max_layers: u32,
    free: Vec<u32>,
    taken: Vec<bool>,
    next: u32,
    used: u32,
}

impl Pages {
    fn new(device: &wgpu::Device, kind: PageKind, limits: &wgpu::Limits) -> Self {
        let max_side = (limits.max_texture_dimension_2d / PAGE)
            .clamp(1, 16)
            .next_power_of_two()
            .min(16)
            * PAGE;
        let max_side = if max_side > limits.max_texture_dimension_2d {
            max_side / 2
        } else {
            max_side
        };
        let across = max_side / PAGE;
        // Two layers a texture at least: OpenGL takes a texture of one
        // layer for a plain 2D one, and an array view of it then reads
        // zeros.
        let layers = limits.max_texture_array_layers.clamp(1, 2);
        let mut chunks = vec![None; kind.chunks() as usize];
        chunks[0] = Some(page_texture(device, kind, PAGE, layers));
        let room = (1_u32 << kind.chunks()).min(limits.max_texture_array_layers.max(1));
        Self {
            chunks,
            spare: page_texture(device, kind, 1, layers),
            side: PAGE,
            per_layer: across * across,
            max_side,
            max_layers: room,
            free: Vec::new(),
            taken: Vec::new(),
            next: 0,
            used: 0,
        }
    }

    /// The next page never taken, if there is room for it.
    fn fresh(&mut self) -> Option<u32> {
        if self.next % PAGES_A_LAYER >= self.per_layer {
            self.next = (self.next / PAGES_A_LAYER + 1) * PAGES_A_LAYER;
        }
        let page = self.next;
        if page >= 0xffff || page / PAGES_A_LAYER >= self.max_layers {
            return None;
        }
        self.next += 1;
        Some(page)
    }

    /// Whether page `page` has no texture to go in yet.
    fn needs_room(&self, page: u32) -> bool {
        let ([x, y], layer) = place(page);
        match chunk_of(layer) {
            (0, _) => x.max(y) + PAGE > self.side,
            (chunk, _) => self.chunks.get(chunk as usize).is_none_or(Option::is_none),
        }
    }

    /// The texture page `page` is in, and its layer there.
    fn texture_of(&self, page: u32) -> Option<(&wgpu::Texture, u32)> {
        let (_, layer) = place(page);
        let (chunk, local) = chunk_of(layer);
        let texture = self.chunks.get(chunk as usize)?.as_ref()?;
        Some((texture, local))
    }

    /// Bytes its textures take.
    fn bytes(&self, kind: PageKind) -> u64 {
        self.chunks
            .iter()
            .flatten()
            .map(|texture| {
                let size = texture.size();
                u64::from(size.width)
                    * u64::from(size.height)
                    * u64::from(size.depth_or_array_layers)
                    * u64::from(kind.bytes())
            })
            .sum()
    }
}

fn page_texture(device: &wgpu::Device, kind: PageKind, side: u32, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sue-canvas-pages"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: kind.format(),
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// A write of a page waiting to be sent: where it goes and where its rows
/// are in the staging bytes.
struct Waiting {
    kind: PageKind,
    page: u32,
    at: [u32; 2],
    size: [u32; 2],
    offset: u64,
    row: u32,
}

struct Canvas {
    texture: wgpu::Texture,
    /// Its full size level, drawn into.
    view: wgpu::TextureView,
    size: [u32; 2],
    info: wgpu::Buffer,
}

/// Mip levels of a texture of `size`, down to 1 by 1.
fn levels(size: [u32; 2]) -> u32 {
    32 - size[0].max(size[1]).max(1).leading_zeros()
}

/// [`CanvasGpu`] on a wgpu device.
pub struct GpuCanvas {
    /// Its number (see [`CanvasGpu::device`]).
    id: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    lost: Arc<AtomicBool>,
    color: Pages,
    gray: Pages,
    coverage: Pages,
    view_formats: &'static [wgpu::TextureFormat],
    words: wgpu::Texture,
    word_rows: u32,
    max_rows: u32,
    programs: Programs,
    budget: u64,
    canvases: HashMap<u64, Canvas>,
    waiting: Vec<Waiting>,
    /// The staging buffer the waiting writes are in, mapped, and how
    /// many of its bytes they take.
    staging: Option<wgpu::Buffer>,
    staged: u64,
    /// The size of the next staging buffer (see [`STAGING_FIRST`]).
    staging_next: u64,
    batch_cost: u64,
    /// The mesh passes, made when first wanted.
    mesh: Option<mesh::MeshState>,
    /// The filter passes, made when first wanted.
    filter: Option<filter::FilterState>,
}

impl std::fmt::Debug for GpuCanvas {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCanvas")
            .field("color_pages", &self.color.used)
            .field("gray_pages", &self.gray.used)
            .field("canvases", &self.canvases.len())
            .finish_non_exhaustive()
    }
}

fn words_texture(device: &wgpu::Device, rows: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sue-canvas-words"),
        size: wgpu::Extent3d {
            width: WORDS_WIDTH,
            height: rows,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

impl GpuCanvas {
    /// An executor on `gpu`'s device. It takes over the device's lost
    /// callback to know when the device goes.
    #[must_use]
    pub fn new(gpu: &GpuContext) -> Self {
        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        gpu.device
            .set_device_lost_callback(move |_, _| flag.store(true, Ordering::Relaxed));
        let programs = Programs::new(&gpu.device);
        Self::on(&gpu.device, &gpu.queue, &[], lost, programs)
    }

    /// An executor on `device`, whose canvases also allow views in
    /// `view_formats` (for the painter that shows them); `lost` is set
    /// when the device goes. It shares `programs` with the other
    /// executors on the device.
    pub(crate) fn on(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view_formats: &'static [wgpu::TextureFormat],
        lost: Arc<AtomicBool>,
        programs: Programs,
    ) -> Self {
        let device = device.clone();
        let limits = device.limits();
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            color: Pages::new(&device, PageKind::Color, &limits),
            gray: Pages::new(&device, PageKind::Gray, &limits),
            coverage: Pages::new(&device, PageKind::Coverage, &limits),
            view_formats,
            words: words_texture(&device, 1),
            word_rows: 1,
            max_rows: limits.max_texture_dimension_2d,
            device,
            queue: queue.clone(),
            lost,
            programs,
            budget: BUDGET_INTEGRATED,
            canvases: HashMap::new(),
            waiting: Vec::new(),
            staging: None,
            staged: 0,
            staging_next: STAGING_FIRST,
            batch_cost: BATCH_COST,
            mesh: None,
            filter: None,
        }
    }

    /// Sets how many bytes of pages one picture may keep (see
    /// [`CanvasGpu::budget`]).
    pub fn set_budget(&mut self, bytes: u64) {
        self.budget = bytes;
    }

    /// Sets how much work one submission may hold (pixels times words),
    /// so a test can see the work cut into many.
    pub fn set_batch_cost(&mut self, cost: u64) {
        self.batch_cost = cost.max(1);
    }

    /// Reads `rect` of `texture` back, four bytes a pixel, row by row.
    fn read_texture(
        &mut self,
        texture: &wgpu::Texture,
        rect: [u32; 4],
    ) -> Result<Vec<u8>, CanvasGpuError> {
        let [x0, y0, x1, y1] = rect;
        let (width, height) = (x1 - x0, y1 - y0);
        let unpadded = width * 4;
        let padded = unpadded.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sue-canvas-read"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sue-canvas-read"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: x0, y: y0, z: 0 },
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
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|error| CanvasGpuError::Failed(error.to_string()))?;
        receiver
            .recv()
            .map_err(|_| CanvasGpuError::Lost)?
            .map_err(|error| CanvasGpuError::Failed(error.to_string()))?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| CanvasGpuError::Failed(error.to_string()))?;
        let mut out = Vec::with_capacity((unpadded * height) as usize);
        for row in mapped.chunks(padded as usize) {
            out.extend_from_slice(&row[..unpadded as usize]);
        }
        drop(mapped);
        buffer.unmap();
        Ok(out)
    }

    /// Lets a layer of the page textures hold only `count` pages, so a
    /// test sees them grow in layers.
    #[cfg(test)]
    fn limit_pages_per_layer(&mut self, count: u32) {
        self.color.per_layer = count.clamp(1, self.color.per_layer);
        self.gray.per_layer = count.clamp(1, self.gray.per_layer);
        self.coverage.per_layer = count.clamp(1, self.coverage.per_layer);
    }

    fn pages_mut(&mut self, kind: PageKind) -> &mut Pages {
        match kind {
            PageKind::Color => &mut self.color,
            PageKind::Gray => &mut self.gray,
            PageKind::Coverage => &mut self.coverage,
        }
    }

    fn check(&self) -> Result<(), CanvasGpuError> {
        if self.lost.load(Ordering::Relaxed) {
            Err(CanvasGpuError::Lost)
        } else {
            Ok(())
        }
    }

    /// Makes room for page `page` of `kind`: chunk 0 made larger with
    /// its pages copied over (a few megabytes at most), or a new chunk
    /// with nothing to copy.
    fn grow(&mut self, kind: PageKind, page: u32) {
        let device = self.device.clone();
        let pages = self.pages_mut(kind);
        let ([x, y], layer) = place(page);
        let (chunk, _) = chunk_of(layer);
        if chunk > 0 {
            let first = 1_u32 << chunk;
            let layers = chunk_layers(chunk).min(pages.max_layers.saturating_sub(first).max(1));
            let texture = page_texture(&device, kind, pages.max_side, layers);
            if let Some(slot) = pages.chunks.get_mut(chunk as usize) {
                *slot = Some(texture);
            }
            return;
        }
        let mut side = pages.side;
        while side < x.max(y) + PAGE {
            side *= 2;
        }
        let side = side.min(pages.max_side);
        let Some(old) = pages.chunks[0].take() else {
            return;
        };
        if side == pages.side {
            pages.chunks[0] = Some(old);
            return;
        }
        let layers = old.size().depth_or_array_layers;
        let texture = page_texture(&device, kind, side, layers);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("sue-canvas-grow"),
        });
        encoder.copy_texture_to_texture(
            old.as_image_copy(),
            texture.as_image_copy(),
            wgpu::Extent3d {
                width: pages.side,
                height: pages.side,
                depth_or_array_layers: layers,
            },
        );
        self.queue.submit([encoder.finish()]);
        let pages = self.pages_mut(kind);
        pages.chunks[0] = Some(texture);
        pages.side = side;
    }

    /// Sends the page writes waiting, all from one staging buffer.
    fn flush(&mut self) {
        let Some(staging) = self.staging.take() else {
            return;
        };
        self.staged = 0;
        staging.unmap();
        if self.waiting.is_empty() {
            return;
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("sue-canvas-writes"),
            });
        for write in &self.waiting {
            let pages = match write.kind {
                PageKind::Color => &self.color,
                PageKind::Gray => &self.gray,
                PageKind::Coverage => &self.coverage,
            };
            let Some((texture, layer)) = pages.texture_of(write.page) else {
                continue;
            };
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &staging,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: write.offset,
                        bytes_per_row: Some(write.row),
                        rows_per_image: Some(write.size[1]),
                    },
                },
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: {
                        let ([x, y], _) = place(write.page);
                        wgpu::Origin3d {
                            x: x + write.at[0],
                            y: y + write.at[1],
                            z: layer,
                        }
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: write.size[0],
                    height: write.size[1],
                    depth_or_array_layers: 1,
                },
            );
        }
        self.queue.submit([encoder.finish()]);
        self.waiting.clear();
    }

    fn bind(&self, canvas: &Canvas) -> wgpu::BindGroup {
        let array = |texture: &wgpu::Texture| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            })
        };
        let mut views = Vec::new();
        for (kind, pages) in [
            (PageKind::Color, &self.color),
            (PageKind::Gray, &self.gray),
            (PageKind::Coverage, &self.coverage),
        ] {
            for (chunk, texture) in pages.chunks.iter().enumerate() {
                let texture = texture.as_ref().unwrap_or(&pages.spare);
                views.push((kind.first_binding() + chunk as u32, array(texture)));
            }
        }
        let words = self
            .words
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&words),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: canvas.info.as_entire_binding(),
            },
        ];
        entries.extend(views.iter().map(|(binding, view)| wgpu::BindGroupEntry {
            binding: *binding,
            resource: wgpu::BindingResource::TextureView(view),
        }));
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sue-canvas"),
            layout: &self.programs.0.inputs,
            entries: &entries,
        })
    }

    /// Cuts `tiles` into submissions of at most the batch cost (and as
    /// many words as the word texture can grow to), each at least one
    /// tile.
    fn batches(&self, tiles: &[Tile<'_>]) -> Vec<std::ops::Range<usize>> {
        let room = u64::from(self.max_rows) * u64::from(WORDS_WIDTH);
        let mut out = Vec::new();
        let (mut start, mut cost, mut words) = (0, 0_u64, 0_u64);
        for (index, tile) in tiles.iter().enumerate() {
            let [x0, y0, x1, y1] = tile.rect;
            let pixels = u64::from(x1.saturating_sub(x0)) * u64::from(y1.saturating_sub(y0));
            let own = pixels * (tile.words.len() as u64 + 1);
            let need = tile.words.len() as u64 + 1;
            if index > start && (cost + own > self.batch_cost || words + need > room) {
                out.push(start..index);
                (start, cost, words) = (index, 0, 0);
            }
            cost += own;
            words += need;
        }
        if start < tiles.len() {
            out.push(start..tiles.len());
        }
        out
    }

    /// Writes the words of `tiles` (headers first, then each tile's
    /// words) to the word texture, growing it as needed.
    fn write_words(&mut self, tiles: &[Tile<'_>]) {
        let total: usize = tiles.len() + tiles.iter().map(|tile| tile.words.len()).sum::<usize>();
        let rows = (total as u32).div_ceil(WORDS_WIDTH).max(1);
        if rows > self.word_rows {
            let rows = rows.max(self.word_rows * 2).min(self.max_rows);
            self.words = words_texture(&self.device, rows);
            self.word_rows = rows;
        }
        let mut texels: Vec<u32> = Vec::with_capacity(rows as usize * WORDS_WIDTH as usize * 4);
        let mut first = tiles.len() as u32;
        for tile in tiles {
            let [x0, y0, x1, y1] = tile.rect;
            let count = tile.words.len() as u32;
            texels.extend_from_slice(&[x0 | (y0 << 16), x1 | (y1 << 16), first, count]);
            first += count;
        }
        for tile in tiles {
            for word in tile.words {
                texels.extend_from_slice(word);
            }
        }
        texels.resize(rows as usize * WORDS_WIDTH as usize * 4, 0);
        let bytes: Vec<u8> = texels.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.queue.write_texture(
            self.words.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(WORDS_WIDTH * 16),
                rows_per_image: Some(rows),
            },
            wgpu::Extent3d {
                width: WORDS_WIDTH,
                height: rows,
                depth_or_array_layers: 1,
            },
        );
    }
}

impl CanvasGpu for GpuCanvas {
    fn alloc_page(&mut self, kind: PageKind) -> Result<Page, CanvasGpuError> {
        self.check()?;
        let pages = self.pages_mut(kind);
        let page = match pages.free.pop() {
            Some(page) => page,
            None => {
                let page = pages.fresh().ok_or(CanvasGpuError::Full)?;
                if pages.needs_room(page) {
                    // Writes waiting for the old texture land there first.
                    self.flush();
                    self.grow(kind, page);
                }
                page
            }
        };
        let pages = self.pages_mut(kind);
        if pages.taken.len() <= page as usize {
            pages.taken.resize(page as usize + 1, false);
        }
        pages.taken[page as usize] = true;
        pages.used += 1;
        Ok(Page(page))
    }

    fn free_page(&mut self, kind: PageKind, page: Page) {
        let pages = self.pages_mut(kind);
        if let Some(taken) = pages.taken.get_mut(page.0 as usize)
            && *taken
        {
            *taken = false;
            pages.free.push(page.0);
            pages.used -= 1;
        }
    }

    fn pages_used(&self, kind: PageKind) -> u32 {
        match kind {
            PageKind::Color => self.color.used,
            PageKind::Gray => self.gray.used,
            PageKind::Coverage => self.coverage.used,
        }
    }

    fn write_page(
        &mut self,
        kind: PageKind,
        page: Page,
        at: [u32; 2],
        size: [u32; 2],
        bytes: &[u8],
        stride: usize,
    ) {
        let [width, height] = [
            size[0].min(PAGE.saturating_sub(at[0])),
            size[1].min(PAGE.saturating_sub(at[1])),
        ];
        let pages = match kind {
            PageKind::Color => &self.color,
            PageKind::Gray => &self.gray,
            PageKind::Coverage => &self.coverage,
        };
        if width == 0 || height == 0 || !pages.taken.get(page.0 as usize).copied().unwrap_or(false)
        {
            return;
        }
        let line = (width * kind.bytes()) as usize;
        if bytes.len() < stride * (height as usize - 1) + line {
            return;
        }
        let row = (line as u32).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let need = u64::from(row) * u64::from(height);
        // A small write with nothing staged (a stroke's tile, the
        // measurement's square) goes through the queue, which keeps its
        // own staging memory: no buffer made for it. It lands before any
        // staged copy sent later, so the order of writes holds.
        if self.staging.is_none()
            && need <= DIRECT_BYTES
            && let Some((texture, layer)) = pages.texture_of(page.0)
        {
            let ([x, y], _) = place(page.0);
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: x + at[0],
                        y: y + at[1],
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &bytes[..stride * (height as usize - 1) + line],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride as u32),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            return;
        }
        let mut offset = self.staged.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        if self
            .staging
            .as_ref()
            .is_none_or(|staging| offset + need > staging.size())
        {
            // Sent in parts as they fill: the copies start while the next
            // pages are made, and a picture of a thousand pages never
            // holds them all in memory twice.
            self.flush();
            let size = need.max(self.staging_next);
            self.staging_next = (size * 2).min(STAGING_BYTES);
            self.staging = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("sue-canvas-staging"),
                size,
                usage: wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            }));
            offset = 0;
        }
        let Some(staging) = self.staging.as_ref() else {
            return;
        };
        {
            // Straight into the GPU's staging memory, the one copy made.
            let Ok(mut view) = staging.slice(offset..offset + need).get_mapped_range_mut() else {
                return;
            };
            for y in 0..height as usize {
                let to = y * row as usize;
                view.slice(to..to + line)
                    .copy_from_slice(&bytes[y * stride..y * stride + line]);
            }
        }
        self.staged = offset + need;
        self.waiting.push(Waiting {
            kind,
            page: page.0,
            at,
            size: [width, height],
            offset,
            row,
        });
    }

    fn program(&mut self, key: u64, source: &str) -> Result<(), CanvasGpuError> {
        self.check()?;
        self.programs.make(&self.device, key, source).map(|_| ())
    }

    fn program_ready(&mut self, key: u64, source: &str) -> Result<bool, CanvasGpuError> {
        self.check()?;
        self.programs.ready(&self.device, key, source)
    }

    fn program_soon(&mut self, key: u64, source: &str) {
        #[cfg(not(target_arch = "wasm32"))]
        if self.check().is_ok() && !self.programs.made().contains_key(&key) {
            let _ = self.programs.ready_beside(&self.device, key, source);
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (key, source);
    }

    fn budget(&self) -> u64 {
        self.budget
    }

    fn canvas(&mut self, key: u64, size: [u32; 2]) -> Result<bool, CanvasGpuError> {
        self.check()?;
        let limit = self.max_rows.min(u32::from(u16::MAX));
        if size[0] == 0 || size[1] == 0 || size[0] > limit || size[1] > limit {
            return Err(CanvasGpuError::Unknown);
        }
        if self
            .canvases
            .get(&key)
            .is_some_and(|canvas| canvas.size == size)
        {
            return Ok(false);
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sue-canvas"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: levels(size),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: self.view_formats,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            base_mip_level: 0,
            mip_level_count: Some(1),
            ..Default::default()
        });
        let mut info = Vec::with_capacity(16);
        info.extend_from_slice(&(size[0] as f32).to_le_bytes());
        info.extend_from_slice(&(size[1] as f32).to_le_bytes());
        info.extend_from_slice(&WORDS_WIDTH.to_le_bytes());
        info.extend_from_slice(&0_u32.to_le_bytes());
        let info = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("sue-canvas-info"),
                contents: &info,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        self.canvases.insert(
            key,
            Canvas {
                texture,
                view,
                size,
                info,
            },
        );
        Ok(true)
    }

    fn run(&mut self, program: u64, canvas: u64, tiles: &[Tile<'_>]) -> Result<(), CanvasGpuError> {
        self.check()?;
        let size = self
            .canvases
            .get(&canvas)
            .ok_or(CanvasGpuError::Unknown)?
            .size;
        let Some(pipeline) = self.programs.get(program) else {
            return Err(CanvasGpuError::Unknown);
        };
        if tiles.iter().any(|tile| {
            let [x0, y0, x1, y1] = tile.rect;
            x0 > x1 || y0 > y1 || x1 > size[0] || y1 > size[1]
        }) {
            return Err(CanvasGpuError::Unknown);
        }
        self.flush();
        self.staging_next = STAGING_FIRST;
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        for batch in self.batches(tiles) {
            let tiles = &tiles[batch];
            self.write_words(tiles);
            let target = &self.canvases[&canvas];
            let group = self.bind(target);
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("sue-canvas"),
                });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("sue-canvas"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, Some(&group), &[]);
                pass.draw(0..6, 0..tiles.len() as u32);
            }
            self.queue.submit([encoder.finish()]);
        }
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(CanvasGpuError::Failed(error.to_string()));
        }
        self.check()
    }

    fn device(&self) -> u64 {
        self.id
    }

    fn finish(&mut self) {
        self.flush();
        self.staging_next = STAGING_FIRST;
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
    }

    fn read(&mut self, canvas: u64, rect: [u32; 4]) -> Result<Vec<u8>, CanvasGpuError> {
        self.check()?;
        let target = self.canvases.get(&canvas).ok_or(CanvasGpuError::Unknown)?;
        let [x0, y0, x1, y1] = rect;
        if x0 >= x1 || y0 >= y1 || x1 > target.size[0] || y1 > target.size[1] {
            return Err(CanvasGpuError::Unknown);
        }
        let texture = target.texture.clone();
        self.read_texture(&texture, rect)
    }

    fn mesh_ready(&mut self, key: u64, source: &str, stride: u32) -> Result<bool, CanvasGpuError> {
        self.mesh_program_ready(key, source, stride)
    }

    fn draw_mesh(&mut self, key: u64, job: &MeshJob<'_>) -> Result<(), CanvasGpuError> {
        self.run_mesh(key, job)
    }

    fn read_mesh(&mut self, size: [u32; 2]) -> Result<Vec<u8>, CanvasGpuError> {
        self.read_mesh_target(size)
    }

    fn mesh_done(&mut self) {
        self.mesh_targets_done();
    }

    fn filter_ready(&mut self, key: u64, source: &str) -> Result<bool, CanvasGpuError> {
        self.filter_program_ready(key, source)
    }

    fn draw_filter(&mut self, key: u64, job: &FilterJob<'_>) -> Result<(), CanvasGpuError> {
        self.run_filter(key, job)
    }

    fn draw_filter_part(
        &mut self,
        key: u64,
        job: &FilterJob<'_>,
        start: bool,
    ) -> Result<bool, CanvasGpuError> {
        self.run_filter_part(key, job, start)
    }

    fn read_filter(&mut self) -> Result<Vec<u8>, CanvasGpuError> {
        self.read_filter_target()
    }

    fn filter_done(&mut self) {
        self.filter_targets_done();
    }

    fn filter_bytes(&self) -> u64 {
        self.filter_memory()
    }

    fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }

    fn free_canvas(&mut self, key: u64) {
        self.canvases.remove(&key);
    }

    fn memory(&self) -> u64 {
        let pages = |pages: &Pages, kind: PageKind| pages.bytes(kind);
        let canvases: u64 = self
            .canvases
            .values()
            .map(|canvas| u64::from(canvas.size[0]) * u64::from(canvas.size[1]) * 4 * 4 / 3)
            .sum();
        pages(&self.color, PageKind::Color)
            + pages(&self.gray, PageKind::Gray)
            + pages(&self.coverage, PageKind::Coverage)
            + canvases
    }
}

impl GpuCanvas {
    /// The texture of canvas `key` (all its mip levels; the programs draw
    /// the first) and its size.
    pub(crate) fn canvas_texture(&self, key: u64) -> Option<(&wgpu::Texture, [u32; 2])> {
        self.canvases
            .get(&key)
            .map(|canvas| (&canvas.texture, canvas.size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A device to test on, or `None` with a word in the output.
    fn gpu() -> Option<GpuContext> {
        match GpuContext::headless_for_tests() {
            Ok(gpu) => {
                println!("on {}", gpu.adapter_label());
                Some(gpu)
            }
            Err(error) => {
                println!("skipped: no GPU adapter to test on ({error})");
                None
            }
        }
    }

    /// Shows a color page where the tile's first word names it, or the
    /// gray page of its second word as gray.
    const SHOW_PAGE: &str = r"
fn composite(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32> {
    let head = word(first);
    let at = pixel - vec2<i32>(i32(head.z), i32(head.w));
    if (head.x == 0u) {
        return color_texel(head.y, at);
    }
    let v = gray_texel(head.y, at);
    return vec4<f32>(v, v, v, 1.0);
}
";

    fn noise(seed: u32, count: usize) -> Vec<u8> {
        (0..count)
            .map(|i| ((i as u32 ^ seed).wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    #[test]
    fn pages_go_up_and_come_back_through_a_program() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut canvas = GpuCanvas::new(&gpu);
        // More pages than the first texture holds: a page a layer, so
        // they go into 3 texture arrays, and what was written before the
        // growth stays.
        canvas.limit_pages_per_layer(1);
        let mut pages = Vec::new();
        let mut contents = Vec::new();
        for index in 0..7_u32 {
            let page = canvas.alloc_page(PageKind::Color).expect("a page");
            let bytes = noise(index, (PAGE * PAGE * 4) as usize);
            canvas.write_page(
                PageKind::Color,
                page,
                [0, 0],
                [PAGE, PAGE],
                &bytes,
                (PAGE * 4) as usize,
            );
            pages.push(page);
            contents.push(bytes);
        }
        assert_eq!(canvas.pages_used(PageKind::Color), 7);
        // A gray page written in part: a 10 by 3 piece at (5, 7).
        let gray = canvas.alloc_page(PageKind::Gray).expect("a gray page");
        canvas.write_page(
            PageKind::Gray,
            gray,
            [0, 0],
            [PAGE, PAGE],
            &vec![0; (PAGE * PAGE) as usize],
            PAGE as usize,
        );
        let piece = noise(99, 30);
        canvas.write_page(PageKind::Gray, gray, [5, 7], [10, 3], &piece, 10);
        canvas.program(1, SHOW_PAGE).expect("compiles");
        canvas.canvas(1, [PAGE * 4, PAGE * 2]).expect("a canvas");
        let words: Vec<[[u32; 4]; 1]> = (0..8_u32)
            .map(|index| {
                let (x, y) = ((index % 4) * PAGE, (index / 4) * PAGE);
                if index < 7 {
                    [[0, pages[index as usize].0, x, y]]
                } else {
                    [[1, gray.0, x, y]]
                }
            })
            .collect();
        let tiles: Vec<Tile<'_>> = words
            .iter()
            .enumerate()
            .map(|(index, words)| {
                let (x, y) = ((index as u32 % 4) * PAGE, (index as u32 / 4) * PAGE);
                Tile {
                    rect: [x, y, x + PAGE, y + PAGE],
                    words,
                }
            })
            .collect();
        canvas.run(1, 1, &tiles).expect("drawn");
        for (index, want) in contents.iter().enumerate() {
            let (x, y) = ((index as u32 % 4) * PAGE, (index as u32 / 4) * PAGE);
            let got = canvas.read(1, [x, y, x + PAGE, y + PAGE]).expect("read");
            assert!(got == *want, "page {index} came back changed");
        }
        let got = canvas
            .read(1, [3 * PAGE + 5, PAGE + 7, 3 * PAGE + 15, PAGE + 10])
            .expect("read");
        for (at, value) in piece.iter().enumerate() {
            assert_eq!(
                got[at * 4..at * 4 + 4],
                [*value, *value, *value, 255],
                "gray {at}"
            );
        }
        // A page given back is the next one taken.
        canvas.free_page(PageKind::Color, pages[3]);
        assert_eq!(canvas.pages_used(PageKind::Color), 6);
        assert_eq!(canvas.alloc_page(PageKind::Color), Ok(pages[3]));
    }

    #[test]
    fn a_program_is_made_beside_the_caller_and_then_ready() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut canvas = GpuCanvas::new(&gpu);
        let mut tries = 0;
        while !canvas.program_ready(5, SHOW_PAGE).expect("made") {
            tries += 1;
            assert!(tries < 3000, "the program was never made");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(canvas.program_ready(5, SHOW_PAGE).expect("made"));
        // Asked for at once while it is being made, it is waited for.
        assert!(!canvas.program_ready(6, SHOW_PAGE).expect("started") || tries == 0);
        canvas.program(6, SHOW_PAGE).expect("made");
        assert!(canvas.program_ready(6, SHOW_PAGE).expect("made"));
        // A program that does not compile says so once it is done.
        let mut broken = canvas.program_ready(7, "fn composite(");
        while broken == Ok(false) {
            std::thread::sleep(std::time::Duration::from_millis(10));
            broken = canvas.program_ready(7, "fn composite(");
        }
        assert!(matches!(broken, Err(CanvasGpuError::Program(_))));
    }

    #[test]
    fn pages_go_in_morton_order_a_layer_at_a_time() {
        assert_eq!(place(0), ([0, 0], 0));
        assert_eq!(place(1), ([PAGE, 0], 0));
        assert_eq!(place(2), ([0, PAGE], 0));
        assert_eq!(place(3), ([PAGE, PAGE], 0));
        assert_eq!(place(4), ([2 * PAGE, 0], 0));
        assert_eq!(place(255), ([15 * PAGE, 15 * PAGE], 0));
        assert_eq!(place(256 + 6), ([2 * PAGE, PAGE], 1));
    }

    #[test]
    fn work_is_cut_into_short_submissions_and_leaves_the_rest() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut canvas = GpuCanvas::new(&gpu);
        canvas
            .program(
                2,
                r"
fn composite(pixel: vec2<i32>, first: u32, count: u32) -> vec4<f32> {
    let w = word(first + count - 1u);
    return vec4<f32>(f32(w.x) / 255.0, f32(w.y) / 255.0, f32(count) / 255.0, 1.0);
}
",
            )
            .expect("compiles");
        canvas.canvas(2, [64, 64]).expect("a canvas");
        let lists: Vec<Vec<[u32; 4]>> = (0..64_u32)
            .map(|index| (0..=index % 5).map(|n| [index, n, 0, 0]).collect())
            .collect();
        let tiles: Vec<Tile<'_>> = lists
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != 9)
            .map(|(index, words)| {
                let (x, y) = ((index as u32 % 8) * 8, (index as u32 / 8) * 8);
                Tile {
                    rect: [x, y, x + 8, y + 8],
                    words,
                }
            })
            .collect();
        // A few tiles a submission.
        canvas.set_batch_cost(64 * 8);
        assert!(canvas.batches(&tiles).len() > 10);
        canvas.run(2, 2, &tiles).expect("drawn");
        let all = canvas.read(2, [0, 0, 64, 64]).expect("read");
        for index in 0..64_u32 {
            let (x, y) = ((index % 8) * 8 + 3, (index / 8) * 8 + 5);
            let at = ((y * 64 + x) * 4) as usize;
            let want = if index == 9 {
                // Left out: as a new canvas is.
                [0, 0, 0, 0]
            } else {
                [index as u8, (index % 5) as u8, (index % 5 + 1) as u8, 255]
            };
            assert_eq!(all[at..at + 4], want, "tile {index}");
        }
    }

    /// A mesh program that draws each vertex where it says, in its own
    /// color, and finishes with that color.
    const FLAT_MESH: &str = r"
struct Seen {
    @builtin(position) at: vec4<f32>,
    @location(0) tint: vec4<f32>,
}

@vertex
fn mesh_vertex(@location(0) place: vec4<f32>, @location(1) tint: vec4<f32>) -> Seen {
    return Seen(vec4<f32>(place.xyz, 1.0), tint);
}

@fragment
fn mesh_fragment(seen: Seen) -> SurfaceOut {
    return SurfaceOut(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(seen.at.z), seen.tint);
}

@vertex
fn shadow_vertex(@location(0) place: vec4<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(place.xyz, 1.0);
}

@fragment
fn shadow_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(at.z);
}

@vertex
fn guide_vertex(@location(0) start: vec4<f32>, @location(1) end: vec4<f32>) -> @builtin(position) vec4<f32> {
    return vec4<f32>(start.xy, 0.0, 1.0);
}

@fragment
fn guide_fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}

@fragment
fn edge_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}

@fragment
fn finish_fragment(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(g_color, vec2<i32>(at.xy), 0);
}
";

    #[test]
    fn a_mesh_is_drawn_nearest_first_into_a_page_with_no_readback() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut canvas = GpuCanvas::new(&gpu);
        while !canvas.mesh_ready(7, FLAT_MESH, 8).expect("compiles") {
            std::thread::yield_now();
        }
        let page = canvas.alloc_page(PageKind::Color).expect("a page");
        canvas.write_page(
            PageKind::Color,
            page,
            [0, 0],
            [PAGE, PAGE],
            &vec![9; (PAGE * PAGE * 4) as usize],
            (PAGE * 4) as usize,
        );
        // A near blue triangle and, after it, a far red one over the
        // same top left corner: blue stays in front.
        let corner = |x: f32, y: f32, z: f32, tint: [f32; 4]| {
            [x, y, z, 1.0, tint[0], tint[1], tint[2], tint[3]]
        };
        let (blue, red) = ([0.0, 0.0, 1.0, 1.0], [1.0, 0.0, 0.0, 1.0]);
        let vertices: Vec<f32> = [
            corner(-1.0, 1.0, 0.2, blue),
            corner(0.0, 1.0, 0.2, blue),
            corner(-1.0, -1.0, 0.2, blue),
            corner(-1.0, 1.0, 0.6, red),
            corner(1.0, 1.0, 0.6, red),
            corner(-1.0, 0.0, 0.6, red),
        ]
        .concat();
        // The page holds the canvas square at (1, 0); the drawn
        // rectangle is that square.
        let job = MeshJob {
            rect: [PAGE, 0, 2 * PAGE, PAGE],
            solid: 0,
            stride: 8,
            vertices: &vertices,
            indices: &[0, 1, 2, 3, 4, 5],
            guides: &[],
            params: &[[0.0; 4]],
            shadow: Some(64),
            relief: None,
            pages: &[([1, 0], page)],
        };
        canvas.draw_mesh(7, &job).expect("drawn");
        canvas.program(1, SHOW_PAGE).expect("compiles");
        canvas.canvas(1, [PAGE, PAGE]).expect("a canvas");
        let words = [[0, page.0, 0, 0]];
        canvas
            .run(
                1,
                1,
                &[Tile {
                    rect: [0, 0, PAGE, PAGE],
                    words: &words,
                }],
            )
            .expect("shown");
        let got = canvas.read(1, [0, 0, PAGE, PAGE]).expect("read");
        let at = |x: u32, y: u32| {
            let i = ((y * PAGE + x) * 4) as usize;
            [got[i], got[i + 1], got[i + 2], got[i + 3]]
        };
        assert_eq!(at(10, 10), [0, 0, 255, 255], "the near one in front");
        assert_eq!(at(200, 10), [255, 0, 0, 255], "the far one where alone");
        assert_eq!(at(200, 200), [0, 0, 0, 0], "nothing where neither is");
        assert_eq!(
            canvas.read_mesh([2, 1]).expect("read")[..4],
            [0, 0, 255, 255]
        );
        // A job that names no program, or a malformed one, is refused.
        assert!(canvas.draw_mesh(8, &job).is_err());
        assert!(canvas.draw_mesh(7, &MeshJob { stride: 6, ..job }).is_err());
        // A job with the last one's number is drawn from what is there
        // already, one with another number or none from its own.
        let far = &vertices[24..];
        let first = |canvas: &mut GpuCanvas, solid, vertices: &[f32]| {
            let job = MeshJob {
                solid,
                vertices,
                indices: &[0, 1, 2],
                ..job
            };
            canvas.draw_mesh(7, &job).expect("drawn");
            canvas.read_mesh([2, 1]).expect("read")[..4].to_vec()
        };
        let (blue, red) = ([0, 0, 255, 255], [255, 0, 0, 255]);
        assert_eq!(first(&mut canvas, 3, &vertices), blue);
        assert_eq!(first(&mut canvas, 3, far), blue, "the one of number 3");
        assert_eq!(first(&mut canvas, 4, far), red);
        assert_eq!(first(&mut canvas, 0, &vertices), blue);
        assert_eq!(first(&mut canvas, 0, far), red);
        assert_eq!(first(&mut canvas, 4, &vertices), blue, "none kept since");
        canvas.mesh_done();
        assert_eq!(first(&mut canvas, 4, far), red, "given back");
    }

    #[test]
    fn a_program_that_does_not_compile_is_an_error_not_a_crash() {
        let Some(gpu) = gpu() else {
            return;
        };
        let mut canvas = GpuCanvas::new(&gpu);
        let result = canvas.program(3, "fn composite(pixel: vec2<i32>) -> f32 { return nope; }");
        assert!(
            matches!(result, Err(CanvasGpuError::Program(_))),
            "{result:?}"
        );
        canvas.canvas(3, [8, 8]).expect("a canvas");
        assert_eq!(canvas.run(3, 3, &[]), Err(CanvasGpuError::Unknown));
        assert!(!canvas.is_lost());
    }
}

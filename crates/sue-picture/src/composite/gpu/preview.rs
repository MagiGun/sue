//! A layer shown from triangles drawn on the GPU (a 3D layer while
//! something on it is dragged), in place of its own pixels: drawn into
//! pages in the layer's own squares, which the composite program reads
//! as it reads any layer's, with nothing read back. The layer's own
//! raster is not touched.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use sue_core::EntityId;
use sue_platform::{CanvasGpu, MeshJob, PAGE, Page, PageKind};

use super::{GpuCompositor, GpuRenderError, paged_word};

/// What a layer is drawn from while it shows a preview: the triangles
/// and how to draw them, as plain data (see [`MeshJob`]).
#[derive(Clone, Debug, Default)]
pub struct LayerMesh {
    /// The layer it stands in for.
    pub layer: EntityId,
    /// Its mesh program's number and text (after
    /// [`sue_platform::MESH_PRELUDE`]).
    pub program: (u64, &'static str),
    /// The layer's pixels drawn, `[x0, y0, x1, y1]`; the layer shows
    /// nothing outside them.
    pub rect: [u32; 4],
    /// What it is made of. The next preview with the same one sends the
    /// GPU nothing but its parameters.
    pub solid: Arc<Solid>,
    /// The program's parameters.
    pub params: Vec<[f32; 4]>,
    /// The side of the shadow map, if any.
    pub shadow: Option<u32>,
}

/// The triangles of a [`LayerMesh`].
#[derive(Debug, Default)]
pub struct Solid {
    /// Floats a vertex takes, a multiple of 4.
    pub stride: u32,
    /// The vertices.
    pub vertices: Vec<f32>,
    /// Three a triangle.
    pub indices: Vec<u32>,
    /// Lines on the surface.
    pub guides: Vec<[f32; 8]>,
    /// A table of floats the program reads, its size and values.
    pub relief: Option<([u32; 2], Arc<Vec<f32>>)>,
    /// Names it to the GPU, once it was sent (see [`MeshJob::solid`]).
    pub(crate) number: OnceLock<u64>,
}

impl Solid {
    /// Its number, no other solid's.
    fn number(&self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        *self
            .number
            .get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// The preview a compositor shows and the pages it is drawn in.
#[derive(Default)]
pub(super) struct Preview {
    mesh: Option<Arc<LayerMesh>>,
    /// The mesh last drawn into the pages.
    drawn: Option<Arc<LayerMesh>>,
    /// The pages of the canvas squares it covers, with their stamps.
    pages: HashMap<[u32; 2], (Page, u64)>,
    /// The last render read the preview in place of its layer.
    shown: Cell<bool>,
    /// Its pages are ready to read this frame.
    ready: bool,
}

impl Preview {
    pub(super) fn release(&mut self, gpu: &mut dyn CanvasGpu) {
        for (_, (page, _)) in self.pages.drain() {
            gpu.free_page(PageKind::Color, page);
        }
        self.drawn = None;
        self.ready = false;
    }

    /// Forgets its pages (their device is gone).
    pub(super) fn forget(&mut self) {
        self.pages.clear();
        self.drawn = None;
        self.ready = false;
    }

    pub(super) fn bytes(&self) -> u64 {
        self.pages.len() as u64 * u64::from(PAGE * PAGE * 4)
    }
}

impl GpuCompositor {
    /// Shows `mesh`'s layer drawn from its triangles in place of its own
    /// pixels from the next render on, or, with `None`, the layer as it
    /// is again. Until the mesh program is made the layer shows its own
    /// pixels (see [`Self::preview_shown`]).
    pub fn set_preview(&mut self, mesh: Option<Arc<LayerMesh>>) {
        self.preview.mesh = mesh;
    }

    /// `true` when the last render showed the preview in place of its
    /// layer: its program was made and the layer is drawn by the
    /// composite program itself (a layer baked on the CPU shows its own
    /// pixels).
    #[must_use]
    pub fn preview_shown(&self) -> bool {
        self.preview.shown.get()
    }

    /// Draws the preview into its pages if it changed.
    pub(super) fn sync_preview(
        &mut self,
        gpu: &mut dyn CanvasGpu,
        size: [u32; 2],
    ) -> Result<(), GpuRenderError> {
        self.preview.shown.set(false);
        let Some(mesh) = self.preview.mesh.clone() else {
            if !self.preview.pages.is_empty() || self.preview.drawn.is_some() {
                self.preview.release(gpu);
                gpu.mesh_done();
            }
            return Ok(());
        };
        if self
            .preview
            .drawn
            .as_ref()
            .is_some_and(|drawn| Arc::ptr_eq(drawn, &mesh))
        {
            return Ok(());
        }
        self.preview.ready = false;
        let (key, source) = mesh.program;
        let solid = &mesh.solid;
        if !gpu.mesh_ready(key, source, solid.stride)? {
            return Ok(());
        }
        // In the layer's own pixels (a 3D layer is the canvas's size).
        let _ = size;
        let [x0, y0, x1, y1] = mesh.rect;
        // The squares it covers, each with a page; the rest given back.
        let mut wanted = Vec::new();
        if x1 > x0 && y1 > y0 {
            for sy in y0 / PAGE..y1.div_ceil(PAGE) {
                for sx in x0 / PAGE..x1.div_ceil(PAGE) {
                    wanted.push([sx, sy]);
                }
            }
        }
        let stale: Vec<[u32; 2]> = self
            .preview
            .pages
            .keys()
            .filter(|square| !wanted.contains(square))
            .copied()
            .collect();
        for square in stale {
            if let Some((page, _)) = self.preview.pages.remove(&square) {
                gpu.free_page(PageKind::Color, page);
            }
        }
        let mut pages = Vec::with_capacity(wanted.len());
        for square in wanted {
            let page = match self.preview.pages.get(&square) {
                Some((page, _)) => *page,
                None => gpu.alloc_page(PageKind::Color)?,
            };
            // Squares the rectangle covers in part are cleared first.
            let whole = square[0] * PAGE >= x0
                && square[1] * PAGE >= y0
                && (square[0] + 1) * PAGE <= x1
                && (square[1] + 1) * PAGE <= y1;
            if !whole {
                gpu.write_page(
                    PageKind::Color,
                    page,
                    [0, 0],
                    [PAGE, PAGE],
                    &vec![0; (PAGE * PAGE * 4) as usize],
                    (PAGE * 4) as usize,
                );
            }
            self.stamp += 1;
            self.preview.pages.insert(square, (page, self.stamp));
            pages.push((square, page));
        }
        if !pages.is_empty() {
            gpu.draw_mesh(
                key,
                &MeshJob {
                    rect: [x0, y0, x1, y1],
                    solid: solid.number(),
                    stride: solid.stride,
                    vertices: &solid.vertices,
                    indices: &solid.indices,
                    guides: &solid.guides,
                    params: &mesh.params,
                    shadow: mesh.shadow,
                    relief: solid
                        .relief
                        .as_ref()
                        .map(|(size, values)| (*size, values.as_slice())),
                    pages: &pages,
                },
            )?;
        }
        self.preview.drawn = Some(mesh);
        self.preview.ready = true;
        Ok(())
    }

    /// The word reading the preview over the canvas tile at `tile` in
    /// place of layer `layer`'s own (placed at `offset`), `Some(None)`
    /// where it is empty; `None` when the layer shows no preview.
    pub(super) fn preview_word(
        &self,
        layer: Option<EntityId>,
        offset: [i64; 2],
        tile: [i64; 2],
        stamps: &Cell<u64>,
    ) -> Option<Option<[u32; 4]>> {
        let mesh = self.preview.mesh.as_ref()?;
        if !self.preview.ready || layer != Some(mesh.layer) {
            return None;
        }
        self.preview.shown.set(true);
        let pages = &self.preview.pages;
        Some(
            paged_word(offset, tile, |x, y| {
                if x < 0 || y < 0 {
                    return (super::NO_PAGE, 0);
                }
                pages
                    .get(&[x as u32, y as u32])
                    .map_or((super::NO_PAGE, 0), |(page, stamp)| (page.0, *stamp))
            })
            .map(|(word, stamp)| {
                stamps.set(stamps.get().wrapping_mul(31).wrapping_add(stamp));
                word
            }),
        )
    }
}

//! Guide a native raster drawing through a held exposure. Only the
//! generated pixels enter the document. The guides stay in the review.
mod guides;
mod motion;
mod render;
mod sources;
#[cfg(test)]
mod tests;

use super::{Bitmap, Generated, MAX_FRAMES, Span, Timing, anim, doc, picture, proof, span};
use sources::Keys;
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D};

/// Independent parts, from the back to the front.
pub const MAX_REGIONS: usize = 8;
/// Corresponding points per part, including both ends of a line.
pub const MAX_GUIDES: usize = 16;
/// Vertices on either key of a region. The closing edge is automatic.
pub const MAX_VERTICES: usize = 128;

type Point = [f32; 2];

/// A pair of corresponding features in picture pixels. Pixel centers
/// have half-integer coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Guide {
    /// Point on the first key.
    pub from: Point,
    /// Point on the last key.
    pub to: Point,
    /// Added displacement halfway through the motion.
    pub offset: Point,
}

impl Guide {
    /// Guide position at an already eased fraction of the motion.
    #[must_use]
    pub fn point(&self, t: f32) -> Point {
        if t == 1. {
            return self.to;
        }
        std::array::from_fn(|i| {
            self.from[i] + t * (self.to[i] - self.from[i]) + 4. * t * (1. - t) * self.offset[i]
        })
    }
}

/// Independent motion and contour ownership. Empty masks on the first
/// region include every pixel outside the other masks. Without that
/// region the unselected background holds its first drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// No guides on this part means a stationary reveal or occluder.
    pub guides: Vec<Guide>,
    /// Simple polygon isolating the first source.
    pub first_mask: Vec<Point>,
    /// Its counterpart on the last source.
    pub last_mask: Vec<Point>,
    /// Switch to the last silhouette at this fraction of the motion.
    pub switch_at: f32,
}

impl Default for Region {
    fn default() -> Self {
        Self {
            guides: Vec::new(),
            first_mask: Vec::new(),
            last_mask: Vec::new(),
            switch_at: 0.5,
        }
    }
}

impl Region {
    /// Replace the bends around one moving pivot. Use one signed turn for
    /// the whole part, so two points either side of a half-turn cannot
    /// choose opposite directions and cross. Preserve the pivot's path.
    /// At mid-motion a rigid rotation keeps its radius, while the straight
    /// average of the same two points would fall inside the circle.
    #[must_use]
    pub fn turn_about(&self, pivot: usize) -> Option<Vec<Guide>> {
        let anchor = self.guides.get(pivot)?;
        if !(2..=MAX_GUIDES).contains(&self.guides.len()) {
            return None;
        }
        let relative = |g: &Guide| {
            let subtract = |p: Point, q: Point| {
                [
                    f64::from(p[0]) - f64::from(q[0]),
                    f64::from(p[1]) - f64::from(q[1]),
                ]
            };
            (subtract(g.from, anchor.from), subtract(g.to, anchor.to))
        };
        let (mut dot, mut cross, mut weight) = (0., 0., 0.);
        for g in &self.guides {
            let ([a, b], [c, d]) = relative(g);
            dot += a * c + b * d;
            cross += a * d - b * c;
            weight += a.hypot(b) * c.hypot(d);
        }
        if !weight.is_finite() || dot.hypot(cross) <= weight * 1e-8 {
            return None;
        }
        let (s, c) = (0.5 * cross.atan2(dot)).sin_cos();
        // Turn each relative vector halfway toward the other, then
        // average. This also allows the size to change between keys.
        self.guides
            .iter()
            .map(|g| {
                let ([x, y], [u, v]) = relative(g);
                let offset = [
                    anchor.offset[0] + (0.5 * ((c - 1.) * (x + u) - s * (y - v))) as f32,
                    anchor.offset[1] + (0.5 * ((c - 1.) * (y + v) + s * (x - u))) as f32,
                ];
                offset
                    .iter()
                    .all(|v| v.abs() <= super::MAX_OFFSET)
                    .then_some(Guide { offset, ..*g })
            })
            .collect()
    }
}

/// Corresponding pictures and a freely editable set of corrections.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// First exposure start, zero-based.
    pub start: u32,
    /// Next exposure start, excluded from generation.
    pub end: u32,
    /// First cel, possibly a folder.
    pub first: EntityId,
    /// Last cel, possibly a folder.
    pub last: EntityId,
    /// Full canvas width and height in pixels.
    pub size: [u32; 2],
    /// The frontmost region owns overlapping source pixels.
    pub regions: Vec<Region>,
    picture: EntityId,
    folder: EntityId,
    revision: u64,
    keys: Keys,
}

/// Choose the review appropriate to the held drawing. Validation,
/// including the second drawing and locks, remains in [`plan`].
#[must_use]
pub fn applicable(arena: &Arena, picture: EntityId, folder: EntityId, frame: u32) -> bool {
    let Some(sequence) = anim::timeline(arena, picture) else {
        return false;
    };
    let Some(track) = anim::track_of(sequence, folder) else {
        return false;
    };
    let Some(cel) = anim::cel_at(&sequence.tracks[track], sequence.rate, frame) else {
        return false;
    };
    let raster = |id| {
        arena.get_by_id(id).is_ok_and(|entity| {
            matches!(
                entity.class(),
                sue_model::class::LAYER | sue_model::class::IMAGE
            )
        })
    };
    if !doc::is_folder(arena, cel) {
        return raster(cel);
    }
    let children = arena.relations().targets(cel, doc::MEMBER);
    // A vector with its Auto Paint Frames flats has its own review.
    !children
        .iter()
        .any(|&id| crate::vector::is_vector(arena, id))
        && children.into_iter().any(raster)
}

fn budget() -> String {
    tr!("between-raster-budget")
}

fn unsupported() -> String {
    tr!("between-raster-unsupported")
}

fn canvas(arena: &Arena, picture: EntityId) -> Option<[u32; 2]> {
    picture::size(arena.get_by_id(picture).ok()?)
        .filter(|size| size.iter().all(|&side| (1..=doc::MAX_SIDE).contains(&side)))
}

// In addition to every native result allow two ownership maps, one
// isolated source, two projections, and a composited proof. Keep room
// for mesh binding, order and revision data, and a 2048 square proof.
fn capacity([width, height]: [u32; 2]) -> usize {
    let total = if cfg!(target_pointer_width = "32") {
        128_u64
    } else {
        320
    };
    let pixels = u64::from(width) * u64::from(height);
    let available = ((total - 48) << 20).saturating_sub(pixels * 18);
    MAX_FRAMES.min((available / (pixels * 4).max(1)) as usize)
}

/// Open the held raster cel and its next drawing. One suggested pair
/// connects the centers of the two visible ink bounds.
///
/// # Errors
/// Requires editable native raster keys on a single held exposure. A
/// blank, planned key or incompatible mask or layer interrupts it.
pub fn plan(
    arena: &Arena,
    picture: EntityId,
    folder: EntityId,
    frame: u32,
) -> Result<Plan, String> {
    let held = span(arena, picture, folder, frame, || tr!("between-raster-gap"))?;
    let size = canvas(arena, picture).ok_or_else(unsupported)?;
    if capacity(size) == 0 {
        return Err(budget());
    }
    let keys = Keys::open(arena, &held, size)?;
    let [start, end] = held.frames;
    let [first, last] = held.ids;
    let [from, to] = keys
        .bounds
        .map(|[x, y, r, b]| [(x + r) as f32 * 0.5, (y + b) as f32 * 0.5]);
    let guide = Guide {
        from,
        to,
        ..Guide::default()
    };
    Ok(Plan {
        start,
        end,
        first,
        last,
        size,
        picture,
        folder,
        keys,
        revision: arena.revision(),
        regions: vec![Region {
            guides: vec![guide],
            ..Region::default()
        }],
    })
}

/// Reuse a single prepared pair while scrubbing. No source or generated
/// image is kept here. Cloning the dialog shares the immutable binding.
#[derive(Clone, Default)]
pub struct Preview {
    binding: Option<std::sync::Arc<render::Review>>,
}

impl Preview {
    fn for_plan(&self, plan: &Plan) -> Option<&render::Review> {
        self.binding.as_deref().filter(|bound| bound.plan == *plan)
    }
}

impl Plan {
    /// Actual moving layers, distinct from the roots of folder cels.
    #[must_use]
    pub fn layers(&self) -> [EntityId; 2] {
        self.keys.layers
    }

    /// Visible moving ink as half-open [left, top, right, bottom] boxes.
    #[must_use]
    pub fn key_bounds(&self) -> [[u32; 4]; 2] {
        self.keys.bounds
    }

    fn checked<'a>(&self, arena: &'a Arena) -> Result<Span<'a>, String> {
        let stale = || tr!("between-vector-stale");
        if self.revision != arena.revision() || canvas(arena, self.picture) != Some(self.size) {
            return Err(stale());
        }
        let held = span(arena, self.picture, self.folder, self.start, stale)?;
        if held.frames != [self.start, self.end]
            || held.ids != [self.first, self.last]
            || self.keys.cels != held.ids
        {
            return Err(stale());
        }
        Ok(held)
    }

    /// Check a review before requesting a preview or scheduling a run.
    /// Every generated frame also checks its projected triangles.
    ///
    /// # Errors
    /// Stale sources, invalid points or masks, or conflicting guides.
    pub fn validate(&self, arena: &Arena) -> Result<(), String> {
        self.checked(arena)?;
        guides::check(self)
    }

    /// Maximum drawings allowed in this gap by the native memory budget.
    #[must_use]
    pub fn frame_limit(&self, arena: &Arena) -> usize {
        if self.revision != arena.revision() || canvas(arena, self.picture) != Some(self.size) {
            return 0;
        }
        capacity(self.size).min(self.end.saturating_sub(self.start).saturating_sub(1) as usize)
    }

    /// Fit the isolated cel into a transparent proof. At the endpoints
    /// the original keys remain available while editing incomplete masks.
    ///
    /// # Errors
    /// Invalid fraction, size, source, correction or projected frame.
    pub fn bitmap(&self, arena: &Arena, t: f32, size: [u32; 2]) -> Result<Bitmap, String> {
        self.preview(arena, t, size, &mut Preview::default())
    }

    /// The same proof as [Self::bitmap], reusing masks and mesh weights
    /// until the plan, its source revision or the chosen guides change.
    ///
    /// # Errors
    /// As [Self::bitmap]. Stale artwork never uses a cached binding.
    pub fn preview(
        &self,
        arena: &Arena,
        t: f32,
        size: [u32; 2],
        cache: &mut Preview,
    ) -> Result<Bitmap, String> {
        self.checked(arena)?;
        if size.iter().any(|&side| !(1..=2048).contains(&side)) {
            return Err(tr!("between-vector-preview-size"));
        }
        if !(0.0..=1.0).contains(&t) {
            return Err(tr!("between-vector-spacing"));
        }
        let native = if t == 0. || t == 1. {
            self.keys.pixels(arena, usize::from(t == 1.))?.to_vec()
        } else {
            if cache.for_plan(self).is_none() {
                // Drop the old maps before allocating for a new region.
                cache.binding = None;
                guides::check(self)?;
                cache.binding = Some(render::Review::new(self, arena)?.into());
            }
            cache
                .binding
                .as_deref()
                .ok_or_else(budget)?
                .frame(arena, t)?
        };
        let bytes = self.keys.proof(arena, native)?;
        if size == self.size {
            let [w, h] = size;
            Ok(Bitmap {
                size,
                rgba: bytes,
                bounds: [0., 0., w as f32, h as f32],
            })
        } else {
            Ok(proof::raster(&bytes, self.size, size))
        }
    }

    /// Prepare one guarded edit for the requested zero-based frame
    /// starts. Neither the timeline nor the original pixels change here.
    ///
    /// # Errors
    /// As [`Self::validate`], or an invalid schedule, excessive work or
    /// folded projection. The entire batch must succeed.
    pub fn generate(
        &self,
        arena: &Arena,
        frames: &[u32],
        timing: Timing,
    ) -> Result<Generated, String> {
        self.generate_reviewed(arena, frames, timing, &Preview::default())
    }

    /// Generate from a scrubbed preview, reusing its preparation if the
    /// guides still match. Recheck the timeline and frame limits on apply.
    ///
    /// # Errors
    /// As [Self::generate]. An absent or outdated binding is rebuilt.
    pub fn generate_reviewed(
        &self,
        arena: &Arena,
        frames: &[u32],
        timing: Timing,
        cache: &Preview,
    ) -> Result<Generated, String> {
        let held = self.checked(arena)?;
        held.check_frames(frames)?;
        if frames.len() > self.frame_limit(arena) {
            return Err(budget());
        }
        let prepared;
        let review = if let Some(found) = cache.for_plan(self) {
            found
        } else {
            guides::check(self)?;
            prepared = render::Review::new(self, arena)?;
            &prepared
        };
        held.insert(
            arena,
            frames,
            self.keys.block.len(),
            tr!("between-raster-create"),
            |frame, name, order| {
                let t = timing.frame_weight(frame - self.start, self.end - self.start);
                let pixels = review.frame(arena, t)?;
                let [w, h] = self.size;
                let tile = RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels)
                    .map_err(|_| budget())?;
                self.keys.copy(arena, &held, name, order, &tile)
            },
        )
    }
}

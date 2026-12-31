//! Settled CPU screens for animation playback. A frame holds no layers,
//! source rasters, compositor or arena. Playback checks the same dependencies
//! as ordinary compositing before letting any of its pixels onto the screen.

use super::{Compositor, FrameView, Looks, next_version};
use std::mem::{size_of, size_of_val};
use std::sync::Arc;
use sue_core::{Arena, EntityId};

mod packing;
#[cfg(test)]
mod packing_tests;
mod proxy;
#[cfg(test)]
mod proxy_tests;
mod rgb;

/// An immutable screen captured by [`Compositor::prepare_frame`] or
/// [`Compositor::prepare_preview`].
/// It can be used by another compositor of the same picture and view.
pub struct PreparedFrame {
    picture: EntityId,
    size: [u32; 2],
    source_version: u64,
    state: Arc<State>,
    strips: Arc<Vec<Strip>>,
}

impl std::fmt::Debug for PreparedFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedFrame")
            .field("picture", &self.picture)
            .field("size", &self.size)
            .field("scale", &self.state.scale())
            .field("strips", &self.strips.len())
            .finish_non_exhaustive()
    }
}

struct State {
    view: Option<FrameView>,
    seen: Vec<(EntityId, u64)>,
    linked: Vec<(EntityId, u64)>,
    detail: Detail,
}

// Only a full-resolution frame can vouch for individual tiles on screen.
enum Detail {
    Exact(Vec<u64>),
    Proxy(u32),
}

impl State {
    fn scale(&self) -> u32 {
        match self.detail {
            Detail::Exact(_) => 1,
            Detail::Proxy(scale) => scale,
        }
    }

    fn hashes(&self) -> &[u64] {
        match &self.detail {
            Detail::Exact(hashes) => hashes,
            Detail::Proxy(_) => &[],
        }
    }
}

// A hold can skip the expansion if no other pixels have reached this
// display since the same offscreen version at the same resolution.
#[derive(Debug)]
pub(super) struct Proxy {
    source: u64,
    display: u64,
    scale: u32,
    original: Option<Original>,
}

// Move the last exact screen's existing metadata here for the duration of
// playback. No pixels, prepared frames or camera projections stay alive.
#[derive(Debug)]
struct Original {
    looks: Looks,
    linked: Vec<(EntityId, u64)>,
}

impl Proxy {
    pub(super) fn restores(
        &self,
        screen: &Compositor,
        seen: &[(EntityId, u64)],
        hashes: &[u64],
    ) -> bool {
        self.display == screen.version
            && screen.live.is_none()
            && self.original.as_ref().is_some_and(|original| {
                original.looks.signature == seen
                    && original.linked == screen.linked_sources
                    && original.looks.hashes == hashes
            })
    }
}

// Count the allocation and reference counts as well as the bytes retained.
// The hash table has space for empty buckets and their control bytes.
const OVERHEAD: usize = 4 * size_of::<usize>();

fn view_bytes(view: &FrameView) -> usize {
    // PinWarp shares a lazy inverse grid of at most 193 by 193 float pairs
    // (see bend), its plan and up to anim::motion::pins::LIMIT controls.
    const PLAN: usize = 193 * 193 * 8 + 1024;
    let mut bytes = view
        .hidden
        .capacity()
        .saturating_mul(2 * (size_of::<EntityId>() + 1));
    for extra in [
        size_of_val(view.onion.as_slice()),
        size_of_val(view.fx.as_slice()).saturating_add(OVERHEAD),
        size_of_val(view.cameras.as_slice()),
        size_of_val(view.views_3d.as_slice()),
        size_of_val(view.world_lights.as_slice()),
        size_of_val(view.figures.as_slice()),
        size_of_val(view.world_placements.as_slice()),
        size_of_val(view.moves.as_slice()),
        size_of_val(view.pins.as_slice()),
        size_of_val(view.opacities.as_slice()),
        size_of_val(view.fill_colors.as_slice()),
        view.pins.len().saturating_mul(PLAN),
        10 * OVERHEAD,
    ] {
        bytes = bytes.saturating_add(extra);
    }
    for (_, figure) in &view.figures {
        bytes = bytes
            .saturating_add(size_of_val(figure.pose.0.as_slice()))
            .saturating_add(OVERHEAD);
    }
    bytes
}

// A copy to the screen is a sequence of small contiguous blits. Keep
// horizontal alignment so that checkerboard, paper and held cels share
// storage even on a canvas whose rows end part way through a strip.
/// Every strip can be reconstructed with its own bytes and at most one
/// immutable anchor. Anchors never contain another reference. This bounds
/// the work for a jump, a reverse pass or the first frame of the loop.
#[derive(Clone)]
struct Strip {
    bytes: Arc<[u8]>,
    anchor: Option<Arc<[u8]>>,
}
const STRIP: usize = 4096;

impl Strip {
    fn direct(bytes: Arc<[u8]>) -> Self {
        Self {
            bytes,
            anchor: None,
        }
    }
    fn full(&self) -> &Arc<[u8]> {
        self.anchor.as_ref().unwrap_or(&self.bytes)
    }

    fn unpack<'a>(
        &'a self,
        len: usize,
        out: &'a mut [u8; STRIP],
        base: &mut [u8; STRIP],
    ) -> &'a [u8] {
        let Some(anchor) = &self.anchor else {
            return packing::unpack(&self.bytes, len, out);
        };
        let reference = packing::unpack(anchor, len, base);
        rgb::decode(&self.bytes, &mut out[..len]);
        // Alpha stays opaque. Adjust only the three color channels.
        for (dst, b) in out[..len]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(reference.as_chunks::<4>().0)
        {
            for i in 0..3 {
                dst[i] = dst[i].wrapping_add(b[i]).wrapping_sub(128);
            }
        }
        &out[..len]
    }
}

/// Store signed channel differences around 128 so small changes on both
/// sides of zero stay contiguous. Never use this on a nonopaque surface.
fn difference<'a>(raw: &[u8], reference: &[u8], dst: &'a mut [u8; STRIP]) -> Option<&'a [u8]> {
    let mut diff = [0; STRIP];
    for ((out, &a), &b) in diff.iter_mut().zip(raw).zip(reference) {
        *out = a.wrapping_sub(b).wrapping_add(128);
    }
    for rgba in diff[..raw.len()].as_chunks_mut::<4>().0 {
        rgba[3] = 255;
    }
    let n = rgb::encode(&diff[..raw.len()], dst)?;
    Some(&dst[..n])
}

fn strips(
    display: &[u8],
    row: usize,
    scale: usize,
    previous: Option<&Arc<Vec<Strip>>>,
    left: &mut usize,
) -> Option<Arc<Vec<Strip>>> {
    let across = row.div_ceil(STRIP * scale);
    let count = across.checked_mul((display.len() / row).div_ceil(scale))?;
    let pieces = display
        .chunks(row.saturating_mul(scale))
        .flat_map(|lines| (0..row).step_by(STRIP * scale).map(move |x| (lines, x)));
    let mut out = Vec::<Strip>::new();
    let mut reduced = [0; STRIP];
    let mut scratch = [0; STRIP];
    let mut base = [0; STRIP];
    let mut temp = [0; STRIP];
    for (index, (lines, x)) in pieces.enumerate() {
        let raw = match scale {
            2 => proxy::reduce::<2>(lines, row, x, &mut reduced),
            4 => proxy::reduce::<4>(lines, row, x, &mut reduced),
            _ => &lines[x..(x + STRIP).min(row)],
        };
        let held = previous.and_then(|prior| prior.get(index));
        let mut bytes = if held.is_some_and(|old| old.anchor.is_none() && old.bytes.as_ref() == raw)
        {
            raw
        } else {
            packing::pack(raw, &mut scratch)
        };
        let mut anchor = None;
        if let Some(prior) = held
            && bytes.len() > raw.len() / 6
            && prior.full().as_ref() != bytes
            && rgb::opaque(raw)
        {
            let source = packing::unpack(prior.full(), raw.len(), &mut base);
            if rgb::opaque(source)
                && let Some(delta) = difference(raw, source, &mut temp)
                && delta.len() * 3 < bytes.len() * 2
            {
                bytes = delta;
                anchor = Some(prior.full());
            }
        }
        if let Some(shared) = held
            .filter(|old| old.anchor.is_some() == anchor.is_some() && old.bytes.as_ref() == bytes)
        {
            if !out.is_empty() {
                out.push(shared.clone());
            }
            continue;
        }
        if out.is_empty() {
            *left = left
                .checked_sub(size_of::<Vec<Strip>>() + 2 * OVERHEAD)?
                .checked_sub(count.checked_mul(size_of::<Strip>())?)?;
            out.try_reserve_exact(count).ok()?;
            if let Some(prior) = previous {
                out.extend_from_slice(&prior[..index]);
            }
        }
        // Reuse a returning anchor, a flat run, the previous row or checker repeat.
        let same = if anchor.is_none() {
            held.map(Strip::full)
                .into_iter()
                .chain(
                    [1, across, 16 * across]
                        .into_iter()
                        .filter_map(|back| index.checked_sub(back).map(|at| out[at].full())),
                )
                .find(|&other| other.as_ref() == bytes)
        } else {
            None
        };
        let strip = if let Some(shared) = same {
            Strip::direct(Arc::clone(shared))
        } else {
            *left = left.checked_sub(bytes.len() + OVERHEAD)?;
            Strip {
                bytes: Arc::from(bytes),
                anchor: anchor.cloned(),
            }
        };
        out.push(strip);
    }
    if out.is_empty() {
        return previous.cloned();
    }
    Some(Arc::new(out))
}

impl Compositor {
    fn settled_screen(&self) -> Option<&Looks> {
        if self.view_changed {
            return None;
        }
        self.displayed_looks()
    }

    // A pending view can differ from the last complete drawing. Its
    // signatures still describe that drawing until the first proxy blit.
    fn displayed_looks(&self) -> Option<&Looks> {
        if self.parked
            || self.live.is_some()
            || self.seen.is_empty()
            || !self.waiting.is_empty()
            || !self.pending.is_empty()
            || !self.rough.is_empty()
        {
            return None;
        }
        self.looks
            .as_ref()
            .filter(|looks| looks.signature == self.seen)
    }

    /// Keeps an exact CPU display after [`Self::sync`] has settled. Returns
    /// the frame and its incremental retained bytes, or `None` on incomplete
    /// work or insufficient `budget`. Pass the last retained frame to share
    /// identical pixels. Sum the charges for the sequence and release them
    /// together, since later frames may still own strips from earlier ones.
    #[must_use]
    pub fn prepare_frame(
        &self,
        previous: Option<&PreparedFrame>,
        budget: usize,
    ) -> Option<(PreparedFrame, usize)> {
        self.prepare_preview(previous, budget, 1)
    }

    /// Capture a settled screen at full, half or quarter width and height.
    /// A divisor of 1 is [`Self::prepare_frame`]. Divisors 2 and 4 keep
    /// only box averages for playback, including the partial edge blocks.
    /// Other divisors are rejected. The same incremental budget applies.
    #[must_use]
    pub fn prepare_preview(
        &self,
        previous: Option<&PreparedFrame>,
        budget: usize,
        scale: u32,
    ) -> Option<(PreparedFrame, usize)> {
        self.prepare(None, previous, budget, scale)
    }

    /// Keeps `pixels` for this view instead of its own: what the node
    /// compositor makes of it, already at half (a `scale` of 2) or quarter
    /// size (4), opaque.
    #[must_use]
    pub fn prepare_output(
        &self,
        pixels: &[u8],
        previous: Option<&PreparedFrame>,
        budget: usize,
        scale: u32,
    ) -> Option<(PreparedFrame, usize)> {
        let [width, height] = self.size.map(|side| side.div_ceil(scale.max(1)) as usize);
        let whole = scale > 1 && pixels.len() == width * height * 4;
        whole.then(|| self.prepare(Some(pixels), previous, budget, scale))?
    }

    fn prepare(
        &self,
        output: Option<&[u8]>,
        previous: Option<&PreparedFrame>,
        budget: usize,
        scale: u32,
    ) -> Option<(PreparedFrame, usize)> {
        if !matches!(scale, 1 | 2 | 4) {
            return None;
        }
        let looks = self.settled_screen()?;
        let [width, height] = self.size.map(|n| n as usize);
        let row = width.checked_mul(4)?;
        if row == 0 || height == 0 || row.checked_mul(height)? != self.display.len() {
            return None;
        }
        let mut left = budget.checked_sub(size_of::<PreparedFrame>())?;
        let previous = previous.filter(|p| {
            p.picture == self.picture && p.size == self.size && p.state.scale() == scale
        });
        let hashes = if scale == 1 {
            looks.hashes.as_slice()
        } else {
            &[]
        };
        let same_state = previous.filter(|p| {
            p.state.view == self.view
                && p.state.seen == self.seen
                && p.state.linked == self.linked_sources
                && p.state.hashes() == hashes
        });
        if same_state.is_none() {
            left = left
                .checked_sub(size_of::<State>() + 4 * OVERHEAD)?
                .checked_sub(size_of_val(self.seen.as_slice()))?
                .checked_sub(size_of_val(self.linked_sources.as_slice()))?
                .checked_sub(size_of_val(hashes))?
                .checked_sub(self.view.as_ref().map_or(0, view_bytes))?;
        }
        // Versions are unique across compositors. A hold on the offscreen
        // compositor therefore needs no pixel reads at all.
        let prior = previous.map(|p| &p.strips);
        let strips = match (output, previous) {
            (Some(pixels), _) => {
                let row = width.div_ceil(scale as usize) * 4;
                strips(pixels, row, 1, prior, &mut left)?
            }
            (None, Some(prior)) if prior.source_version == self.version => {
                Arc::clone(&prior.strips)
            }
            _ => strips(&self.display, row, scale as usize, prior, &mut left)?,
        };
        let state = match same_state {
            Some(prior) => Arc::clone(&prior.state),
            None => Arc::new(State {
                view: self.view.clone(),
                seen: self.seen.clone(),
                linked: self.linked_sources.clone(),
                detail: if scale == 1 {
                    Detail::Exact(looks.hashes.clone())
                } else {
                    Detail::Proxy(scale)
                },
            }),
        };
        Some((
            PreparedFrame {
                picture: self.picture,
                size: self.size,
                // The graph can change where no layer does.
                source_version: output.map_or(self.version, |_| next_version()),
                state,
                strips,
            },
            budget - left,
        ))
    }

    /// Whether the CPU display still contains reduced playback pixels.
    /// A CPU sync restores the full picture, even for an unchanged view.
    #[must_use]
    pub fn showing_preview(&self) -> bool {
        self.proxy.is_some()
    }

    /// Shows a prepared frame if it still describes this picture and view,
    /// taking display back from the GPU if necessary. Returns `true` also for
    /// an exact repeat. On `false`, the caller should use its usual sync path.
    #[must_use]
    pub fn show_prepared(&mut self, arena: &Arena, frame: &PreparedFrame) -> bool {
        if self.live.is_some()
            || self.window.is_some()
            || self.picture != frame.picture
            || self.view != frame.state.view
            || arena
                .get_by_id(self.picture)
                .ok()
                .and_then(sue_model::picture::size)
                != Some(frame.size)
        {
            return false;
        }
        // signature also updates the artwork watch list. A miss must leave
        // the caller watching the sources of the picture it still shows.
        let prior = std::mem::take(&mut self.linked_sources);
        let seen = self.signature(arena);
        if seen != frame.state.seen || self.linked_sources != frame.state.linked {
            self.linked_sources = prior;
            return false;
        }
        let resized = self.size != frame.size;
        let scale = frame.state.scale();
        if !resized
            && !self.parked
            && self.seen == seen
            && prior == self.linked_sources
            && if scale == 1 {
                self.settled_screen().is_some()
            } else {
                self.proxy.as_ref().is_some_and(|p| {
                    p.source == frame.source_version
                        && p.display == self.version
                        && p.scale == scale
                })
            }
        {
            return true;
        }
        // The constructor already checked this product.
        let [width, height] = frame.size.map(|n| n as usize);
        let row = width * 4;
        let len = row * height;
        if len > self.display.len()
            && self
                .display
                .try_reserve_exact(len - self.display.len())
                .is_err()
        {
            self.linked_sources = prior;
            self.starved = true;
            return false;
        }
        self.display.resize(len, 0);
        let proxy = self.proxy.take();
        let mut changed = resized || self.parked || proxy.is_some();
        let restored = scale == 1
            && !resized
            && proxy
                .as_ref()
                .is_some_and(|p| p.restores(self, &seen, frame.state.hashes()));
        let original = if scale == 1 || resized {
            None
        } else if let Some(previous) = proxy {
            previous
                .original
                .filter(|_| previous.display == self.version)
        } else if self.displayed_looks().is_some() {
            self.looks.take().map(|looks| Original {
                looks,
                linked: prior,
            })
        } else {
            None
        };
        if scale == 1 {
            let mut scratch = [0; STRIP];
            let mut base = [0; STRIP];
            for (dst, src) in self
                .display
                .chunks_exact_mut(row)
                .flat_map(|line| line.chunks_mut(STRIP))
                .zip(frame.strips.iter())
            {
                let src = src.unpack(dst.len(), &mut scratch, &mut base);
                if dst != src {
                    dst.copy_from_slice(src);
                    changed = true;
                }
            }
        } else {
            if scale == 2 {
                proxy::expand::<2>(&mut self.display, row, &frame.strips);
            } else {
                proxy::expand::<4>(&mut self.display, row, &frame.strips);
            }
            changed = true;
        }
        self.unpark();
        if resized {
            self.tiles.clear();
        }
        self.size = frame.size;
        self.seen = seen;
        self.looks = match &frame.state.detail {
            Detail::Exact(hashes) => Some(Looks {
                signature: self.seen.clone(),
                hashes: hashes.clone(),
            }),
            Detail::Proxy(_) => None,
        };
        self.view_changed = false;
        self.focus = None;
        self.camera_rasters = Default::default();
        self.occupancy.clear();
        self.pending.clear();
        self.pending_layer = None;
        self.rough.clear();
        self.waiting.clear();
        self.calm = 0;
        if changed {
            self.version = next_version();
            if scale == 1 && !restored {
                self.content = self.version;
            }
            self.changes.clear();
            self.forgotten = self.version;
        }
        self.proxy = (scale != 1).then_some(Proxy {
            source: frame.source_version,
            display: self.version,
            scale,
            original,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::composite::LiveStroke;
    use crate::doc::{self, NewPicture};
    use std::time::Duration;
    use sue_core::ReversibleTransaction;
    use sue_core::txn::SetProperty;

    pub(super) fn picture(arena: &mut Arena, width: u32, height: u32) -> (EntityId, EntityId) {
        let (mut edit, id) = doc::create(&NewPicture {
            name: "Frame".into(),
            width,
            height,
            dpi: 72.,
            paper: None,
            timelapse: false,
            deep: false,
        })
        .unwrap();
        edit.apply(arena).unwrap();
        (id, doc::layers(arena, id)[0].id)
    }

    pub(super) fn dot(arena: &mut Arena, layer: EntityId, x: u32, y: u32) {
        let pixels = doc::raster_mut(arena, layer).unwrap();
        let offset = ((y * pixels.width() + x) * 4) as usize;
        pixels.bytes_mut().unwrap()[offset..offset + 4].copy_from_slice(&[48, 96, 128, 255]);
    }

    #[test]
    fn cold_screen_repeats_then_changes_view_and_follows_the_next_edit() {
        let mut arena = Arena::new();
        let (id, layer) = picture(&mut arena, 130, 71);
        dot(&mut arena, layer, 90, 70);
        let mut source = Compositor::new(id);
        assert!(source.prepare_frame(None, usize::MAX).is_none());
        source.sync(&arena);
        let (shown, _) = source.prepare_frame(None, usize::MAX).unwrap();
        let mut screen = Compositor::new(id);
        let cold = screen.display().2;
        assert!(screen.show_prepared(&arena, &shown));
        assert_eq!(screen.display().0, source.display().0);
        assert_eq!(screen.changed_since(cold), None);
        let version = screen.display().2;
        assert_ne!(version, source.display().2);
        assert!(screen.show_prepared(&arena, &shown));
        assert!(!screen.sync(&arena));
        assert_eq!(screen.display().2, version);
        assert_eq!(screen.content_version(), version);

        let mut hidden = FrameView::default().hiding([layer]);
        source.set_view(Some(hidden.clone()));
        assert!(source.prepare_frame(None, usize::MAX).is_none());
        source.sync(&arena);
        let (blank, _) = source.prepare_frame(Some(&shown), usize::MAX).unwrap();
        assert!(!screen.show_prepared(&arena, &blank));
        assert_eq!(screen.display().2, version);
        screen.set_view(Some(hidden.clone()));
        assert!(screen.show_prepared(&arena, &blank));
        assert_eq!(screen.display().0, source.display().0);
        assert_ne!(screen.display().2, version);
        assert_eq!(screen.changed_since(version), None);
        // Move a hidden cel. The view changes but the pixels do not.
        let unchanged = screen.display().2;
        hidden.moves.push((layer, [1., 0., 0., 1., -11., 2.]));
        source.set_view(Some(hidden.clone()));
        source.sync(&arena);
        let (moved, _) = source.prepare_frame(Some(&blank), usize::MAX).unwrap();
        assert!(Arc::ptr_eq(&moved.strips, &blank.strips));
        assert!(!screen.show_prepared(&arena, &moved));
        screen.set_view(Some(hidden));
        assert!(screen.show_prepared(&arena, &moved));
        assert_eq!(screen.display().2, unchanged);
        screen.set_view(None);
        assert!(screen.show_prepared(&arena, &shown));
        dot(&mut arena, layer, 1, 3);
        assert!(!screen.show_prepared(&arena, &shown));
        assert!(screen.sync(&arena));
        let mut fresh = Compositor::new(id);
        fresh.sync(&arena);
        assert_eq!(screen.display().0, fresh.display().0);
        assert_eq!(screen.pixel(1, 3), Some([48, 96, 128, 255]));
    }

    #[test]
    fn holds_share_the_table_and_a_small_edit_only_pays_for_new_strips() {
        let mut arena = Arena::new();
        let (id, layer) = picture(&mut arena, 1029, 33);
        let mut source = Compositor::new(id);
        source.sync(&arena);
        let (first, cost) = source.prepare_frame(None, usize::MAX).unwrap();
        assert!(cost < source.display().0.len() / 4, "checkerboard repeats");
        assert!(source.prepare_frame(None, cost - 1).is_none());
        assert_eq!(source.prepare_frame(None, cost).unwrap().1, cost);
        let (held, charge) = source
            .prepare_frame(Some(&first), size_of::<PreparedFrame>())
            .unwrap();
        assert!(Arc::ptr_eq(&first.strips, &held.strips));
        assert!(Arc::ptr_eq(&first.state, &held.state));
        assert!(source.prepare_frame(Some(&first), charge - 1).is_none());

        dot(&mut arena, layer, 1028, 32);
        source.sync(&arena);
        let (next, charge) = source.prepare_frame(Some(&held), cost).unwrap();
        assert!(charge < cost);
        assert!(source.prepare_frame(Some(&held), charge - 1).is_none());
        let last = next.strips.len() - 1;
        assert!(Arc::ptr_eq(&first.strips[0].bytes, &next.strips[0].bytes));
        assert!(!Arc::ptr_eq(
            &first.strips[last].bytes,
            &next.strips[last].bytes
        ));
        let mut screen = Compositor::new(id);
        assert!(screen.show_prepared(&arena, &next));
        assert_eq!(screen.display().0, source.display().0);
        assert_eq!(screen.pixel(1028, 32), Some([48, 96, 128, 255]));
    }

    #[test]
    fn linked_edit_rejects_the_hit_without_losing_the_old_watch_list() {
        let mut arena = Arena::new();
        let (other, artwork) = picture(&mut arena, 40, 20);
        let (id, layer) = picture(&mut arena, 40, 20);
        let (mut paste, _) = doc::linked::paste(&arena, id, Some(layer), artwork).unwrap();
        paste.apply(&mut arena).unwrap();
        let mut source = Compositor::new(id);
        source.sync(&arena);
        let (frame, _) = source.prepare_frame(None, usize::MAX).unwrap();
        assert!(!Compositor::new(other).show_prepared(&arena, &frame));
        let mut screen = Compositor::new(id);
        assert!(screen.show_prepared(&arena, &frame));
        dot(&mut arena, artwork, 12, 10);
        assert!(screen.artwork_changed(&arena));
        let version = screen.display().2;
        assert!(!screen.show_prepared(&arena, &frame));
        assert_eq!(version, screen.display().2);
        assert!(screen.artwork_changed(&arena));
        assert!(screen.sync(&arena));
        assert_eq!(screen.pixel(12, 10), Some([48, 96, 128, 255]));
        assert!(!screen.artwork_changed(&arena));

        let (resized, _) = screen.prepare_frame(None, usize::MAX).unwrap();
        SetProperty::new(id, sue_model::picture::WIDTH, 41_i64)
            .apply(&mut arena)
            .unwrap();
        assert!(!screen.show_prepared(&arena, &resized));
    }

    #[derive(Debug)]
    struct Stroke(EntityId);

    impl LiveStroke for Stroke {
        fn layer(&self) -> EntityId {
            self.0
        }

        fn bounds(&self) -> Option<[i64; 4]> {
            None
        }

        fn over(&self, _: i64, _: i64, under: [f32; 4]) -> [f32; 4] {
            under
        }
    }

    #[test]
    fn incomplete_and_live_screens_cannot_supply_frames_or_overwrite_a_stroke() {
        let mut arena = Arena::new();
        let (id, layer) = picture(&mut arena, 128, 64);
        dot(&mut arena, layer, 3, 3);
        let rect = [0, 0, 128, 64];
        let mut screen = Compositor::new(id);
        screen.small_change = 0;
        screen.sync_within(&arena, rect, 4, Duration::ZERO);
        assert!(screen.settling());
        assert!(screen.prepare_frame(None, usize::MAX).is_none());
        screen.sync(&arena);
        let (frame, _) = screen.prepare_frame(None, usize::MAX).unwrap();
        screen.set_live(&arena, Some(Arc::new(Stroke(layer))));
        assert!(screen.prepare_frame(None, usize::MAX).is_none());
        assert!(!screen.show_prepared(&arena, &frame));
        assert!(screen.live().is_some());
        screen.set_live(&arena, None);
        screen.refresh_view(&arena, &[rect], Some(layer), rect, 4);
        assert!(screen.refining());
        assert!(screen.prepare_frame(None, usize::MAX).is_none());
        assert!(screen.show_prepared(&arena, &frame));
        assert!(!screen.refining());
        assert!(screen.focus.is_none());
        assert!(screen.pending_layer.is_none());
        assert_eq!(screen.pixel(3, 3), Some([48, 96, 128, 255]));
        screen.refresh_rects(&arena, &[rect], Some(layer));
        assert!(!screen.rough.is_empty());
        assert!(screen.prepare_frame(None, usize::MAX).is_none());
        assert!(screen.show_prepared(&arena, &frame));
        assert!(screen.rough.is_empty());
    }

    #[test]
    fn a_parked_screen_takes_back_every_pixel_and_discards_the_old_dirty_rects() {
        let mut arena = Arena::new();
        let (id, layer) = picture(&mut arena, 83, 65);
        let mut screen = Compositor::new(id);
        screen.sync(&arena);
        screen.park();
        dot(&mut arena, layer, 20, 10);
        screen.refresh(&arena, [20, 10, 21, 11]);
        screen.sync(&arena);
        let version = screen.display().2;
        assert!(screen.prepare_frame(None, usize::MAX).is_none());
        let mut source = Compositor::new(id);
        source.sync(&arena);
        let (frame, _) = source.prepare_frame(None, usize::MAX).unwrap();
        assert!(screen.show_prepared(&arena, &frame));
        assert!(!screen.is_parked());
        assert!(screen.take_parked_changes().is_empty());
        assert_eq!(screen.changed_since(version), None);
        assert_eq!(screen.display().0, source.display().0);
        assert!(!screen.sync(&arena));
        dot(&mut arena, layer, 80, 64);
        let before = screen.display().2;
        screen.refresh(&arena, [80, 64, 81, 65]);
        assert_eq!(screen.changed_since(before), Some(vec![[80, 64, 81, 65]]));
        source.sync(&arena);
        assert_eq!(screen.display().0, source.display().0);
    }
}

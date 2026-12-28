//! Area fills: the paint bucket's flood fill, masked fills and gradients.
//! They work on a copy of a layer's pixels (straight RGBA8); the studio
//! turns the change into one undo step with [`crate::doc::rewrite`].
//!
//! Which pixels a Fill or Auto Select looks at is [`reference`]'s work
//! ([`Refer`], [`Exclude`]); which of them it takes is [`area`]'s
//! ([`AreaSettings`]).

use sue_core::{Arena, EntityId};

use crate::brush::AntiAlias;
use crate::composite::{self, FrameView, RenderOptions};
use crate::doc;
use crate::select::Selection;

// ----- What a fill looks at ----------------------------------------------------------

/// The layers a Fill or Auto Select looks at (Clip Studio Paint's Refer
/// multiple, and its single layer when that is off).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Refer {
    /// The layer being edited only.
    #[default]
    Editing,
    /// Every shown layer.
    All,
    /// The layers picked in the Layer palette, the editing one with them.
    Selected,
    /// The shown layers in the folder the editing layer is in.
    Folder,
    /// The shown reference layers.
    Reference,
}

impl Refer {
    /// Every choice, in Tool Property's order.
    pub const ALL: [Self; 5] = [
        Self::Editing,
        Self::All,
        Self::Selected,
        Self::Folder,
        Self::Reference,
    ];

    /// Its stable name in saved settings.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Editing => "editing",
            Self::All => "all",
            Self::Selected => "selected",
            Self::Folder => "folder",
            Self::Reference => "reference",
        }
    }

    /// The choice named `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|refer| refer.id() == id)
    }

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Editing => tr!("editing-layer"),
            Self::All => tr!("all-layers"),
            Self::Selected => tr!("refer-selected-layers"),
            Self::Folder => tr!("refer-layers-in-folder"),
            Self::Reference => tr!("reference-layer"),
        }
    }
}

/// Layers a fill that looks at several layers leaves out (Clip Studio
/// Paint's exclusions, next to Refer multiple).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools, reason = "one switch each, as shown")]
pub struct Exclude {
    /// Draft layers.
    pub drafts: bool,
    /// Text layers.
    pub text: bool,
    /// Paper layers.
    pub paper: bool,
    /// Locked layers.
    pub locked: bool,
    /// The editing layer itself: only the others are looked at.
    pub editing: bool,
}

impl Default for Exclude {
    /// As Sue Paint always looked: paper left out, everything else in.
    fn default() -> Self {
        Self {
            drafts: false,
            text: false,
            paper: true,
            locked: false,
            editing: false,
        }
    }
}

/// What [`referred`] needs to know of a layer.
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "what a layer is, flag by flag"
)]
pub struct ReferLayer {
    /// The layer.
    pub id: EntityId,
    /// A draft layer.
    pub draft: bool,
    /// A text layer.
    pub text: bool,
    /// A paper layer.
    pub paper: bool,
    /// Locked against edits.
    pub locked: bool,
    /// A reference layer.
    pub reference: bool,
    /// A folder (looked at only through its members).
    pub folder: bool,
    /// The folders around it, innermost first.
    pub around: Vec<EntityId>,
}

impl ReferLayer {
    /// The layers of `picture` as [`referred`] sees them, bottom first.
    #[must_use]
    pub fn of_picture(arena: &Arena, picture: EntityId) -> Vec<Self> {
        doc::layers(arena, picture)
            .into_iter()
            .map(|info| Self {
                id: info.id,
                draft: info.style.draft,
                text: arena
                    .get_by_id(info.id)
                    .is_ok_and(|entity| entity.class() == doc::TEXT),
                paper: info.kind == sue_model::picture::LayerKind::Paper,
                locked: info.locked,
                reference: doc::is_reference(arena, info.id),
                folder: doc::is_folder(arena, info.id),
                around: doc::folders_around(arena, info.id),
            })
            .collect()
    }
}

/// The layers of `layers` a fill refers to, in their order: by `refer`,
/// from the editing layer `editing` with `picked` picked beside it, less
/// what `exclude` leaves out (when it looks at more than one). Folders
/// never count themselves; their members do.
#[must_use]
pub fn referred(
    layers: &[ReferLayer],
    editing: Option<EntityId>,
    picked: &[EntityId],
    refer: Refer,
    exclude: Exclude,
) -> Vec<EntityId> {
    let home = layers
        .iter()
        .find(|layer| Some(layer.id) == editing)
        .and_then(|layer| layer.around.first().copied());
    // A reference folder (an animation folder set as the reference, say)
    // makes every layer in it a reference layer.
    let reference_folders: Vec<EntityId> = layers
        .iter()
        .filter(|layer| layer.folder && layer.reference)
        .map(|layer| layer.id)
        .collect();
    let wanted = |layer: &ReferLayer| match refer {
        Refer::Editing => Some(layer.id) == editing,
        Refer::All => true,
        Refer::Selected => Some(layer.id) == editing || picked.contains(&layer.id),
        Refer::Folder => match home {
            Some(folder) => layer.around.contains(&folder),
            None => layer.around.is_empty(),
        },
        Refer::Reference => {
            layer.reference
                || layer
                    .around
                    .iter()
                    .any(|folder| reference_folders.contains(folder))
        }
    };
    let left_out = |layer: &ReferLayer| {
        refer != Refer::Editing
            && ((exclude.drafts && layer.draft)
                || (exclude.text && layer.text)
                || (exclude.paper && layer.paper)
                || (exclude.locked && layer.locked)
                || (exclude.editing && Some(layer.id) == editing))
    };
    layers
        .iter()
        .filter(|layer| !layer.folder && wanted(layer) && !left_out(layer))
        .map(|layer| layer.id)
        .collect()
}

/// What a fill looks at in `picture`, as straight RGBA8 picture pixels
/// (`size`): the editing layer's own pixels in place, or the referred
/// layers as they show together. `None` when there is no editing layer to
/// look at.
#[must_use]
pub fn reference(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    editing: Option<EntityId>,
    picked: &[EntityId],
    refer: Refer,
    exclude: Exclude,
) -> Option<Vec<u8>> {
    reference_in(arena, picture, size, editing, picked, refer, exclude, None)
}

/// [`reference`] at one frame of an animation: `frame` is what the frame
/// shows (its cels, and the layers its keyframes move or fade), so a fill
/// that looks at several layers sees only the cels of that frame.
#[must_use]
#[allow(
    clippy::too_many_arguments,
    reason = "reference's setting and the frame"
)]
pub fn reference_in(
    arena: &Arena,
    picture: EntityId,
    size: [u32; 2],
    editing: Option<EntityId>,
    picked: &[EntityId],
    refer: Refer,
    exclude: Exclude,
    frame: Option<&FrameView>,
) -> Option<Vec<u8>> {
    if refer == Refer::Editing {
        return layer_on_picture(arena, editing?, size);
    }
    let layers = ReferLayer::of_picture(arena, picture);
    let keep = referred(&layers, editing, picked, refer, exclude);
    let mut view = frame.cloned().unwrap_or_default();
    view.hidden.extend(
        layers
            .iter()
            .filter(|layer| !layer.folder && !keep.contains(&layer.id))
            .map(|layer| layer.id),
    );
    Some(composite::render_view(
        arena,
        picture,
        [0, 0, size[0], size[1]],
        RenderOptions {
            paper: !exclude.paper,
            drafts: !exclude.drafts,
        },
        Some(&view),
    ))
}

/// The pixels of raster layer `layer` laid where they sit in a picture of
/// `size`, clear around them.
fn layer_on_picture(arena: &Arena, layer: EntityId, size: [u32; 2]) -> Option<Vec<u8>> {
    let raster = doc::raster(arena, layer)?;
    let offset = arena
        .get_by_id(layer)
        .map(|entity| sue_model::picture::LayerStyle::of(entity).offset)
        .unwrap_or([0, 0]);
    let [width, height] = size;
    let (lw, lh) = (raster.width(), raster.height());
    let bytes = raster.bytes()?;
    if offset == [0, 0] && [lw, lh] == size {
        return Some(bytes.to_vec());
    }
    let mut out = vec![0; width as usize * height as usize * 4];
    for y in 0..lh {
        let py = i64::from(y) + offset[1];
        if py < 0 || py >= i64::from(height) {
            continue;
        }
        for x in 0..lw {
            let px = i64::from(x) + offset[0];
            if px < 0 || px >= i64::from(width) {
                continue;
            }
            let from = ((y * lw + x) * 4) as usize;
            let to = ((py as u32 * width + px as u32) * 4) as usize;
            out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
        }
    }
    Some(out)
}

// ----- Which pixels it takes ---------------------------------------------------------

/// How Area scaling treats an outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalingMode {
    /// Expand or shrink with a square footprint.
    #[default]
    Rectangle,
    /// Expand or shrink with a circular footprint.
    Round,
    /// Limit growth to the nearest peak of reference ink.
    ToDarkestPixel,
}

/// How a Fill or Auto Select takes its area from what it looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaSettings {
    /// How different a color may be and still count, 0 to 1.
    pub tolerance: f32,
    /// Close gap level, 0 (none) to 4 ([`gap_radius`]).
    pub gap: u32,
    /// Restore closed tips that disappeared under Close gap.
    pub fill_narrow: bool,
    /// Area scaling in pixels: above nothing it spreads under the lines,
    /// below nothing it keeps back from them.
    pub spread: i32,
    /// The shape or ink limit of a nonzero spread.
    pub scaling_mode: ScalingMode,
    /// Only pixels joined to the one clicked (Apply to connected pixels
    /// only); off, every like pixel of the picture.
    pub connected_only: bool,
    /// The edge of the area, hard or softened.
    pub antialias: AntiAlias,
}

impl Default for AreaSettings {
    fn default() -> Self {
        Self {
            tolerance: 0.0,
            gap: 0,
            fill_narrow: false,
            spread: 0,
            scaling_mode: ScalingMode::default(),
            connected_only: true,
            antialias: AntiAlias::None,
        }
    }
}

impl AreaSettings {
    /// Follow the ink for To darkest pixel and for the one-pixel tuck
    /// on a recovered tip. A square tuck could jump a diagonal hairline.
    #[must_use]
    pub fn follows_ink(&self) -> bool {
        (self.spread > 0 && self.scaling_mode == ScalingMode::ToDarkestPixel)
            || (self.spread == 0 && self.gap > 0 && self.connected_only && self.fill_narrow)
    }
}

/// The area a click at `seed` takes in `reference` (straight RGBA8 rows of
/// `size`), as one coverage byte a pixel.
#[must_use]
pub fn area(reference: &[u8], size: [u32; 2], seed: [u32; 2], settings: &AreaSettings) -> Vec<u8> {
    area_with_gap(reference, size, seed, settings, gap_radius(settings.gap))
}

fn area_with_gap(
    reference: &[u8],
    size: [u32; 2],
    seed: [u32; 2],
    settings: &AreaSettings,
    gap: u32,
) -> Vec<u8> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    if seed[0] >= width || seed[1] >= height || reference.len() < count * 4 {
        return vec![0; count];
    }
    if settings.connected_only && gap == 0 && settings.spread == 0 {
        return soften(
            flood(reference, size, seed, settings.tolerance),
            size,
            settings,
        );
    }
    let region = if settings.connected_only {
        // Compare once against the click, even when the nearest surviving
        // center is a slightly different color within tolerance.
        let joined = flood_joined(reference, size, seed, settings.tolerance);
        if gap == 0 {
            joined.into_iter().map(|v| v != 0).collect()
        } else {
            close_from_seed(joined, size, seed, gap, settings.fill_narrow)
        }
    } else {
        like_pixels(reference, size, seed, settings.tolerance)
    };
    let pixels = reference.as_chunks::<4>().0;
    let hard = scale_area(&region, size, settings, |i| pixels[i]);
    soften(hard, size, settings)
}

/// Every pixel of `reference` like the one at `seed`, joined to it or not.
fn like_pixels(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<bool> {
    let premultiplied = |index: usize| {
        let p = &reference[index * 4..index * 4 + 4];
        let alpha = u32::from(p[3]);
        [
            u32::from(p[0]) * alpha / 255,
            u32::from(p[1]) * alpha / 255,
            u32::from(p[2]) * alpha / 255,
            alpha,
        ]
    };
    let target = premultiplied((seed[1] * size[0] + seed[0]) as usize);
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    (0..size[0] as usize * size[1] as usize)
        .map(|index| {
            premultiplied(index)
                .iter()
                .zip(target)
                .all(|(a, b)| a.abs_diff(b) <= limit)
        })
        .collect()
}

/// `mask` with its edge softened: not at all for [`AntiAlias::None`],
/// then over one, two or three pixels.
#[must_use]
pub fn antialias(mask: &[u8], width: u32, height: u32, level: AntiAlias) -> Vec<u8> {
    let passes = match level {
        AntiAlias::None => 0,
        AntiAlias::Weak => 1,
        AntiAlias::Medium => 2,
        AntiAlias::Strong => 3,
    };
    let (w, h) = (width as usize, height as usize);
    let mut out = mask.to_vec();
    if w == 0 || h == 0 {
        return out;
    }
    for _ in 0..passes {
        let from = out.clone();
        for y in 0..h {
            for x in 0..w {
                let mut sum = 0_u32;
                let mut n = 0_u32;
                for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                        sum += u32::from(from[ny * w + nx]);
                        n += 1;
                    }
                }
                out[y * w + x] = ((sum + n / 2) / n) as u8;
            }
        }
    }
    out
}

/// The area a flood fill from `seed` reaches in `reference` (straight RGBA8
/// rows of `size`): one coverage byte per pixel. Pixels count as the same
/// when no premultiplied channel differs by more than `tolerance` (0 to 1).
/// The area grows by one pixel so it tucks under anti-aliased edges.
#[must_use]
pub fn flood(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<u8> {
    let [width, height] = size;
    let mask = flood_joined(reference, size, seed, tolerance);
    if mask.len() < width as usize * height as usize || width == 0 || height == 0 {
        return mask;
    }
    grow(&mask, width, height)
}

/// The pixels joined to `seed` that are like it, one byte a pixel, not
/// yet grown under the edge.
fn flood_joined(reference: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<u8> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    let mut mask = vec![0_u8; count];
    if seed[0] >= width || seed[1] >= height || reference.len() < count * 4 {
        return mask;
    }
    let premultiplied = |index: usize| {
        let p = &reference[index * 4..index * 4 + 4];
        let alpha = u32::from(p[3]);
        [
            u32::from(p[0]) * alpha / 255,
            u32::from(p[1]) * alpha / 255,
            u32::from(p[2]) * alpha / 255,
            alpha,
        ]
    };
    let target = premultiplied((seed[1] * width + seed[0]) as usize);
    let limit = (tolerance.clamp(0.0, 1.0) * 255.0).round() as u32;
    let same = |index: usize| {
        premultiplied(index)
            .iter()
            .zip(target)
            .all(|(a, b)| a.abs_diff(b) <= limit)
    };
    let mut stack = vec![(seed[0], seed[1])];
    while let Some((x, y)) = stack.pop() {
        let row = (y * width) as usize;
        if mask[row + x as usize] != 0 || !same(row + x as usize) {
            continue;
        }
        let mut left = x;
        while left > 0 && mask[row + left as usize - 1] == 0 && same(row + left as usize - 1) {
            left -= 1;
        }
        let mut right = x;
        while right + 1 < width
            && mask[row + right as usize + 1] == 0
            && same(row + right as usize + 1)
        {
            right += 1;
        }
        for fill in left..=right {
            mask[row + fill as usize] = 255;
            for ny in [y.wrapping_sub(1), y + 1] {
                if ny < height {
                    let below = (ny * width + fill) as usize;
                    if mask[below] == 0 && same(below) {
                        stack.push((fill, ny));
                    }
                }
            }
        }
    }
    mask
}

/// How far a Close gap level (0 none, then weak to strongest) reaches,
/// in pixels.
#[must_use]
pub const fn gap_radius(level: u32) -> u32 {
    match level {
        0 => 0,
        1 => 2,
        2 => 4,
        3 => 7,
        _ => 11,
    }
}

/// `mask` (one flag a pixel) grown by `radius` pixels, a square at a time.
fn dilate(mask: &[bool], width: u32, height: u32, radius: u32) -> Vec<bool> {
    if radius == 0 {
        return mask.to_vec();
    }
    let (w, h) = (width as usize, height as usize);
    let r = (radius as usize).min(w.max(h));
    // Each scan rewrites every prefix after the initial zero.
    let mut prefix = vec![0_u32; w.max(h) + 1];
    let mut across = vec![false; mask.len()];
    for y in 0..h {
        let row = &mask[y * w..(y + 1) * w];
        for x in 0..w {
            prefix[x + 1] = prefix[x] + u32::from(row[x]);
        }
        for x in 0..w {
            let (low, high) = (x.saturating_sub(r), (x + r + 1).min(w));
            across[y * w + x] = prefix[high] > prefix[low];
        }
    }
    let mut out = vec![false; mask.len()];
    for x in 0..w {
        for y in 0..h {
            prefix[y + 1] = prefix[y] + u32::from(across[y * w + x]);
        }
        for y in 0..h {
            let (low, high) = (y.saturating_sub(r), (y + r + 1).min(h));
            out[y * w + x] = prefix[high] > prefix[low];
        }
    }
    out
}

/// A flood fill that closes gaps in lines (Clip Studio Paint's Close gap)
/// and spreads under them (Area scaling): the lines (pixels that are not
/// like the seed) count as `gap` pixels thicker while flooding, so small
/// breaks hold the fill in; the area then grows back up to the lines it
/// was kept from, and `spread` pixels further, under them.
/// An ambiguous click between sealed regions leaves the mask empty.
#[must_use]
pub fn flood_closing(
    reference: &[u8],
    size: [u32; 2],
    seed: [u32; 2],
    tolerance: f32,
    gap: u32,
    spread: i32,
) -> Vec<u8> {
    area_with_gap(
        reference,
        size,
        seed,
        &AreaSettings {
            tolerance,
            spread,
            ..AreaSettings::default()
        },
        gap,
    )
}

/// A surviving center has a completely open square of radius r. Every
/// click in that square can reach it by side steps, even in a corner.
/// One extra side step reaches curved edges. Remember whether a line
/// backs that step before allowing a fill out to the canvas boundary.
fn nearby_centers(
    walls: &[bool],
    blocked: &[bool],
    [width, height]: [u32; 2],
    [sx, sy]: [u32; 2],
    gap: u32,
) -> (Vec<usize>, bool) {
    let (w, h) = (width as usize, height as usize);
    let (x, y) = (sx as usize, sy as usize);
    let start = y * w + x;
    if !blocked[start] {
        return (vec![start], true);
    }
    let r = gap as usize;
    let reach = r.saturating_add(1);
    let mut nearest = Vec::new();
    let mut allow_exterior = false;
    let mut best = (usize::MAX, usize::MAX);
    for cy in y.saturating_sub(reach)..=y.saturating_add(reach).min(h - 1) {
        for cx in x.saturating_sub(reach)..=x.saturating_add(reach).min(w - 1) {
            let index = cy * w + cx;
            if blocked[index] {
                continue;
            }
            let dx = x.abs_diff(cx);
            let dy = y.abs_diff(cy);
            if dx > r && dy > r {
                continue;
            }
            let against_line = if dx > r {
                if cx > x {
                    x == 0 || walls[start - 1]
                } else {
                    x + 1 == w || walls[start + 1]
                }
            } else if dy > r {
                if cy > y {
                    y == 0 || walls[start - w]
                } else {
                    y + 1 == h || walls[start + w]
                }
            } else {
                true
            };
            let distance = (dx.max(dy), dx + dy);
            if distance < best {
                best = distance;
                nearest.clear();
                allow_exterior = false;
            }
            if distance == best {
                nearest.push(index);
                allow_exterior |= against_line;
            }
        }
    }
    (nearest, allow_exterior)
}

/// Side steps only. A diagonal step could cross a one-pixel line.
fn neighbours(i: usize, w: usize, count: usize) -> impl Iterator<Item = usize> {
    let x = i % w;
    [
        (x > 0).then_some(i.wrapping_sub(1)),
        (x + 1 < w).then_some(i + 1),
        (i >= w).then_some(i.wrapping_sub(w)),
        (i + w < count).then_some(i + w),
    ]
    .into_iter()
    .flatten()
}

/// A click far down a taper may have no surviving center within the
/// gap radius. Follow the original passage back to a possible center.
/// The closed-tip check below must still reach the click from that side.
fn center_from_tip(start: usize, w: usize, walls: &[bool], blocked: &[bool]) -> Option<usize> {
    let mut seen = vec![false; walls.len()];
    let mut queue = std::collections::VecDeque::from([start]);
    seen[start] = true;
    while let Some(i) = queue.pop_front() {
        for next in neighbours(i, w, walls.len()) {
            if !blocked[next] {
                return Some(next);
            }
            if !walls[next] && !seen[next] {
                seen[next] = true;
                queue.push_back(next);
            }
        }
    }
    None
}

/// Take one connected center, then undo the same square thickening.
/// No flood through the original open break is allowed on an edge click.
fn close_from_seed(
    joined: Vec<u8>,
    size: [u32; 2],
    seed: [u32; 2],
    gap: u32,
    fill_narrow: bool,
) -> Vec<bool> {
    let [width, height] = size;
    let (w, h) = (width as usize, height as usize);
    let walls: Vec<bool> = joined.into_iter().map(|v| v == 0).collect();
    let blocked = dilate(&walls, width, height, gap);
    let (mut centers, allow_exterior) = nearby_centers(&walls, &blocked, size, seed, gap);
    let click = seed[1] as usize * w + seed[0] as usize;
    if centers.is_empty() && fill_narrow && blocked.iter().any(|&v| !v) {
        centers.extend(center_from_tip(click, w, &walls, &blocked));
    }
    let Some(&start) = centers.first() else {
        // The original connected component can be restored whole only
        // when it is enclosed and completely erased by thickening. A
        // small pocket open to the background must not flood the canvas.
        let enclosed = blocked.iter().all(|&v| v)
            && walls[..w].iter().all(|&v| v)
            && walls[w * (h - 1)..].iter().all(|&v| v)
            && walls.chunks_exact(w).all(|row| row[0] && row[w - 1]);
        return walls.into_iter().map(|wall| enclosed && !wall).collect();
    };
    let mut region = vec![false; walls.len()];
    let mut queue = std::collections::VecDeque::from([start]);
    region[start] = true;
    while let Some(i) = queue.pop_front() {
        let (x, y) = (i % w, i / w);
        // At a break a small pocket may have vanished under the lines.
        // Do not take the lone background center across its opening.
        if !allow_exterior && (x == 0 || y == 0 || x + 1 == w || y + 1 == h) {
            region.fill(false);
            return region;
        }
        for next in neighbours(i, w, walls.len()) {
            if !blocked[next] && !region[next] {
                region[next] = true;
                queue.push_back(next);
            }
        }
    }
    // Ties within one region are harmless. Across different regions a
    // choice based on traversal order would change on reflecting the art.
    if centers.iter().any(|&i| !region[i]) {
        region.fill(false);
        return region;
    }
    let narrow_walls = fill_narrow.then_some(blocked);
    let restored = dilate(&region, width, height, gap);
    for (i, inside) in region.iter_mut().enumerate() {
        let (x, y) = (i % w, i / w);
        *inside = restored[i]
            || !walls[i]
                && (x > 0 && restored[i - 1]
                    || x + 1 < w && restored[i + 1]
                    || y > 0 && restored[i - w]
                    || y + 1 < h && restored[i + w]);
    }
    if let Some(blocked) = narrow_walls {
        restore_tips(&mut region, &walls, &blocked, size, |_| true);
        if !region[click] {
            region.fill(false);
        }
    }
    region
}

/// The usual one-pixel overlap plus the chosen spread. Shrinking eats
/// into the tucked mask from outside. Only growth can follow ink.
fn scale_area(
    region: &[bool],
    size: [u32; 2],
    settings: &AreaSettings,
    pixel: impl Fn(usize) -> [u8; 4],
) -> Vec<u8> {
    let [width, height] = size;
    let spread = settings.spread;
    let shrink = spread < 0;
    let radius = spread.unsigned_abs() + u32::from(!shrink);
    if settings.follows_ink() {
        return to_darkest(region, width as usize, radius, pixel);
    }
    let outside;
    let source = if shrink {
        outside = dilate(region, width, height, 1)
            .into_iter()
            .map(|v| !v)
            .collect::<Vec<_>>();
        &outside[..]
    } else {
        region
    };
    let coverage = |inside: bool| if inside != shrink { 255 } else { 0 };
    if settings.scaling_mode == ScalingMode::Round && spread != 0 {
        // Use the same Euclidean distances as Expand selected area. The
        // half-coverage contour is the hard disk, before anti-aliasing.
        let edge = crate::effects::Edge::build(
            |x, y| {
                if x >= 0
                    && y >= 0
                    && x < i64::from(width)
                    && y < i64::from(height)
                    && source[y as usize * width as usize + x as usize]
                {
                    1.0
                } else {
                    0.0
                }
            },
            [0, 0, width, height],
            radius.min(21) as f32,
        );
        return (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .map(|(x, y)| coverage(edge.at(x, y) >= 0.5))
            .collect();
    }
    dilate(source, width, height, radius)
        .into_iter()
        .map(coverage)
        .collect()
}

/// Follow increasing opacity on a transparent reference and decreasing
/// luminance on opaque artwork. A flat crest stops the front at its first
/// pixel. A flat opening left by Close gap cannot lead it out of the fill.
fn to_darkest(
    region: &[bool],
    width: usize,
    radius: u32,
    pixel: impl Fn(usize) -> [u8; 4],
) -> Vec<u8> {
    let strength = |i| {
        let [r, g, b, a] = pixel(i);
        let luma = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
        (a, if a == 0 { 0 } else { 255_000 - luma })
    };
    let mut mask: Vec<u8> = region.iter().map(|&v| if v { 255 } else { 0 }).collect();
    let mut front = std::collections::VecDeque::new();
    let mut advance = |i: usize, front: &mut std::collections::VecDeque<usize>| {
        for next in neighbours(i, width, region.len()) {
            if mask[next] == 0 && strength(next) > strength(i) {
                mask[next] = 255;
                front.push_back(next);
            }
        }
    };
    for (i, &inside) in region.iter().enumerate() {
        if inside {
            advance(i, &mut front);
        }
    }
    for _ in 1..radius {
        if front.is_empty() {
            break;
        }
        for _ in 0..front.len() {
            let i = front.pop_front().expect("a pixel on this front");
            advance(i, &mut front);
        }
    }
    mask
}

fn soften(hard: Vec<u8>, [width, height]: [u32; 2], settings: &AreaSettings) -> Vec<u8> {
    if settings.antialias == AntiAlias::None {
        return hard;
    }
    let mut out = antialias(&hard, width, height, settings.antialias);
    if settings.follows_ink() {
        // Softening across the peak would put a halo past a hairline.
        for (cover, limit) in out.iter_mut().zip(hard) {
            *cover = (*cover).min(limit);
        }
    }
    out
}

/// The mask grown by one pixel in every direction.
fn grow(mask: &[u8], width: u32, height: u32) -> Vec<u8> {
    let mut out = mask.to_vec();
    for y in 0..height {
        for x in 0..width {
            if mask[(y * width + x) as usize] != 0 {
                continue;
            }
            let touches = (y.saturating_sub(1)..=(y + 1).min(height - 1)).any(|ny| {
                (x.saturating_sub(1)..=(x + 1).min(width - 1))
                    .any(|nx| mask[(ny * width + nx) as usize] != 0)
            });
            if touches {
                out[(y * width + x) as usize] = 255;
            }
        }
    }
    out
}

/// Lays `color` (sRGB 0 to 1) at `opacity` over the layer pixels covered by
/// `mask` (one byte per picture pixel). The layer is `layer_size` and sits
/// at `offset` in a picture of `picture_size`. `alpha_lock` keeps alpha.
#[allow(clippy::too_many_arguments, reason = "a fill names its whole setting")]
pub fn paint_mask(
    pixels: &mut [u8],
    layer_size: [u32; 2],
    offset: [i64; 2],
    mask: &[u8],
    picture_size: [u32; 2],
    color: [f32; 3],
    opacity: f32,
    alpha_lock: bool,
) {
    for y in 0..layer_size[1] {
        for x in 0..layer_size[0] {
            let (px, py) = (i64::from(x) + offset[0], i64::from(y) + offset[1]);
            if px < 0
                || py < 0
                || px >= i64::from(picture_size[0])
                || py >= i64::from(picture_size[1])
            {
                continue;
            }
            let cover = f32::from(mask[(py as u32 * picture_size[0] + px as u32) as usize]) / 255.0;
            if cover <= 0.0 {
                continue;
            }
            let at = ((y * layer_size[0] + x) * 4) as usize;
            let old = crate::doc::unit(&pixels[at..at + 4]);
            let amount = cover * opacity;
            let out = if alpha_lock {
                [
                    old[0] + (color[0] - old[0]) * amount,
                    old[1] + (color[1] - old[1]) * amount,
                    old[2] + (color[2] - old[2]) * amount,
                    old[3],
                ]
            } else {
                sue_model::BlendMode::Normal.composite(old, [color[0], color[1], color[2], amount])
            };
            pixels[at..at + 4].copy_from_slice(&crate::doc::bytes(out));
        }
    }
}

/// A linear (or radial) gradient from `from` to `to` (picture pixels),
/// `start` to `end` (straight RGBA 0 to 1), laid over the layer's pixels
/// inside `selection` (or everywhere).
#[allow(
    clippy::too_many_arguments,
    reason = "a gradient names its whole setting"
)]
pub fn gradient(
    pixels: &mut [u8],
    layer_size: [u32; 2],
    offset: [i64; 2],
    [from, to]: [[f32; 2]; 2],
    [start, end]: [[f32; 4]; 2],
    radial: bool,
    selection: Option<&Selection>,
    alpha_lock: bool,
) {
    let byte = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    let stop = |at: f32, [r, g, b, a]: [f32; 4]| crate::gradient_map::Stop {
        at,
        rgb: [byte(r), byte(g), byte(b)],
        alpha: byte(a),
        color: crate::gradient_map::StopColor::Own,
    };
    let look = crate::gradient::Look {
        map: crate::gradient_map::GradientMap::of(&[stop(0.0, start), stop(1.0, end)])
            .unwrap_or_default(),
        shape: if radial {
            crate::gradient::Shape::Circle
        } else {
            crate::gradient::Shape::Linear
        },
        ..crate::gradient::Look::default()
    };
    crate::gradient::lay(
        pixels,
        layer_size,
        offset,
        [from, to],
        &look,
        &crate::gradient::Lay {
            selection,
            alpha_lock,
            ..crate::gradient::Lay::default()
        },
    );
}

/// Which colors Advanced Fill (and its Target color) fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// Everything in the area.
    All,
    /// Only see-through pixels.
    Transparent,
    /// Anything not see-through.
    NotTransparent,
    /// Only black ink.
    Black,
    /// Anything but black ink.
    NotBlack,
    /// White and see-through pixels.
    WhiteOrClear,
    /// Anything but white or see-through.
    NotWhiteOrClear,
    /// Areas see-through pixels close in (with Fill closed area).
    SurroundedByClear,
    /// Areas black ink closes in (with Fill closed area).
    SurroundedByBlack,
    /// Areas white and see-through pixels close in (with Fill closed area).
    SurroundedByWhite,
    /// See-through pixels, the faintly covered edges of lines counted as
    /// see-through too.
    SemiClear,
}

impl Target {
    /// Every target, in Clip Studio Paint's order.
    pub const ALL: [Self; 11] = [
        Self::All,
        Self::Transparent,
        Self::NotTransparent,
        Self::SurroundedByClear,
        Self::Black,
        Self::NotBlack,
        Self::SurroundedByBlack,
        Self::WhiteOrClear,
        Self::NotWhiteOrClear,
        Self::SurroundedByWhite,
        Self::SemiClear,
    ];

    /// Whether the dialog offers it: "Other than" without Fill closed
    /// area, "Area surrounded by" only with it, as Clip Studio Paint does.
    #[must_use]
    pub fn offered(self, closed: bool) -> bool {
        match self {
            Self::NotTransparent | Self::NotBlack | Self::NotWhiteOrClear => !closed,
            Self::SurroundedByClear | Self::SurroundedByBlack | Self::SurroundedByWhite => closed,
            _ => true,
        }
    }

    /// `pixel` (straight RGBA8) is one this target fills, `tolerance` (0
    /// to 1) widening what counts.
    #[must_use]
    pub fn matches(self, pixel: [u8; 4], tolerance: f32) -> bool {
        let alpha = f32::from(pixel[3]) / 255.0;
        let luma = (0.299 * f32::from(pixel[0])
            + 0.587 * f32::from(pixel[1])
            + 0.114 * f32::from(pixel[2]))
            / 255.0;
        let clear = alpha <= tolerance.max(1.0 / 255.0);
        let black = alpha >= 0.5 && luma <= tolerance.max(0.05);
        let white = clear || luma >= 1.0 - tolerance.max(0.05);
        match self {
            Self::All => true,
            Self::Transparent => clear,
            Self::NotTransparent => !clear,
            Self::Black => black,
            Self::NotBlack => !black,
            Self::WhiteOrClear => white,
            Self::NotWhiteOrClear => !white,
            // Inside what surrounds it: everything but the surrounding.
            Self::SurroundedByClear => !clear,
            Self::SurroundedByBlack => !black,
            Self::SurroundedByWhite => !white,
            Self::SemiClear => alpha < 0.98,
        }
    }
}

/// Advanced Fill's settings that decide where it fills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdvancedArea {
    /// Which colors are filled.
    pub target: Target,
    /// 0 to 1.
    pub tolerance: f32,
    /// Pixels the area grows (or, below 0, shrinks) by.
    pub scaling: i32,
    /// Grow and shrink with rounded corners (else square).
    pub round: bool,
    /// Fill only the closed areas inside the selection.
    pub closed: bool,
    /// Gaps in lines this wide hold a closed area in.
    pub gap: u32,
    /// The canvas's edge counts as a line.
    pub border: bool,
    /// The fill's edge is softened.
    pub anti_alias: bool,
}

impl Default for AdvancedArea {
    fn default() -> Self {
        Self {
            target: Target::All,
            tolerance: 0.1,
            scaling: 0,
            round: false,
            closed: false,
            gap: 0,
            border: false,
            anti_alias: true,
        }
    }
}

/// `mask` grown by `steps` pixels (square, or near round when `round`),
/// staying where `allowed` is set.
fn grow_area(
    mask: &[bool],
    size: [u32; 2],
    steps: u32,
    round: bool,
    allowed: &[bool],
) -> Vec<bool> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let mut now = mask.to_vec();
    for step in 0..steps {
        // Rounded: every other step reaches only the four sides.
        let diagonal = !round || step % 2 == 1;
        let before = now.clone();
        for y in 0..h {
            for x in 0..w {
                let at = y * w + x;
                if before[at] || !allowed[at] {
                    continue;
                }
                let mut near = false;
                for (dx, dy) in [
                    (-1, 0),
                    (1, 0),
                    (0, -1),
                    (0, 1),
                    (-1, -1),
                    (1, -1),
                    (-1, 1),
                    (1, 1),
                ] {
                    if !diagonal && dx != 0 && dy != 0 {
                        continue;
                    }
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < w
                        && (ny as usize) < h
                        && before[ny as usize * w + nx as usize]
                    {
                        near = true;
                        break;
                    }
                }
                now[at] = near;
            }
        }
    }
    now
}

/// Where Advanced Fill fills: one coverage byte per pixel of `size`.
/// `reference` is what it looks at (straight RGBA8), `region` the
/// selection's coverage (or 255 everywhere).
#[must_use]
pub fn advanced_mask(
    reference: &[u8],
    size: [u32; 2],
    region: &[u8],
    area: &AdvancedArea,
) -> Vec<u8> {
    let (w, h) = (size[0] as usize, size[1] as usize);
    let count = w * h;
    if reference.len() < count * 4 || region.len() < count {
        return vec![0; count];
    }
    let inside: Vec<bool> = region.iter().map(|cover| *cover > 127).collect();
    let matches: Vec<bool> = reference
        .as_chunks::<4>()
        .0
        .iter()
        .take(count)
        .map(|pixel| area.target.matches(*pixel, area.tolerance))
        .collect();
    let everywhere = vec![true; count];
    let mut fill: Vec<bool> = (0..count).map(|at| inside[at] && matches[at]).collect();
    if area.closed {
        // Lines (what is not filled), thickened by the gap, hold areas in.
        let lines: Vec<bool> = matches.iter().map(|matched| !matched).collect();
        let thick = grow_area(&lines, size, area.gap, true, &everywhere);
        let open: Vec<bool> = (0..count).map(|at| fill[at] && !thick[at]).collect();
        // Keep the pieces that touch neither the area's edge nor (unless
        // it counts as a line) the canvas's.
        let mut kept = vec![false; count];
        let mut seen = vec![false; count];
        for start in 0..count {
            if !open[start] || seen[start] {
                continue;
            }
            let mut piece = vec![start];
            let mut stack = vec![start];
            seen[start] = true;
            let mut leaks = false;
            while let Some(at) = stack.pop() {
                let (x, y) = (at % w, at / w);
                for (dx, dy) in [(-1_i64, 0_i64), (1, 0), (0, -1), (0, 1)] {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx < 0 || ny < 0 || nx as usize >= w || ny as usize >= h {
                        leaks |= !area.border;
                        continue;
                    }
                    let next = ny as usize * w + nx as usize;
                    if !inside[next] {
                        leaks = true;
                    } else if open[next] && !seen[next] {
                        seen[next] = true;
                        stack.push(next);
                        piece.push(next);
                    }
                }
            }
            if !leaks {
                for at in piece {
                    kept[at] = true;
                }
            }
        }
        // Back up to the lines the gap kept it from.
        fill = grow_area(&kept, size, area.gap, true, &fill);
    }
    if area.scaling > 0 {
        fill = grow_area(&fill, size, area.scaling as u32, area.round, &inside);
    } else if area.scaling < 0 {
        let outside: Vec<bool> = fill.iter().map(|filled| !filled).collect();
        let eaten = grow_area(
            &outside,
            size,
            area.scaling.unsigned_abs(),
            area.round,
            &everywhere,
        );
        fill = eaten.iter().map(|out| !out).collect();
    }
    (0..count)
        .map(|at| {
            if fill[at] {
                return 255;
            }
            if !area.anti_alias || !inside[at] {
                return 0;
            }
            // A soft edge: part covered by how much of the fill is next to it.
            let (x, y) = (at % w, at / w);
            let mut near = 0_u32;
            for dy in -1_i64..=1 {
                for dx in -1_i64..=1 {
                    let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < w
                        && (ny as usize) < h
                        && fill[ny as usize * w + nx as usize]
                    {
                        near += 1;
                    }
                }
            }
            (near * 255 / 18) as u8
        })
        .collect()
}

/// Lays `color` (sRGB 0 to 1, or `None` to erase) at `opacity` in `blend`
/// over the layer pixels `mask` covers, as [`paint_mask`] places them.
#[allow(clippy::too_many_arguments, reason = "a fill names its whole setting")]
pub fn paint_blended(
    pixels: &mut [u8],
    layer_size: [u32; 2],
    offset: [i64; 2],
    mask: &[u8],
    picture_size: [u32; 2],
    color: Option<[f32; 3]>,
    opacity: f32,
    blend: sue_model::BlendMode,
    alpha_lock: bool,
) {
    for y in 0..layer_size[1] {
        for x in 0..layer_size[0] {
            let (px, py) = (i64::from(x) + offset[0], i64::from(y) + offset[1]);
            if px < 0
                || py < 0
                || px >= i64::from(picture_size[0])
                || py >= i64::from(picture_size[1])
            {
                continue;
            }
            let cover = f32::from(mask[(py as u32 * picture_size[0] + px as u32) as usize]) / 255.0;
            if cover <= 0.0 {
                continue;
            }
            let at = ((y * layer_size[0] + x) * 4) as usize;
            let old = crate::doc::unit(&pixels[at..at + 4]);
            let amount = cover * opacity;
            let mut out = match color {
                None => [old[0], old[1], old[2], old[3] * (1.0 - amount)],
                Some([r, g, b]) => blend.composite(old, [r, g, b, amount]),
            };
            if alpha_lock {
                out[3] = old[3];
            }
            pixels[at..at + 4].copy_from_slice(&crate::doc::bytes(out));
        }
    }
}

/// Close and fill with the original half-opaque line threshold and
/// a one-pixel overlap under the ink.
#[must_use]
pub fn enclosed(reference: &[u8], size: [u32; 2], lasso: &[u8]) -> Vec<u8> {
    enclosed_with(
        reference,
        size,
        lasso,
        &AreaSettings {
            tolerance: 127.0 / 255.0,
            ..AreaSettings::default()
        },
    )
}

/// The only missing pixels that belong to a closed tip are those cut
/// off by ink and this fill. Any route to another surviving center,
/// the canvas edge or the outside of the stroke means a real opening.
fn restore_tips(
    region: &mut [bool],
    walls: &[bool],
    blocked: &[bool],
    size: [u32; 2],
    inside: impl Fn(usize) -> bool,
) {
    let missing = |i: usize| !walls[i] && !region[i];
    let tips = contained(
        size,
        |i| missing(i) && blocked[i] && inside(i),
        |i| missing(i) && (!blocked[i] || !inside(i)),
    );
    for (keep, tip) in region.iter_mut().zip(tips) {
        *keep |= tip;
    }
}

/// Which clear pixels are cut off from the lasso's boundary by ink.
fn closed_regions(lines: &[bool], size: [u32; 2], lasso: &[u8], ink_at_edge: bool) -> Vec<bool> {
    // A pen that just covers a hole need not also cover the ink around it.
    contained(
        size,
        |i| !lines[i] && lasso[i] >= 128,
        |i| lasso[i] < 128 && !(ink_at_edge && lines[i]),
    )
}

/// Flood from the outside in, marking each pixel before it is queued.
/// The queue holds the advancing edge even on a large, empty sheet.
fn contained(
    [width, height]: [u32; 2],
    candidate: impl Fn(usize) -> bool,
    open: impl Fn(usize) -> bool,
) -> Vec<bool> {
    let (w, h) = (width as usize, height as usize);
    let mut keep = vec![false; w * h];
    let mut queue = std::collections::VecDeque::new();
    for (i, cell) in keep.iter_mut().enumerate() {
        if !candidate(i) {
            continue;
        }
        let (x, y) = (i % w, i / w);
        if x == 0
            || y == 0
            || x + 1 == w
            || y + 1 == h
            || open(i - 1)
            || open(i + 1)
            || open(i - w)
            || open(i + w)
        {
            queue.push_back(i);
        } else {
            *cell = true;
        }
    }
    while let Some(i) = queue.pop_front() {
        for next in neighbours(i, w, keep.len()) {
            if keep[next] {
                keep[next] = false;
                queue.push_back(next);
            }
        }
    }
    keep
}

/// Close and fill using the tool's settings. With connected pixels on,
/// keep each clear area the ink closes off from the lasso edge. With it
/// off, open areas inside the lasso qualify too. As in a bucket fill
/// starting on transparency, tolerance controls how faint a line can be.
#[must_use]
pub fn enclosed_with(
    reference: &[u8],
    size: [u32; 2],
    lasso: &[u8],
    settings: &AreaSettings,
) -> Vec<u8> {
    let [width, height] = size;
    let count = width as usize * height as usize;
    if reference.len() / 4 < count || lasso.len() < count {
        return vec![0; count];
    }
    let limit = line_threshold(settings);
    let pixels = reference.as_chunks::<4>().0;
    let lines: Vec<bool> = pixels[..count].iter().map(|p| p[3] > limit).collect();
    enclosed_area(&lines, size, lasso, settings, false, |i| pixels[i])
}

fn line_threshold(settings: &AreaSettings) -> u8 {
    ((settings.tolerance.clamp(0.0, 1.0) * 255.0).round() as u8).min(254)
}

/// A loop and a painted stroke share gap closing, scaling and smoothing.
fn enclosed_area(
    lines: &[bool],
    size: [u32; 2],
    lasso: &[u8],
    settings: &AreaSettings,
    ink_at_edge: bool,
    pixel: impl Fn(usize) -> [u8; 4],
) -> Vec<u8> {
    let [width, height] = size;
    let count = lines.len();
    let mut region = if settings.connected_only {
        closed_regions(lines, size, lasso, ink_at_edge)
    } else {
        (0..count).map(|i| !lines[i] && lasso[i] >= 128).collect()
    };
    let gap = gap_radius(settings.gap);
    if settings.connected_only && gap > 0 {
        // Keep the original islands too. A strong gap setting can
        // otherwise swallow small closed details such as a pupil.
        let thick = dilate(lines, width, height, gap);
        let sealed = closed_regions(&thick, size, lasso, ink_at_edge);
        let narrow_walls = settings.fill_narrow.then_some(thick);
        let restored = dilate(&sealed, width, height, gap);
        for (i, keep) in region.iter_mut().enumerate() {
            *keep |= restored[i] && !lines[i] && lasso[i] >= 128;
        }
        if let Some(blocked) = narrow_walls {
            restore_tips(&mut region, lines, &blocked, size, |i| lasso[i] >= 128);
        }
    }
    let hard = if settings.spread == 0 {
        // Keep the original one-pixel tuck on the four sides only.
        let w = width as usize;
        (0..count)
            .map(|i| {
                let under = lines[i]
                    && ((i % w > 0 && region[i - 1])
                        || (i % w + 1 < w && region[i + 1])
                        || (i >= w && region[i - w])
                        || (i + w < count && region[i + w]));
                if region[i] || under { 255 } else { 0 }
            })
            .collect::<Vec<_>>()
    } else {
        scale_area(&region, size, settings, pixel)
    };
    let mut out = soften(hard, size, settings);
    for (i, value) in out.iter_mut().enumerate() {
        // Filling the open spaces on both sides of a stroke mustn't
        // cover the ink separating them.
        // Under a pen, scaling can extend beneath ink, but not through
        // that ink into open ground on the other side of a hairline.
        if (!settings.connected_only && lines[i])
            || (ink_at_edge && settings.connected_only && !region[i] && !lines[i])
        {
            *value = 0;
        } else {
            *value = ((u16::from(*value) * u16::from(lasso[i]) + 127) / 255) as u8;
        }
    }
    out
}

/// Leftover pen. Find closed spots covered by the round tip swept along
/// an open stroke, including a single tap. Work on the stroke's bounds
/// with a margin for gap closing. The returned mask is in picture space.
#[must_use]
pub fn leftover_pen(
    reference: &[u8],
    size: [u32; 2],
    points: &[[f32; 2]],
    diameter: f32,
    settings: &AreaSettings,
) -> Vec<u8> {
    let [width, height] = size;
    let stride = width as usize;
    let mut out = vec![0; stride * height as usize];
    if points.is_empty()
        || !diameter.is_finite()
        || diameter <= 0.0
        || reference.len() / 4 < out.len()
    {
        return out;
    }
    let radius = (diameter * 0.5).max(0.5);
    // At the smallest sizes a click always takes its own pixel, even
    // at an exact pixel corner.
    let center = |p: [f32; 2]| {
        if radius < 1.0 {
            p.map(|v| v.floor() + 0.5)
        } else {
            p
        }
    };
    let margin = radius + gap_radius(settings.gap) as f32 + 4.0;
    let (mut x0, mut y0, mut x1, mut y1) = (width, height, 0, 0);
    for &point in points {
        let [x, y] = center(point);
        if !x.is_finite() || !y.is_finite() {
            return out;
        }
        x0 = x0.min((x - margin) as u32);
        y0 = y0.min((y - margin) as u32);
        x1 = x1.max(((x + margin).ceil() as u32).min(width));
        y1 = y1.max(((y + margin).ceil() as u32).min(height));
    }
    if x0 >= x1 || y0 >= y1 {
        return out;
    }
    let tile = [x1 - x0, y1 - y0];
    let row = tile[0] as usize;
    let mut sweep = vec![0; row * tile[1] as usize];
    let mut a = center(points[0]);
    // The same span as a round brush, so even widely spaced samples
    // cover a continuous line. Overlapping passes count only once.
    for &point in points {
        let b = center(point);
        let top = ((a[1].min(b[1]) - radius) as u32).max(y0);
        let bottom = ((a[1].max(b[1]) + radius).ceil() as u32).min(y1);
        for y in top..bottom {
            if let Some((lo, hi)) = sue_brush::raster::segment_span(a, b, radius, y as f32 + 0.5) {
                let left = ((lo - 0.5).ceil() as u32).max(x0);
                let right = ((hi + 0.5).floor() as u32).min(x1);
                if left < right {
                    let start = (y - y0) as usize * row;
                    sweep[start + (left - x0) as usize..start + (right - x0) as usize].fill(255);
                }
            }
        }
        a = b;
    }
    let limit = line_threshold(settings);
    let mut lines = Vec::with_capacity(sweep.len());
    let start = |y: u32| y as usize * stride + x0 as usize;
    let pixels = reference.as_chunks::<4>().0;
    for y in y0..y1 {
        lines.extend(
            pixels[start(y)..start(y) + row]
                .iter()
                .map(|p| p[3] > limit),
        );
    }
    let coverage = enclosed_area(&lines, tile, &sweep, settings, true, |i| {
        pixels[start(y0 + (i / row) as u32) + i % row]
    });
    for (y, values) in (y0..y1).zip(coverage.chunks_exact(row)) {
        out[start(y)..start(y) + row].copy_from_slice(values);
    }
    out
}

/// Inside `lasso`, what the editing layer (`layer`,
/// RGBA as it lies on the picture) left unpainted, where no line in
/// `reference` (RGBA) is either. Lines and paint are pixels at least half
/// opaque.
#[must_use]
pub fn unpainted(layer: &[u8], reference: &[u8], size: [u32; 2], lasso: &[u8]) -> Vec<u8> {
    let count = (size[0] * size[1]) as usize;
    if layer.len() < count * 4 || reference.len() < count * 4 || lasso.len() < count {
        return vec![0; count];
    }
    (0..count)
        .map(|index| {
            let open = layer[index * 4 + 3] < 128 && reference[index * 4 + 3] < 128;
            if open { lasso[index] } else { 0 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn paint_unpainted_area_fills_only_the_gaps() {
        let size = [4u32, 1u32];
        // Painted, a gap, a line on another layer, a gap outside the lasso.
        let layer = [0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let reference = [0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 255, 0, 0, 0, 0];
        let lasso = [255, 255, 255, 0];
        assert_eq!(
            super::unpainted(&layer, &reference, size, &lasso),
            vec![0, 255, 0, 0]
        );
    }

    #[test]
    fn close_and_fill_fills_only_what_lines_close_off() {
        // Two rings drawn on 40 x 20: a closed one at the left, one with a
        // gap at the right; the lasso takes in the whole picture but its
        // border row.
        let size = [40u32, 20u32];
        let mut reference = vec![0u8; 40 * 20 * 4];
        let mut ink = |x: u32, y: u32| reference[((y * 40 + x) * 4 + 3) as usize] = 255;
        for i in 3..15 {
            ink(3, i);
            ink(14, i);
            ink(i, 3);
            ink(i, 14);
            ink(23, i);
            ink(36, i);
            ink(i + 20, 3);
            if i != 8 {
                ink(i + 20, 14);
            }
        }
        let lasso: Vec<u8> = (0..40 * 20)
            .map(|index| {
                let (x, y) = (index % 40, index / 40);
                if x > 0 && y > 0 && x < 39 && y < 19 {
                    255
                } else {
                    0
                }
            })
            .collect();
        let filled = super::enclosed(&reference, size, &lasso);
        let at = |x: usize, y: usize| filled[y * 40 + x];
        assert_eq!(at(8, 8), 255, "inside the closed ring");
        assert_eq!(at(3, 8), 255, "a pixel under its line");
        assert_eq!(at(1, 1), 0, "outside every ring");
        assert_eq!(at(30, 8), 0, "the ring with a gap stays open");
    }

    use super::*;

    #[test]
    fn leftover_pen_follows_the_open_path_and_scales_with_the_tip() {
        let size = [80, 48];
        let at = |x: usize, y: usize| y * 80 + x;
        let mut reference = vec![0; 80 * 48 * 4];
        for (x, y) in [(12, 10), (32, 10), (32, 14), (58, 24), (39, 18)] {
            for row in y - 1..=y + 1 {
                for column in x - 1..=x + 1 {
                    if (column, row) != (x, y) {
                        reference[at(column, row) * 4 + 3] = 255;
                    }
                }
            }
        }
        let settings = AreaSettings::default();
        let tap = leftover_pen(&reference, size, &[[12.0, 10.0]], 1.0, &settings);
        assert_eq!(tap[at(12, 10)], 255);
        assert_eq!(tap.iter().filter(|&&v| v > 0).count(), 1);
        let path = [[12.5, 10.5], [58.5, 10.5], [58.5, 31.5]];
        let thin = leftover_pen(&reference, size, &path, 3.0, &settings);
        assert_eq!(thin[at(32, 10)], 255, "between events");
        assert_eq!(thin[at(58, 24)], 255, "after the bend");
        assert_eq!(thin[at(32, 14)], 0, "outside the tip");
        let wide = leftover_pen(&reference, size, &path, 10.0, &settings);
        assert_eq!(wide[at(32, 14)], 255);
        assert_eq!(wide[at(39, 18)], 0, "no closing line or polygon interior");
        assert_eq!(wide[at(24, 10)], 0, "open space stays clear");
        let open = AreaSettings {
            connected_only: false,
            ..settings
        };
        let wide = leftover_pen(&reference, size, &path, 10.0, &open);
        assert_eq!(wide[at(24, 10)], 255);
        assert_eq!(wide[at(39, 18)], 0);
        assert_eq!(wide[at(31, 10)], 0, "never replace the line");
    }

    #[test]
    fn leftover_pen_checks_the_whole_spot_and_never_spreads_through_a_line() {
        let size = [96, 64];
        let at = |x: usize, y: usize| y * 96 + x;
        let mut reference = vec![0; 96 * 64 * 4];
        for i in 24..=40 {
            for (x, y) in [(i, 24), (i, 40), (24, i), (40, i)] {
                reference[at(x, y) * 4 + 3] = 120;
            }
        }
        let tap = [[32.5, 32.5]];
        let settings = AreaSettings::default();
        let small = leftover_pen(&reference, size, &tap, 8.0, &settings);
        assert!(small.iter().all(|&v| v == 0), "spot larger than pen");
        let faint = AreaSettings {
            tolerance: 0.6,
            ..settings
        };
        let mask = leftover_pen(&reference, size, &tap, 32.0, &faint);
        assert!(mask.iter().all(|&v| v == 0));
        reference[at(32, 24) * 4 + 3] = 0;
        let open = leftover_pen(&reference, size, &tap, 32.0, &settings);
        assert!(open.iter().all(|&v| v == 0), "there is a break");
        let close = AreaSettings {
            gap: 1,
            spread: 3,
            antialias: AntiAlias::Weak,
            ..settings
        };
        let held = leftover_pen(&reference, size, &tap, 32.0, &close);
        assert_eq!(held[at(32, 32)], 255);
        assert_eq!(held[at(23, 32)], 0, "the outside stays clear");
        let darkest = AreaSettings {
            scaling_mode: ScalingMode::ToDarkestPixel,
            ..close
        };
        let mask = leftover_pen(&reference, size, &tap, 32.0, &darkest);
        assert_eq!(&mask[at(23, 32)..=at(25, 32)], &[0, 170, 255]);
        assert_eq!(mask[at(32, 24)], 0, "the flat break is not ink");
        let bad = leftover_pen(&reference, size, &[[f32::NAN, 24.5]], 10.0, &close);
        assert!(bad.iter().all(|&v| v == 0));
        let off = leftover_pen(&reference, size, &[[-1000.0, -1000.0]], 10.0, &close);
        assert!(off.iter().all(|&v| v == 0));
    }

    #[test]
    fn close_and_fill_respects_gap_level_and_keeps_tiny_closed_details() {
        let size = [48, 32];
        let mut reference = vec![0; 48 * 32 * 4];
        let mut ink = |x: usize, y: usize| reference[(y * 48 + x) * 4 + 3] = 255;
        for i in 5..=25 {
            ink(5, i);
            ink(25, i);
            ink(i, 25);
            if !(13..=17).contains(&i) {
                ink(i, 5);
            }
        }
        for i in 0..3 {
            ink(36 + i, 14);
            ink(36 + i, 16);
            ink(36, i + 14);
            ink(38, i + 14);
        }
        for gap in [0, 1, 2] {
            let settings = AreaSettings {
                gap,
                ..Default::default()
            };
            let mask = enclosed_with(&reference, size, &[255; 48 * 32], &settings);
            assert_eq!(mask[15 * 48 + 15] != 0, gap == 2);
            assert_eq!(mask[15 * 48 + 37], 255, "the one-pixel island survives");
            assert_eq!(mask[15 * 48 + 29], 0, "no spill beyond the ring");
        }
    }

    #[test]
    fn close_and_fill_tolerance_scaling_and_soft_edges_stay_in_the_loop() {
        let size = [32, 32];
        let mut reference = vec![0; 32 * 32 * 4];
        for i in 8..=24 {
            for (x, y) in [(8, i), (24, i), (i, 8), (i, 24)] {
                reference[(y * 32 + x) * 4 + 3] = 80;
            }
        }
        let mut lasso = [255; 32 * 32];
        for row in lasso.as_chunks_mut::<32>().0 {
            row[..4].fill(0);
            row[4] = 96;
        }
        let paint = |s: &AreaSettings| {
            enclosed_with(&reference, size, &lasso, s)[16 * 32..17 * 32].to_vec()
        };
        let mut s = AreaSettings {
            tolerance: 0.5,
            ..Default::default()
        };
        assert_eq!(paint(&s)[16], 0, "ignore the faint boundary");
        s.tolerance = 0.1;
        assert_eq!(&paint(&s)[7..10], &[0, 255, 255]);
        s.spread = -2;
        assert_eq!(&paint(&s)[9..11], &[0, 255]);
        s.spread = 2;
        assert_eq!(&paint(&s)[5..7], &[0, 255]);
        s.antialias = AntiAlias::Weak;
        let soft = paint(&s);
        assert!(soft[5] > 0 && soft[6] < 255 && soft[16] == 255);
        s.spread = 8;
        assert_eq!(&paint(&s)[3..6], &[0, 96, 255]);
        s.connected_only = false;
        assert_eq!(paint(&s)[8], 0, "open fill preserves reference ink");
    }

    #[test]
    fn close_gap_keeps_a_fill_inside_a_broken_line() {
        // A ring of black line with a three pixel break on its right.
        let (width, height) = (40_u32, 40_u32);
        let mut pixels = vec![0_u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let (dx, dy) = (x as f32 - 20.0, y as f32 - 20.0);
                let ring = (dx.hypot(dy) - 12.0).abs() < 1.5;
                let gap = x > 30 && (19..22).contains(&y);
                if ring && !gap {
                    pixels[((y * width + x) * 4) as usize..][..4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        let inside = [20, 20];
        let leaked = flood(&pixels, [width, height], inside, 0.1);
        assert_eq!(
            leaked[(2 * width + 2) as usize],
            255,
            "without close gap it leaks out"
        );
        let held = flood_closing(&pixels, [width, height], inside, 0.1, gap_radius(2), 0);
        for click in [[10, 20], [20, 10], [20, 30], [13, 13], [30, 20]] {
            let near = flood_closing(&pixels, [width, height], click, 0.1, gap_radius(2), 0);
            assert_eq!(near[(click[1] * width + click[0]) as usize], 255);
            assert_eq!(near, held, "same island from {click:?}");
        }
        let outside = flood_closing(&pixels, [width, height], [6, 20], 0.1, gap_radius(2), 0);
        assert_eq!(outside[(2 * width + 2) as usize], 255);
        assert_eq!(outside[(20 * width + 20) as usize], 0);
        assert_eq!(
            held[(2 * width + 2) as usize],
            0,
            "with it the fill stays inside"
        );
        assert_eq!(held[(20 * width + 20) as usize], 255);
        assert_eq!(
            held[(20 * width + 30) as usize],
            255,
            "and reaches the line"
        );
        // Area scaling spreads under the line.
        let spread = flood_closing(&pixels, [width, height], inside, 0.1, gap_radius(2), 2);
        let count = |mask: &[u8]| mask.iter().filter(|value| **value != 0).count();
        assert!(count(&spread) > count(&held));
    }

    /// A 6 by 4 picture split by a black vertical line at x = 2.
    fn walled() -> Vec<u8> {
        let mut pixels = Vec::new();
        for _y in 0..4 {
            for x in 0..6 {
                pixels.extend(if x == 2 { [0, 0, 0, 255] } else { [0, 0, 0, 0] });
            }
        }
        pixels
    }

    #[test]
    fn floods_stop_at_lines_and_tuck_under_them() {
        let pixels = walled();
        let mask = flood(&pixels, [6, 4], [0, 0], 0.0);
        let row: Vec<u8> = mask[..6].to_vec();
        assert_eq!(row, [255, 255, 255, 0, 0, 0], "left side plus one pixel");
        let right = flood(&pixels, [6, 4], [5, 3], 0.0);
        assert_eq!(&right[18..24], &[0, 0, 255, 255, 255, 255]);
        assert!(flood(&pixels, [6, 4], [9, 9], 0.0).iter().all(|v| *v == 0));
        let all = flood(&pixels, [6, 4], [0, 0], 1.0);
        assert!(
            all.iter().all(|v| *v == 255),
            "full tolerance takes everything"
        );
    }

    #[test]
    fn masked_fills_and_gradients_paint_inside() {
        let mut pixels = vec![0_u8; 4 * 4 * 4];
        let mut mask = vec![0_u8; 16];
        mask[5] = 255;
        paint_mask(
            &mut pixels,
            [4, 4],
            [0, 0],
            &mask,
            [4, 4],
            [1.0, 0.0, 0.0],
            1.0,
            false,
        );
        assert_eq!(&pixels[5 * 4..6 * 4], &[255, 0, 0, 255]);
        assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
        let mut ramp = vec![0_u8; 10 * 4];
        gradient(
            &mut ramp,
            [10, 1],
            [0, 0],
            [[0.0, 0.5], [10.0, 0.5]],
            [[0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.0, 0.0]],
            false,
            None,
            false,
        );
        assert!(ramp[3] > ramp[9 * 4 + 3], "fades out to the right");
        assert!(ramp[3] > 200 && ramp[9 * 4 + 3] < 30);
    }

    #[test]
    fn advanced_fill_fills_targets_closed_areas_and_scales() {
        // A 20 by 20 clear layer with a black ring (an open gap of two
        // pixels on its right) around 8 by 8 clear pixels.
        let size = [20_u32, 20];
        let mut layer = vec![0_u8; 20 * 20 * 4];
        for y in 4..16_u32 {
            for x in 4..16_u32 {
                let ring = x == 4 || x == 15 || y == 4 || y == 15;
                let gap = x == 15 && (9..11).contains(&y);
                if ring && !gap {
                    let at = ((y * 20 + x) * 4) as usize;
                    layer[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        let all = vec![255_u8; 400];
        let at = |x: u32, y: u32| (y * 20 + x) as usize;
        let mut area = AdvancedArea {
            anti_alias: false,
            ..AdvancedArea::default()
        };
        // All: everything in the selection.
        assert!(
            advanced_mask(&layer, size, &all, &area)
                .iter()
                .all(|c| *c == 255)
        );
        // Only black: just the ring.
        area.target = Target::Black;
        let ring = advanced_mask(&layer, size, &all, &area);
        assert_eq!(ring[at(4, 4)], 255);
        assert_eq!(ring[at(8, 8)], 0);
        // Closed areas of clear: the gap lets it out, until Close gap holds it.
        area.target = Target::Transparent;
        area.closed = true;
        let leaking = advanced_mask(&layer, size, &all, &area);
        assert_eq!(leaking[at(8, 8)], 0, "the ring is open");
        area.gap = 2;
        let held = advanced_mask(&layer, size, &all, &area);
        assert_eq!(held[at(8, 8)], 255, "the gap is closed");
        assert_eq!(held[at(1, 1)], 0, "outside stays empty");
        // Area scaling grows it under the ring, not past the selection.
        area.scaling = 1;
        let grown = advanced_mask(&layer, size, &all, &area);
        assert_eq!(grown[at(4, 8)], 255);
        let mut half = vec![255_u8; 400];
        for y in 0..20 {
            for x in 10..20 {
                half[at(x, y)] = 0;
            }
        }
        area = AdvancedArea {
            anti_alias: false,
            ..AdvancedArea::default()
        };
        let left = advanced_mask(&layer, size, &half, &area);
        assert_eq!(left[at(2, 2)], 255);
        assert_eq!(left[at(12, 2)], 0, "only the selection");
    }

    /// A clear 40 by 40 picture with a black square outline, 2 pixels
    /// thick, from 10 to 29, and a separate clear area beyond it.
    fn boxed() -> (Vec<u8>, [u32; 2]) {
        let (width, height) = (40_u32, 40_u32);
        let mut pixels = vec![0_u8; (width * height * 4) as usize];
        for y in 10..30 {
            for x in 10..30 {
                let edge = !(12..28).contains(&x) || !(12..28).contains(&y);
                if edge {
                    let at = ((y * width + x) * 4) as usize;
                    pixels[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
                }
            }
        }
        (pixels, [width, height])
    }

    fn count(mask: &[u8]) -> usize {
        mask.iter().filter(|value| **value != 0).count()
    }

    #[test]
    fn narrow_tips_survive_a_gap_elsewhere_in_the_outline() {
        // A room with a one-pixel break at the top, tapering to a long
        // point at the right. The last wall is only one pixel thick.
        let size = [35, 25];
        let at = |x: usize, y: usize| y * 35 + x;
        let mut pixels = vec![0; 35 * 25 * 4];
        for y in 4_usize..=20 {
            for x in 5..=29 {
                let open = ((6..=15).contains(&x) && (6..=18).contains(&y))
                    || ((16..=20).contains(&x) && y.abs_diff(12) <= 1)
                    || ((21..=28).contains(&x) && y == 12)
                    || (x == 10 && y < 6);
                if !open {
                    pixels[at(x, y) * 4 + 3] = 255;
                }
            }
        }
        let mut settings = AreaSettings {
            gap: 1,
            ..Default::default()
        };
        let plain = area(&pixels, size, [10, 12], &settings);
        assert_eq!(plain[at(28, 12)], 0);
        settings.fill_narrow = true;
        let tip = area(&pixels, size, [10, 12], &settings);
        assert_eq!(tip[at(28, 12)], 255);
        assert_eq!(tip[at(10, 1)], 0);
        assert_eq!(area(&pixels, size, [28, 12], &settings), tip);
        settings.spread = 8;
        settings.scaling_mode = ScalingMode::ToDarkestPixel;
        for mask in [
            area(&pixels, size, [10, 12], &settings),
            enclosed_with(&pixels, size, &[255; 35 * 25], &settings),
        ] {
            assert_eq!(&mask[at(27, 12)..=at(30, 12)], &[255, 255, 255, 0]);
            assert_eq!(mask[at(10, 4)], 0, "no growth through the break");
        }
    }

    #[test]
    fn a_narrow_passage_to_another_room_or_the_canvas_edge_stays_closed() {
        let size = [33, 15];
        let at = |x: usize, y: usize| y * 33 + x;
        let settings = AreaSettings {
            gap: 1,
            fill_narrow: true,
            ..Default::default()
        };
        for edge in [false, true] {
            let mut pixels = [0, 0, 0, 255].repeat(33 * 15);
            for y in 3..=11 {
                for x in 3..33 {
                    if x <= 11 || (!edge && (21..=29).contains(&x)) || (y == 7 && (edge || x <= 21))
                    {
                        pixels[at(x, y) * 4 + 3] = 0;
                    }
                }
            }
            let mask = area(&pixels, size, [6, 7], &settings);
            assert_eq!(mask[at(6, 7)], 255);
            assert_eq!(mask[at(16, 7)], 0);
            assert_eq!(mask[at(25, 7)], 0);
            assert_eq!(count(&area(&pixels, size, [16, 7], &settings)), 0);
        }
    }

    #[test]
    fn round_scaling_uses_a_disk_for_growth_and_shrinkage() {
        let (pixels, size) = boxed();
        let take = |seed, spread, scaling_mode| {
            area(
                &pixels,
                size,
                seed,
                &AreaSettings {
                    spread,
                    scaling_mode,
                    ..Default::default()
                },
            )
        };
        let square = take([20, 20], 2, ScalingMode::Rectangle);
        let round = take([20, 20], 2, ScalingMode::Round);
        assert_eq!(square[9 * 40 + 9], 255);
        assert_eq!(round[9 * 40 + 9], 0);
        assert_eq!(round[10 * 40 + 10], 255);
        assert_eq!(round[9 * 40 + 12], 255);
        let square = take([0, 0], -2, ScalingMode::Rectangle);
        let round = take([0, 0], -2, ScalingMode::Round);
        assert_eq!(square[9 * 40 + 9], 0);
        assert_eq!(round[9 * 40 + 9], 255);
        assert_eq!(round[9 * 40 + 11], 0);
    }

    #[test]
    fn darkest_pixel_stops_at_the_first_ink_peak_even_with_soft_edges() {
        let alpha = [0, 0, 64, 128, 220, 90, 0, 255].map(|a| [255, 255, 255, a]);
        let gray = [255, 255, 208, 80, 0, 125, 255, 0].map(|v| [v, v, v, 255]);
        for pixels in [alpha, gray] {
            let mut settings = AreaSettings {
                spread: 1,
                scaling_mode: ScalingMode::ToDarkestPixel,
                ..Default::default()
            };
            let take = |s: &AreaSettings| area(pixels.as_flattened(), [8, 1], [0, 0], s);
            assert_eq!(take(&settings), [255, 255, 255, 255, 0, 0, 0, 0]);
            settings.spread = 12;
            assert_eq!(take(&settings), [255, 255, 255, 255, 255, 0, 0, 0]);
            settings.antialias = AntiAlias::Weak;
            assert_eq!(take(&settings), [255, 255, 255, 255, 170, 0, 0, 0]);
        }
    }

    #[test]
    fn a_soft_narrow_fill_cannot_cross_a_diagonal_hairline() {
        let mut pixels = [0; 7 * 7 * 4];
        for x in 0..7 {
            pixels[((6 - x) * 7 + x) * 4 + 3] = 255;
        }
        let settings = AreaSettings {
            gap: 1,
            fill_narrow: true,
            antialias: AntiAlias::Weak,
            ..Default::default()
        };
        let mask = area(&pixels, [7, 7], [0, 0], &settings);
        assert_eq!(mask[2 * 7 + 2], 255);
        assert_eq!(mask[3 * 7 + 3], 170);
        assert_eq!(mask[3 * 7 + 4], 0);
    }

    #[test]
    fn area_scaling_spreads_under_lines_or_keeps_back_from_them() {
        let (pixels, size) = boxed();
        let at = |x: u32, y: u32| (y * size[0] + x) as usize;
        let take = |spread: i32| {
            area(
                &pixels,
                size,
                [20, 20],
                &AreaSettings {
                    spread,
                    ..AreaSettings::default()
                },
            )
        };
        let plain = take(0);
        // The inside is 16 by 16; the plain fill tucks one pixel under.
        assert_eq!(count(&plain), 18 * 18);
        assert_eq!(plain[at(11, 20)], 255, "one under the line");
        let wide = take(1);
        assert_eq!(count(&wide), 20 * 20);
        let narrow = take(-2);
        assert_eq!(count(&narrow), 14 * 14);
        assert_eq!(narrow[at(12, 20)], 0, "kept back from the line");
        assert_eq!(narrow[at(13, 20)], 255);
        // Close gap with a negative spread still holds inside.
        let held = area(
            &pixels,
            size,
            [20, 20],
            &AreaSettings {
                gap: 1,
                spread: -1,
                ..AreaSettings::default()
            },
        );
        // Restoration reaches the square corners before area scaling.
        assert_eq!(count(&held), 16 * 16);
        assert_eq!(held[at(11, 20)], 0);
        assert_eq!(held[at(12, 20)], 255);
    }

    #[test]
    fn connected_only_off_takes_every_like_pixel() {
        let (pixels, size) = boxed();
        let joined = area(&pixels, size, [20, 20], &AreaSettings::default());
        let every = area(
            &pixels,
            size,
            [20, 20],
            &AreaSettings {
                connected_only: false,
                ..AreaSettings::default()
            },
        );
        // Off, the clear outside counts as well; only the lines stay out.
        assert!(count(&every) > count(&joined));
        assert_eq!(count(&every), 40 * 40, "tucked under every line");
    }

    #[test]
    fn anti_aliasing_softens_the_edge_only() {
        let (pixels, size) = boxed();
        let hard = area(&pixels, size, [20, 20], &AreaSettings::default());
        assert!(hard.iter().all(|value| *value == 0 || *value == 255));
        for (level, width) in [
            (AntiAlias::Weak, 1),
            (AntiAlias::Medium, 2),
            (AntiAlias::Strong, 3),
        ] {
            let soft = area(
                &pixels,
                size,
                [20, 20],
                &AreaSettings {
                    antialias: level,
                    ..AreaSettings::default()
                },
            );
            let partial = soft
                .iter()
                .filter(|value| (1..255).contains(*value))
                .count();
            assert!(partial > 0, "{level:?}");
            // The middle stays whole and far outside stays clear.
            assert_eq!(soft[(20 * size[0] + 20) as usize], 255);
            assert_eq!(soft[(2 * size[0] + 2) as usize], 0);
            let reach = soft.iter().filter(|value| **value != 0).count();
            assert!(reach <= (18 + 2 * width) * (18 + 2 * width), "{level:?}");
        }
    }

    #[test]
    fn close_gap_works_for_auto_select_as_for_fill() {
        // A ring with a gap: without Close gap the area leaks out.
        let (mut pixels, size) = boxed();
        for y in 19..21 {
            for x in 10..12 {
                let at = ((y * size[0] + x) * 4) as usize;
                pixels[at..at + 4].copy_from_slice(&[0, 0, 0, 0]);
            }
        }
        let leak = area(&pixels, size, [20, 20], &AreaSettings::default());
        assert!(count(&leak) > 1000);
        // Auto Select takes its area with the same settings as Fill.
        let settings = AreaSettings {
            tolerance: 0.1,
            gap: 2,
            ..AreaSettings::default()
        };
        let held = area(&pixels, size, [20, 20], &settings);
        assert!(count(&held) < 20 * 20, "{}", count(&held));
        for click in [[12, 12], [27, 12], [12, 27], [27, 27], [12, 19], [12, 20]] {
            assert_eq!(area(&pixels, size, click, &settings), held, "{click:?}");
            assert_eq!(held[(click[1] * size[0] + click[0]) as usize], 255);
        }
        assert_eq!(held[20 * 40 + 3], 0);
    }

    #[test]
    fn close_gap_chooses_the_clicked_side_without_a_directional_bias() {
        let mut pixels = vec![0; 33 * 33 * 4];
        for y in 0..33 {
            if !(15..=17).contains(&y) {
                pixels[(y * 33 + 16) * 4 + 3] = 255;
            }
        }
        let fill = |x| flood_closing(&pixels, [33, 33], [x, 16], 0., gap_radius(2), 0);
        let left = fill(15);
        let right = fill(17);
        assert_eq!(left[16 * 33 + 3], 255);
        assert_eq!(left[16 * 33 + 29], 0);
        assert_eq!(fill(6), left);
        assert_eq!(fill(26), right);
        for (a, b) in left
            .as_chunks::<33>()
            .0
            .iter()
            .zip(right.as_chunks::<33>().0)
        {
            assert!(a.iter().eq(b.iter().rev()));
        }
        assert_eq!(count(&fill(16)), 0, "the slit belongs to neither side");
        // Seal both halves inside a frame. Neither reaches the canvas
        // boundary, so only the equal-distance tie protects the slit.
        for i in 0..33 {
            for (x, y) in [(0, i), (32, i), (i, 0), (i, 32)] {
                pixels[(y * 33 + x) * 4 + 3] = 255;
            }
        }
        let between = flood_closing(&pixels, [33, 33], [16, 16], 0., gap_radius(2), 0);
        assert_eq!(count(&between), 0);
    }

    #[test]
    fn close_gap_preserves_tiny_closed_pockets_but_never_snaps_them_to_the_background() {
        let size = [32, 24];
        let mut pixels = vec![0; 32 * 24 * 4];
        for y in 6..=12 {
            for x in 9..=13 {
                if x == 9 || x == 13 || y == 6 || y == 12 {
                    pixels[(y * 32 + x) * 4 + 3] = 255;
                }
            }
        }
        let fill = |image: &[u8], x| flood_closing(image, size, [x, 9], 0., gap_radius(2), 0);
        let closed = fill(&pixels, 12);
        assert_eq!(closed, flood(&pixels, size, [12, 9], 0.));
        assert_eq!(count(&closed), 5 * 7);
        pixels[(9 * 32 + 13) * 4 + 3] = 0;
        assert_eq!(flood(&pixels, size, [12, 9], 0.)[0], 255);
        for x in 10..=13 {
            assert_eq!(count(&fill(&pixels, x)), 0, "no safe center at {x}");
        }
        let outside = fill(&pixels, 14);
        assert_eq!(outside[9 * 32 + 28], 255);
        assert_eq!(outside[9 * 32 + 10], 0);
    }

    #[test]
    fn close_gap_tests_color_tolerance_against_the_click_instead_of_the_center() {
        let mut pixels = [43_u8, 71, 109, 255].repeat(33 * 33);
        let mut set = |x: usize, y: usize, rgb: [u8; 3]| {
            pixels[(y * 33 + x) * 4..][..3].copy_from_slice(&rgb);
        };
        for y in 0..33 {
            if !(15..=17).contains(&y) {
                set(16, y, [0; 3]);
            }
        }
        // The swatch would match the nearest core, but misses the click
        // by six levels. The surrounding color differs by only one.
        for y in 13..=19 {
            for x in 2..=6 {
                set(x, y, [38, 66, 104]);
            }
        }
        set(15, 16, [44, 72, 110]);
        let mask = flood_closing(&pixels, [33, 33], [15, 16], 5. / 255., gap_radius(2), 0);
        assert_eq!(mask[16 * 33 + 10], 255);
        assert_eq!(mask[16 * 33 + 4], 0);
        assert_eq!(mask[16 * 33 + 27], 0);
    }

    /// Five layers: a plain one, a draft, a text layer, paper, a locked
    /// one, a reference layer, and two in a folder.
    fn stack() -> (Vec<ReferLayer>, [EntityId; 9]) {
        let ids: [EntityId; 9] = std::array::from_fn(|_| EntityId::new());
        let layer = |index: usize| ReferLayer {
            id: ids[index],
            draft: false,
            text: false,
            paper: false,
            locked: false,
            reference: false,
            folder: false,
            around: Vec::new(),
        };
        let layers = vec![
            ReferLayer {
                paper: true,
                ..layer(0)
            },
            layer(1),
            ReferLayer {
                draft: true,
                ..layer(2)
            },
            ReferLayer {
                text: true,
                ..layer(3)
            },
            ReferLayer {
                locked: true,
                ..layer(4)
            },
            ReferLayer {
                reference: true,
                ..layer(5)
            },
            ReferLayer {
                folder: true,
                ..layer(6)
            },
            ReferLayer {
                around: vec![ids[6]],
                ..layer(7)
            },
            ReferLayer {
                around: vec![ids[6]],
                ..layer(8)
            },
        ];
        (layers, ids)
    }

    #[test]
    fn refer_modes_pick_their_layers() {
        let (layers, ids) = stack();
        let none = Exclude {
            drafts: false,
            text: false,
            paper: false,
            locked: false,
            editing: false,
        };
        let take = |editing: usize, picked: &[EntityId], refer: Refer, exclude: Exclude| {
            referred(&layers, Some(ids[editing]), picked, refer, exclude)
        };
        assert_eq!(take(1, &[], Refer::Editing, none), [ids[1]]);
        let all: Vec<EntityId> = ids.iter().copied().filter(|id| *id != ids[6]).collect();
        assert_eq!(
            take(1, &[], Refer::All, none),
            all,
            "a folder is not a layer"
        );
        assert_eq!(take(1, &[ids[5]], Refer::Selected, none), [ids[1], ids[5]]);
        assert_eq!(take(7, &[], Refer::Folder, none), [ids[7], ids[8]]);
        assert_eq!(
            take(1, &[], Refer::Folder, none),
            [ids[0], ids[1], ids[2], ids[3], ids[4], ids[5]],
            "outside folders: the layers outside folders"
        );
        assert_eq!(take(1, &[], Refer::Reference, none), [ids[5]]);
        // A reference folder: the layers in it count as reference layers.
        let mut folders = layers.clone();
        folders[6].reference = true;
        assert_eq!(
            referred(&folders, Some(ids[1]), &[], Refer::Reference, none),
            [ids[5], ids[7], ids[8]]
        );
        // The exclusions, one at a time and all together.
        let leave = |exclude: Exclude| take(1, &[], Refer::All, exclude);
        assert!(
            !leave(Exclude {
                drafts: true,
                ..none
            })
            .contains(&ids[2])
        );
        assert!(!leave(Exclude { text: true, ..none }).contains(&ids[3]));
        assert!(
            !leave(Exclude {
                paper: true,
                ..none
            })
            .contains(&ids[0])
        );
        assert!(
            !leave(Exclude {
                locked: true,
                ..none
            })
            .contains(&ids[4])
        );
        let every = Exclude {
            drafts: true,
            text: true,
            paper: true,
            locked: true,
            editing: false,
        };
        assert_eq!(leave(every), [ids[1], ids[5], ids[7], ids[8]]);
        // Leaving out the editing layer looks only at the others.
        assert!(
            !leave(Exclude {
                editing: true,
                ..none
            })
            .contains(&ids[1])
        );
        // The editing layer alone ignores the exclusions.
        assert_eq!(take(2, &[], Refer::Editing, every), [ids[2]]);
        // Choices round-trip by name.
        for refer in Refer::ALL {
            assert_eq!(Refer::from_id(refer.id()), Some(refer));
        }
    }

    #[test]
    fn a_fill_looks_at_the_layers_it_refers_to_in_a_real_picture() {
        use sue_core::ReversibleTransaction;
        use sue_core::txn::SetProperty;
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&doc::NewPicture {
            name: "Test".to_owned(),
            width: 8,
            height: 4,
            dpi: 72.0,
            paper: Some(sue_core::Color::srgb8(255, 255, 255)),
            timelapse: false,
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let first = doc::layers(&arena, picture).last().unwrap().id;
        let (mut spawn, second) =
            doc::add_raster_layer(&arena, picture, Some(first), "Lines".to_owned(), None).unwrap();
        spawn.apply(&mut arena).unwrap();
        SetProperty::new(second, doc::REFERENCE, true)
            .apply(&mut arena)
            .unwrap();
        // A line down the whole picture at `x`.
        let paint = |arena: &mut Arena, layer: EntityId, x: u32| {
            let raster = doc::raster_mut(arena, layer).unwrap();
            for y in 0..4 {
                let at = (y * raster.width() + x) as usize * 4;
                raster.bytes_mut().unwrap()[at..at + 4].copy_from_slice(&[0, 0, 0, 255]);
            }
        };
        paint(&mut arena, first, 1);
        paint(&mut arena, second, 5);
        let dark = |pixels: &[u8], x: u32| pixels[((8 + x) * 4 + 3) as usize] == 255;
        let look = |refer: Refer, exclude: Exclude| {
            reference(&arena, picture, [8, 4], Some(first), &[], refer, exclude).unwrap()
        };
        let editing = look(Refer::Editing, Exclude::default());
        assert!(dark(&editing, 1) && !dark(&editing, 5));
        let all = look(Refer::All, Exclude::default());
        assert!(dark(&all, 1) && dark(&all, 5));
        assert_eq!(all[3], 0, "paper left out by default");
        let lines = look(Refer::Reference, Exclude::default());
        assert!(!dark(&lines, 1) && dark(&lines, 5));
        let with_paper = look(
            Refer::All,
            Exclude {
                paper: false,
                ..Exclude::default()
            },
        );
        assert_eq!(&with_paper[..4], &[255, 255, 255, 255]);
        // A fill from a clear point of the reference stops at its line.
        let mask = area(&lines, [8, 4], [0, 1], &AreaSettings::default());
        assert_eq!(mask[(8 + 5) as usize], 255, "tucked under the line");
        assert_eq!(mask[(8 + 6) as usize], 0, "not past it");
    }
}

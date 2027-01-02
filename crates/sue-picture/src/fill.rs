//! Area fills: the paint bucket's flood fill, masked fills and gradients.
//! They work on a copy of a layer's pixels (straight RGBA8); the studio
//! turns the change into one undo step with [`crate::doc::rewrite`].
//!
//! Which pixels a Fill or Auto Select looks at is [`reference`]'s work
//! ([`Refer`], [`Exclude`]); which of them it takes is [`area`]'s
//! ([`AreaSettings`]).

use sue_core::{Arena, EntityId};

use crate::brush::AntiAlias;
use crate::composite::{self, FrameView};
use crate::depth::Depth;
use crate::doc;
use crate::select::Selection;

mod closed;
mod flood;
mod look;
mod part;
#[cfg(test)]
mod plain;
mod scale;

pub use closed::{enclosed_area, swept, unpainted_area};
pub use flood::{area, closed_area, enclosed_by};
pub use look::Look;
pub use part::{advanced_area, drawn_in, kept};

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
    let (view, options) = look::shown(arena, picture, editing, picked, refer, exclude, frame);
    Some(composite::render_view(
        arena,
        picture,
        [0, 0, size[0], size[1]],
        options,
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

/// How Area scaling moves the edge of an area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScalingMode {
    /// By a square: corners stay corners.
    #[default]
    Rectangle,
    /// By a disc: corners come out round.
    Round,
    /// Up the ink round the area to its darkest pixel, and no further.
    /// Drawn back, it is as [`Self::Rectangle`].
    ToDarkest,
}

impl ScalingMode {
    /// Every mode, in Tool Property's order.
    pub const ALL: [Self; 3] = [Self::Rectangle, Self::Round, Self::ToDarkest];

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Rectangle => tr!("rectangle"),
            Self::Round => tr!("round"),
            Self::ToDarkest => tr!("to-darkest-pixel"),
        }
    }
}

/// How a Fill or Auto Select takes its area from what it looks at.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "one switch each, as shown")]
pub struct AreaSettings {
    /// How different a color may be and still count, 0 to 1.
    pub tolerance: f32,
    /// Close gap level, 0 (none) to 4 ([`gap_radius`]).
    pub gap: u32,
    /// The closed corners Close gap would leave out fill too.
    pub fill_narrow: bool,
    /// Area scaling in pixels: above nothing it spreads under the lines,
    /// below nothing it keeps back from them.
    pub spread: i32,
    /// How it spreads.
    pub scaling: ScalingMode,
    /// Up to the darkest pixel, but not onto it: it has to stay seen.
    pub spares_crest: bool,
    /// Only pixels joined to the one clicked (Apply to connected pixels
    /// only); off, every like pixel of the picture.
    pub connected_only: bool,
    /// Just these pixels, none of the lines around them: nothing is
    /// tucked under those.
    pub exact: bool,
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
            scaling: ScalingMode::default(),
            spares_crest: false,
            connected_only: true,
            exact: false,
            antialias: AntiAlias::None,
        }
    }
}

impl AreaSettings {
    /// Whether the area climbs the ink round it.
    #[must_use]
    pub fn follows_ink(&self) -> bool {
        self.spread > 0 && self.scaling == ScalingMode::ToDarkest
    }

    /// Whether the pixel tucked under the lines has to stop at them: in a
    /// narrow corner it could come out on the other side of a hairline.
    fn stops_at_lines(&self) -> bool {
        self.fill_narrow && self.gap > 0 && self.connected_only && self.spread == 0
    }
}

/// Over how many pixels [`antialias`] softens an edge.
#[must_use]
pub const fn softens(level: AntiAlias) -> u32 {
    match level {
        AntiAlias::None => 0,
        AntiAlias::Weak => 1,
        AntiAlias::Medium => 2,
        AntiAlias::Strong => 3,
    }
}

/// `mask` with its edge softened: not at all for [`AntiAlias::None`],
/// then over one, two or three pixels.
#[must_use]
pub fn antialias(mask: &[u8], width: u32, height: u32, level: AntiAlias) -> Vec<u8> {
    let passes = softens(level);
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

/// The coverage of a `hard` area with its edge softened as `settings`
/// say. One that follows the ink is not softened past it, which would
/// show behind a hairline.
fn softened(hard: Vec<bool>, [width, height]: [u32; 2], settings: &AreaSettings) -> Vec<u8> {
    let whole = flood::selected_by(hard);
    if settings.antialias == AntiAlias::None {
        return whole;
    }
    let mut out = antialias(&whole, width, height, settings.antialias);
    if settings.follows_ink() {
        for (value, whole) in out.iter_mut().zip(whole) {
            *value = (*value).min(whole);
        }
    }
    out
}

/// Runs `lay` on each pixel of a layer of `layer_size` at `offset` in a
/// picture of `picture_size` that `mask` (one byte per picture pixel)
/// covers, told how much of it, 0 to 1.
fn covered_pixels<S: Depth>(
    pixels: &mut [S],
    layer_size: [u32; 2],
    offset: [i64; 2],
    mask: &[u8],
    picture_size: [u32; 2],
    lay: impl Fn(f32, &mut [S; 4]) + Sync,
) {
    let (width, across) = (layer_size[0] as usize, i64::from(picture_size[0]));
    if width == 0 {
        return;
    }
    // The columns of the layer that lie on the picture.
    let first = (-offset[0]).clamp(0, width as i64);
    let last = (across - offset[0]).clamp(first, width as i64);
    let (first, last) = (first as usize, last as usize);
    let band = (1_usize << 16).div_ceil(width);
    let rows = |index: usize, rows: &mut [S]| {
        for (y, row) in (index * band..).zip(rows.chunks_mut(width * 4)) {
            let py = y as i64 + offset[1];
            if first == last || py < 0 || py >= i64::from(picture_size[1]) {
                continue;
            }
            let from = (py * across + first as i64 + offset[0]) as usize;
            let mask = &mask[from..from + last - first];
            let pixels = row[first * 4..last * 4].as_chunks_mut::<4>().0;
            for (pixel, cover) in pixels.iter_mut().zip(mask).filter(|(_, cover)| **cover > 0) {
                lay(f32::from(*cover) / 255.0, pixel);
            }
        }
    };
    if pixels.len() < 1 << 20 {
        for (index, part) in pixels.chunks_mut(band * width * 4).enumerate() {
            rows(index, part);
        }
    } else {
        sue_core::pixels::in_bands(pixels, band * width * 4, rows);
    }
}

/// Lays `color` (sRGB 0 to 1) at `opacity` over the layer pixels covered by
/// `mask` (one byte per picture pixel). The layer is `layer_size` and sits
/// at `offset` in a picture of `picture_size`. `alpha_lock` keeps alpha.
#[allow(clippy::too_many_arguments, reason = "a fill names its whole setting")]
pub fn paint_mask<S: Depth>(
    pixels: &mut [S],
    layer_size: [u32; 2],
    offset: [i64; 2],
    mask: &[u8],
    picture_size: [u32; 2],
    color: [f32; 3],
    opacity: f32,
    alpha_lock: bool,
) {
    // Where it covers a pixel whole, nothing of the old one is left.
    let [r, g, b] = color;
    let whole = (opacity >= 1.0 && !alpha_lock).then(|| crate::doc::samples_of([r, g, b, 1.0]));
    covered_pixels(
        pixels,
        layer_size,
        offset,
        mask,
        picture_size,
        |cover, pixel| {
            if let Some(whole) = whole.filter(|_| cover >= 1.0) {
                *pixel = whole;
                return;
            }
            let old = crate::doc::unit_of(pixel);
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
            pixel.copy_from_slice(&crate::doc::samples_of(out));
        },
    );
}

/// Lays `color` (sRGB 0 to 1) at `opacity` behind what the `size` pixels
/// hold, as far as `mask`, one byte for each, covers them: it shows where
/// they are clear or soft.
pub fn paint_behind<S: Depth>(
    pixels: &mut [S],
    size: [u32; 2],
    mask: &[u8],
    color: [f32; 3],
    opacity: f32,
) {
    let [r, g, b] = color;
    covered_pixels(pixels, size, [0, 0], mask, size, |cover, pixel| {
        let old = crate::doc::unit_of(pixel);
        if old[3] >= 1.0 {
            return;
        }
        let under = [r, g, b, cover * opacity];
        let out = if old[3] <= 0.0 {
            under
        } else {
            sue_model::BlendMode::Normal.composite(under, old)
        };
        pixel.copy_from_slice(&crate::doc::samples_of(out));
    });
}

/// Takes away as much of each pixel's alpha as `mask`, one byte for each
/// of the `size` pixels, covers it.
pub fn clear_mask<S: Depth>(pixels: &mut [S], size: [u32; 2], mask: &[u8]) {
    covered_pixels(pixels, size, [0, 0], mask, size, |cover, pixel| {
        pixel[3] = S::round(pixel[3].level() * (1.0 - cover));
    });
}

/// A linear (or radial) gradient from `from` to `to` (picture pixels),
/// `start` to `end` (straight RGBA 0 to 1), laid over the layer's pixels
/// inside `selection` (or everywhere).
#[allow(
    clippy::too_many_arguments,
    reason = "a gradient names its whole setting"
)]
pub fn gradient<S: Depth>(
    pixels: &mut [S],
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
pub fn paint_blended<S: Depth>(
    pixels: &mut [S],
    layer_size: [u32; 2],
    offset: [i64; 2],
    mask: &[u8],
    picture_size: [u32; 2],
    color: Option<[f32; 3]>,
    opacity: f32,
    blend: sue_model::BlendMode,
    alpha_lock: bool,
) {
    covered_pixels(
        pixels,
        layer_size,
        offset,
        mask,
        picture_size,
        |cover, pixel| {
            let old = crate::doc::unit_of(pixel);
            let amount = cover * opacity;
            let mut out = match color {
                None => [old[0], old[1], old[2], old[3] * (1.0 - amount)],
                Some([r, g, b]) => blend.composite(old, [r, g, b, amount]),
            };
            if alpha_lock {
                out[3] = old[3];
            }
            pixel.copy_from_slice(&crate::doc::samples_of(out));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`super::area`] of ready pixels, one coverage byte a pixel.
    fn area(pixels: &[u8], size: [u32; 2], seed: [u32; 2], settings: &AreaSettings) -> Vec<u8> {
        let look = Look::pixels(pixels.to_vec(), size).unwrap();
        let area = super::area(&look, seed, settings, &|| false).unwrap();
        area.mask()
    }

    /// A plain fill.
    fn flood(pixels: &[u8], size: [u32; 2], seed: [u32; 2], tolerance: f32) -> Vec<u8> {
        flood_closing(pixels, size, seed, tolerance, 0, 0)
    }

    /// A fill with Close gap at a level and Area scaling.
    fn flood_closing(
        pixels: &[u8],
        size: [u32; 2],
        seed: [u32; 2],
        tolerance: f32,
        gap: u32,
        spread: i32,
    ) -> Vec<u8> {
        let settings = AreaSettings {
            tolerance,
            gap,
            spread,
            ..AreaSettings::default()
        };
        area(pixels, size, seed, &settings)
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
        let held = flood_closing(&pixels, [width, height], inside, 0.1, 2, 0);
        for click in [[10, 20], [20, 10], [20, 30], [13, 13], [30, 20]] {
            let near = flood_closing(&pixels, [width, height], click, 0.1, 2, 0);
            assert_eq!(near[(click[1] * width + click[0]) as usize], 255);
            assert_eq!(near, held, "same island from {click:?}");
        }
        let outside = flood_closing(&pixels, [width, height], [6, 20], 0.1, 2, 0);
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
        let spread = flood_closing(&pixels, [width, height], inside, 0.1, 2, 2);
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
        settings.scaling = ScalingMode::ToDarkest;
        let look = Look::pixels(pixels.clone(), size).unwrap();
        let all = Selection::all(size[0], size[1]);
        let closed = enclosed_area(&look, &all, &settings, &|| false).unwrap();
        for mask in [area(&pixels, size, [10, 12], &settings), closed.mask()] {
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
        let take = |seed, spread, scaling| {
            area(
                &pixels,
                size,
                seed,
                &AreaSettings {
                    spread,
                    scaling,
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
                scaling: ScalingMode::ToDarkest,
                ..Default::default()
            };
            let take = |s: &AreaSettings| area(pixels.as_flattened(), [8, 1], [0, 0], s);
            assert_eq!(take(&settings), [255, 255, 255, 255, 0, 0, 0, 0]);
            settings.spread = 12;
            assert_eq!(take(&settings), [255, 255, 255, 255, 255, 0, 0, 0]);
            settings.antialias = AntiAlias::Weak;
            assert_eq!(take(&settings), [255, 255, 255, 255, 170, 0, 0, 0]);
            // Where the crest has to be seen, it ends before it.
            settings.antialias = AntiAlias::None;
            settings.spares_crest = true;
            assert_eq!(take(&settings), [255, 255, 255, 255, 0, 0, 0, 0]);
        }
    }

    #[test]
    fn a_climb_from_two_sides_leaves_no_speck_but_a_dot_of_ink() {
        // Faint ink with a fainter pair of pixels in it, and a dark dot.
        let alpha = |x: usize, y: usize| match (x, y) {
            (4..=5, 4) => 60,
            (10, 4) => 255,
            (3..=6, 3..=5) | (9..=11, 3..=5) => 120,
            _ => 0,
        };
        let pixels: Vec<u8> = (0..14 * 9)
            .flat_map(|i| [0, 0, 0, alpha(i % 14, i / 14)])
            .collect();
        let mut settings = AreaSettings {
            tolerance: 0.1,
            spread: 3,
            scaling: ScalingMode::ToDarkest,
            exact: true,
            ..Default::default()
        };
        let mask = area(&pixels, [14, 9], [0, 0], &settings);
        assert!(mask.iter().all(|value| *value == 255), "{mask:?}");
        settings.spares_crest = true;
        let mask = area(&pixels, [14, 9], [0, 0], &settings);
        assert_eq!(mask[4 * 14 + 10], 0, "the dot of ink stays seen");
    }

    #[test]
    fn a_fill_reaches_under_all_of_a_soft_diagonal_line() {
        // A smooth line from the bottom left to the top right.
        let size = [60, 60];
        let depth = |x: usize, y: usize| (x as f32 * 0.8 + y as f32 * 0.6 - 42.0).abs();
        let pixels: Vec<u8> = (0..60 * 60)
            .map(|i| (4.0 - depth(i % 60, i / 60)).clamp(0.0, 1.0) * 255.0)
            .flat_map(|alpha| [0, 0, 0, alpha as u8])
            .collect();
        let narrow = AreaSettings {
            tolerance: 0.1,
            gap: 1,
            fill_narrow: true,
            ..Default::default()
        };
        let darkest = AreaSettings {
            tolerance: 0.1,
            spread: 6,
            scaling: ScalingMode::ToDarkest,
            ..Default::default()
        };
        for settings in [narrow, darkest] {
            let mask = area(&pixels, size, [5, 5], &settings);
            for (i, taken) in mask.iter().enumerate() {
                let (x, y, alpha) = (i % 60, i / 60, pixels[i * 4 + 3]);
                let near = x as f32 * 0.8 + y as f32 * 0.6 < 42.0;
                if near && alpha < 128 {
                    assert_eq!(*taken, 255, "{x}, {y}: {alpha}");
                } else if !near {
                    assert_eq!(*taken, 0, "{x}, {y}: {alpha}");
                }
            }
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
        assert!(mask[3 * 7 + 3] >= 170, "under the line");
        for (i, value) in mask.iter().enumerate() {
            assert!(i % 7 + i / 7 <= 6 || *value == 0, "past it: {i}");
        }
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
        let fill = |x| flood_closing(&pixels, [33, 33], [x, 16], 0., 2, 0);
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
        let between = flood_closing(&pixels, [33, 33], [16, 16], 0., 2, 0);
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
        let fill = |image: &[u8], x| flood_closing(image, size, [x, 9], 0., 2, 0);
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
        let mask = flood_closing(&pixels, [33, 33], [15, 16], 5. / 255., 2, 0);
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
            deep: false,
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

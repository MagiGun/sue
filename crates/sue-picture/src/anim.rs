//! Animation, as Clip Studio Paint's timeline and animation folders work.
//! A picture's timeline is the shared [`Sequence`] on the picture (the same
//! model a video editor or a DAW edits): its rate is the frame rate, each
//! track of kind [`CELS`] is an animation folder, and each clip is a key
//! that shows one cel (a layer of the picture, by id) from its frame until
//! the next key. A blank key shows nothing. The timeline's length in
//! frames is the picture's [`LENGTH`]. Each animation folder is also a
//! layer folder in the picture's stack holding its cels ([`ANIMATION`],
//! [`TRACK_FOLDER`]).
//!
//! At any frame, the cels no folder shows are hidden; onion skin shows the
//! cels before (blue) and after (green) faintly, as its settings say
//! ([`Onion`]), and the light table shows the layers registered to the cel
//! being drawn ([`LIGHT_TABLE`]).
//!
//! The parts: [`cels`] (folder cels, new cels, names in order),
//! [`motion`] (layer keyframes), [`editing`] (selection, clipboard,
//! clips, insert and delete frames, track labels) and [`setup`] (a track
//! for every layer, named timelines, settings, labels, playback and the
//! output frame). `docs/animation-data.md` describes the data.

pub mod audio;
pub mod between;
pub mod cadence;
pub mod cels;
pub mod color_pins;
pub mod editing;
mod index;
mod layer_drop;
pub use layer_drop::{
    LayerShift, contains_animation_folder, drop_layer_at, drop_layers_at, shift_layer,
    sibling_position,
};
pub mod motion;
pub mod movie;
pub mod setup;
pub mod storyboard;
pub mod tags;

#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod model_tests;

pub use cels::{new_cel, rename_in_layer_order, rename_in_timeline_order};
pub use setup::frame_view;

use std::collections::HashSet;

use sue_core::txn::{Batch, Relate, SetExtension, SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, OrderKey, Rate, Relation, Time, Value};
use sue_model::{Clip, Sequence, Track};

use crate::composite::{FrameView, Skin};
use crate::doc::MEMBER;

/// The kind of track that is an animation folder.
pub const CELS: &str = "sue.paint.cels";
/// A picture's timeline length in frames (`Int`).
pub const LENGTH: &str = "anim.length";
/// Upper bound shared by timeline entry, stored lengths and playback.
pub const MAX_TIMELINE_FRAMES: u32 = 100_000;
/// A key that shows nothing (a clip property).
pub(crate) const BLANK: &str = "anim.blank";
/// The kind of track that plays a window of an audio entity per clip.
pub const AUDIO: &str = "sue.paint.audio";
/// The rate the timeline's sound is mixed at.
pub const MIX_RATE: u32 = 48_000;
/// A picture's onion skin settings ([`Onion::to_text`]).
pub const ONION: &str = "anim.onion";
/// The relation from a cel to a layer on its light table, shown to trace
/// from while the cel is drawn.
pub const LIGHT_TABLE: &str = "sue.paint.light_table";

/// How onion skin shows the cels around the current one: Clip Studio
/// Paint's Onion Skin Settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onion {
    /// How many cels before the current one show.
    pub before: u32,
    /// How many cels after it show.
    pub after: u32,
    /// Color mode: 0 Color (the cels' own), 1 Half color, 2 Monochrome.
    pub mode: u8,
    /// The color of the cels before.
    pub before_color: [u8; 3],
    /// The color of the cels after.
    pub after_color: [u8; 3],
    /// Specify opacity level: the nearest cel's opacity and how much less
    /// each one further shows (0 to 1); `None` shows them fully.
    pub opacity: Option<(f32, f32)>,
}

impl Default for Onion {
    fn default() -> Self {
        Self {
            before: 1,
            after: 1,
            mode: 2,
            before_color: [0, 0, 255],
            after_color: [0, 255, 0],
            opacity: Some((0.8, 0.1)),
        }
    }
}

impl Onion {
    /// The color modes, in order.
    pub const MODES: [&str; 3] = ["Color", "Half color", "Monochrome"];

    /// The settings as text, for the picture.
    #[must_use]
    pub fn to_text(&self) -> String {
        let hex = |[r, g, b]: [u8; 3]| format!("{r:02x}{g:02x}{b:02x}");
        let (on, start, step) = self
            .opacity
            .map_or((0, 0.8, 0.1), |(start, step)| (1, start, step));
        format!(
            "{},{},{},{},{},{on},{start},{step}",
            self.before,
            self.after,
            self.mode,
            hex(self.before_color),
            hex(self.after_color),
        )
    }

    /// Settings read back from [`Self::to_text`].
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let parts: Vec<&str> = text.split(',').map(str::trim).collect();
        let [
            before,
            after,
            mode,
            before_color,
            after_color,
            on,
            start,
            step,
        ] = parts.as_slice()
        else {
            return None;
        };
        let hex = |value: &str| -> Option<[u8; 3]> {
            let byte = |at: usize| u8::from_str_radix(value.get(at..at + 2)?, 16).ok();
            Some([byte(0)?, byte(2)?, byte(4)?])
        };
        Some(Self {
            before: before.parse().ok()?,
            after: after.parse().ok()?,
            mode: mode.parse::<u8>().ok()?.min(2),
            before_color: hex(before_color)?,
            after_color: hex(after_color)?,
            opacity: (*on == "1")
                .then(|| Some((start.parse().ok()?, step.parse().ok()?)))
                .flatten(),
        })
    }

    /// The settings on `picture` (the default when it has none).
    #[must_use]
    pub fn of(arena: &Arena, picture: EntityId) -> Self {
        arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| entity.property(ONION))
            .and_then(Value::as_str)
            .and_then(Self::from_text)
            .unwrap_or_default()
    }

    /// How much the cel `away` cels from the current one shows (1 is the
    /// nearest).
    #[must_use]
    pub fn opacity_at(&self, away: u32) -> f32 {
        self.opacity.map_or(1.0, |(start, step)| {
            (start - step * away.saturating_sub(1) as f32).clamp(0.0, 1.0)
        })
    }

    /// How much of a cel's color gives way to the skin color.
    #[must_use]
    pub fn tint(&self) -> f32 {
        match self.mode {
            0 => 0.0,
            1 => 0.5,
            _ => 1.0,
        }
    }
}

/// The relation from a picture to a layer on its general light table,
/// shown on every cel.
pub const GENERAL_LIGHT_TABLE: &str = "sue.paint.light_table.general";
/// Where a layer sits on a light table, moved without changing the art.
/// A cel keeps it on its link. The general table and old files keep it
/// on the layer. See [`Place`] for the text format.
pub const PLACE: &str = "light_table.place";
/// A layer that shows only on light tables (a file registered with Select
/// and register file), never in the picture itself (`Bool`).
pub const ONLY: &str = "light_table.only";

/// A layer's place on light tables: across, down and turned (degrees).
/// A place that is also scaled or flipped ([`Place`]) gives its move and
/// turn here.
#[must_use]
pub fn place_of(entity: &sue_core::Entity) -> [f32; 3] {
    let place = Place::of(entity);
    [place.dx, place.dy, place.degrees]
}

/// The text of a place ([`PLACE`]).
#[must_use]
pub fn place_text([dx, dy, degrees]: [f32; 3]) -> String {
    Place {
        dx,
        dy,
        degrees,
        ..Place::default()
    }
    .text()
}

/// What a canvas point sees on a layer placed at `place` on a `size`
/// canvas: turned about the canvas's middle, then moved (an affine map,
/// as camera folders use). `None` for a layer where it is.
#[must_use]
pub fn place_map(place: [f32; 3], size: [u32; 2]) -> Option<[f32; 6]> {
    let [dx, dy, degrees] = place;
    Place {
        dx,
        dy,
        degrees,
        ..Place::default()
    }
    .map(size)
}

/// Where a layer sits on light tables, as the Light table tool leaves it
/// without changing the layer: turned (degrees, clockwise on the screen),
/// scaled and flipped left to right about the canvas's middle, then moved
/// by `dx`, `dy`. Kept in [`PLACE`] as `dx,dy,degrees`, with
/// `,scale,flip` after them only when it is scaled or flipped, so a place
/// that is neither reads and writes as 0.0.75 did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// How far it is moved across, in canvas pixels.
    pub dx: f32,
    /// How far it is moved down, in canvas pixels.
    pub dy: f32,
    /// How far it is turned, in degrees.
    pub degrees: f32,
    /// How much it is scaled (1 as it is).
    pub scale: f32,
    /// It is flipped left to right.
    pub flip: bool,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            dx: 0.0,
            dy: 0.0,
            degrees: 0.0,
            scale: 1.0,
            flip: false,
        }
    }
}

impl Place {
    /// The place `entity` has on light tables.
    #[must_use]
    pub fn of(entity: &sue_core::Entity) -> Self {
        Self::parse(
            entity
                .property(PLACE)
                .and_then(Value::as_str)
                .unwrap_or_default(),
        )
    }

    /// The place `text` says ([`PLACE`]'s form); where it is for text it
    /// cannot read.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let values: Vec<f32> = text
            .split(',')
            .filter_map(|value| value.trim().parse().ok())
            .collect();
        match *values.as_slice() {
            [dx, dy, degrees] => Self {
                dx,
                dy,
                degrees,
                ..Self::default()
            },
            [dx, dy, degrees, scale, flip] if scale.is_finite() && scale > 0.0 => Self {
                dx,
                dy,
                degrees,
                scale,
                flip: flip != 0.0,
            },
            _ => Self::default(),
        }
    }

    /// Its text ([`PLACE`]'s form).
    #[must_use]
    pub fn text(self) -> String {
        let Self {
            dx,
            dy,
            degrees,
            scale,
            flip,
        } = self;
        if (scale - 1.0).abs() < f32::EPSILON && !flip {
            format!("{dx},{dy},{degrees}")
        } else {
            format!("{dx},{dy},{degrees},{scale},{}", u8::from(flip))
        }
    }

    /// `true` for a layer where it is.
    #[must_use]
    pub fn is_still(self) -> bool {
        self == Self::default()
    }

    /// The linear part of where it puts a layer: `[a, b, c, d]`, a layer
    /// vector `(x, y)` going to `(a x + b y, c x + d y)`.
    fn linear(self) -> [f32; 4] {
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        let s = self.scale.max(0.001);
        let f = if self.flip { -1.0 } else { 1.0 };
        [cos * s * f, -sin * s, sin * s * f, cos * s]
    }

    /// Where the layer's point `at` shows on a `size` canvas.
    #[must_use]
    pub fn forward(self, at: [f32; 2], size: [u32; 2]) -> [f32; 2] {
        let [a, b, c, d] = self.linear();
        let (cx, cy) = (size[0] as f32 / 2.0, size[1] as f32 / 2.0);
        let (x, y) = (at[0] - cx, at[1] - cy);
        [cx + self.dx + a * x + b * y, cy + self.dy + c * x + d * y]
    }

    /// What each canvas point sees on the layer, as an affine map (see
    /// [`place_map`]); `None` for a layer where it is.
    #[must_use]
    pub fn map(self, size: [u32; 2]) -> Option<[f32; 6]> {
        if self.is_still() {
            return None;
        }
        let [a, b, c, d] = self.linear();
        let det = a * d - b * c;
        if det.abs() < 1e-9 {
            return None;
        }
        let [ia, ib, ic, id] = [d / det, -b / det, -c / det, a / det];
        let (cx, cy) = (size[0] as f32 / 2.0, size[1] as f32 / 2.0);
        // Undo the move, then the turn, scale and flip about the middle.
        let (ox, oy) = (-self.dx - cx, -self.dy - cy);
        Some([
            ia,
            ib,
            ic,
            id,
            ia * ox + ib * oy + cx,
            ic * ox + id * oy + cy,
        ])
    }

    /// The same place, then turned `degrees`, scaled by `scale` and (with
    /// `flip`) flipped left to right, all about the canvas point `about`.
    #[must_use]
    pub fn then(
        self,
        about: [f32; 2],
        degrees: f32,
        scale: f32,
        flip: bool,
        size: [u32; 2],
    ) -> Self {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let f = if flip { -1.0 } else { 1.0 };
        let outer = |v: [f32; 2]| {
            let x = v[0] * f;
            [
                scale * (cos * x - sin * v[1]),
                scale * (sin * x + cos * v[1]),
            ]
        };
        let (cx, cy) = (size[0] as f32 / 2.0, size[1] as f32 / 2.0);
        let middle = outer([cx + self.dx - about[0], cy + self.dy - about[1]]);
        Self {
            dx: about[0] + middle[0] - cx,
            dy: about[1] + middle[1] - cy,
            degrees: degrees + if flip { -self.degrees } else { self.degrees },
            scale: (self.scale * scale).clamp(0.01, 100.0),
            flip: self.flip != flip,
        }
    }
}

/// The layers on `picture`'s general light table, shown on every cel.
#[must_use]
pub fn general_light_table(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    arena.relations().targets(picture, GENERAL_LIGHT_TABLE)
}

/// The edit that puts `layer` on `picture`'s general light table.
#[must_use]
pub fn register_general(picture: EntityId, layer: EntityId) -> Edit {
    Edit::new(tr!("register-to-light-table")).then(sue_core::txn::Relate::new(
        sue_core::Relation::new(picture, GENERAL_LIGHT_TABLE, layer),
    ))
}

/// The edit that takes `layers` off `picture`'s general light table.
#[must_use]
pub fn deregister_general(picture: EntityId, layers: &[EntityId]) -> Edit {
    layers.iter().fold(
        Edit::new(tr!("deregister-from-light-table")),
        |edit, layer| {
            edit.then(sue_core::txn::Unrelate::new(
                picture,
                GENERAL_LIGHT_TABLE,
                *layer,
            ))
        },
    )
}

/// The edit that puts `layers` back where they are on their own (Reset
/// position of layers on light table).
#[must_use]
pub fn reset_places(arena: &Arena, layers: &[EntityId]) -> Edit {
    let placed: Vec<_> = layers
        .iter()
        .filter_map(|layer| LightPlacement::read(arena, None, *layer))
        .collect();
    shift_places(
        arena,
        &placed,
        &tr!("reset-position-layers-light-table"),
        |_| Place::default(),
    )
}

/// One reference as a shift begins. The same drawing may be registered
/// on several cels, with its own registration on each one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightPlacement {
    /// The cel being drawn, or None for the general light table.
    pub cel: Option<EntityId>,
    /// The drawing to trace.
    pub layer: EntityId,
    /// Its position at the start of the gesture.
    pub place: Place,
}

fn link_place(link: &Relation) -> Option<Place> {
    link.properties
        .get(PLACE)
        .and_then(Value::as_str)
        .map(Place::parse)
}

impl LightPlacement {
    /// Read a registration, falling back to the layer for older files.
    #[must_use]
    pub fn read(arena: &Arena, cel: Option<EntityId>, layer: EntityId) -> Option<Self> {
        let entity = arena.get_by_id(layer).ok()?;
        let place = match cel {
            Some(cel) => link_place(&arena.relations().get(cel, LIGHT_TABLE, layer)?)
                .unwrap_or_else(|| Place::of(entity)),
            None => Place::of(entity),
        };
        Some(Self { cel, layer, place })
    }
}

/// Move only the given registrations as one undoable step. The drawing's
/// position, animation keys and pixels are independent of these settings.
#[must_use]
pub fn shift_places(
    arena: &Arena,
    layers: &[LightPlacement],
    label: &str,
    change: impl Fn(Place) -> Place,
) -> Edit {
    let mut edit = Edit::new(label);
    for &LightPlacement { cel, layer, place } in layers {
        let now = change(place);
        if now == place {
            continue;
        }
        if let Some(cel) = cel {
            if let Some(mut link) = arena.relations().get(cel, LIGHT_TABLE, layer) {
                link.properties.set(PLACE, now.text());
                edit = edit.then(Relate::new(link));
            }
        } else {
            // Before changing a shared placement from an older file,
            // preserve it for every cel that still relies on it.
            for from in arena.relations().sources(layer, LIGHT_TABLE) {
                if let Some(mut link) = arena.relations().get(from, LIGHT_TABLE, layer)
                    && link.properties.get(PLACE).is_none()
                    && !layers
                        .iter()
                        .any(|other| other.cel == Some(from) && other.layer == layer)
                {
                    link.properties.set(PLACE, place.text());
                    edit = edit.then(Relate::new(link));
                }
            }
            edit = edit.then(SetProperty::new(layer, PLACE, now.text()));
        }
    }
    edit
}

/// A layer as a light table shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traced {
    /// The layer.
    pub layer: EntityId,
    /// What each canvas point sees on it, when it is moved.
    pub place: Option<[f32; 6]>,
    /// It shows only on light tables.
    pub only: bool,
    /// Its entry's own opacity, times the table's.
    pub opacity: f32,
    /// Its entry's color mode.
    pub mode: EntryMode,
}

/// `layers` as a light table on a `size` canvas shows them, each with
/// the settings of a new entry (shown whole, in the table's color mode).
#[must_use]
pub fn traced(arena: &Arena, layers: &[EntityId], size: [u32; 2]) -> Vec<Traced> {
    layers
        .iter()
        .filter_map(|layer| traced_one(arena, *layer, LightEntry::default(), None, size))
        .collect()
}

/// The layers on one light table (`from`'s links of `kind`: a cel's
/// [`LIGHT_TABLE`] or a picture's [`GENERAL_LIGHT_TABLE`]) as it shows
/// them on a `size` canvas: an entry whose eye is off is left out, and
/// each keeps its own opacity and color mode ([`LightEntry`]).
#[must_use]
pub fn traced_on(arena: &Arena, from: EntityId, kind: &str, size: [u32; 2]) -> Vec<Traced> {
    arena
        .relations()
        .targets(from, kind)
        .into_iter()
        .filter_map(|layer| {
            let link = arena.relations().get(from, kind, layer)?;
            let entry = link_entry(&link);
            if !entry.shown {
                return None;
            }
            traced_one(arena, layer, entry, link_place(&link), size)
        })
        .collect()
}

fn traced_one(
    arena: &Arena,
    layer: EntityId,
    entry: LightEntry,
    place: Option<Place>,
    size: [u32; 2],
) -> Option<Traced> {
    let entity = arena.get_by_id(layer).ok()?;
    Some(Traced {
        layer,
        place: place.unwrap_or_else(|| Place::of(entity)).map(size),
        only: entity.property(ONLY).and_then(Value::as_bool) == Some(true),
        opacity: entry.opacity,
        mode: entry.mode,
    })
}

/// The color a light table tints its layers in Color mode.
pub const LIGHT_TABLE_TINT: [f32; 3] = [0.25, 0.45, 1.0];

/// Whether an entry of a light table shows (`Bool`, on its link).
pub const ENTRY_SHOWN: &str = "light_table.shown";
/// How strongly an entry shows, 0 to 1, times the table's own opacity
/// (`Float`, on its link).
pub const ENTRY_OPACITY: &str = "light_table.opacity";
/// An entry's color mode by its stable name ([`EntryMode::name`],
/// `Text`, on its link).
pub const ENTRY_MODE: &str = "light_table.mode";

/// How an entry of a light table is colored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EntryMode {
    /// As the whole table: tinted while its Color button is on.
    #[default]
    Table,
    /// Always in the layer's own colors.
    Own,
    /// Always tinted in the light table's color.
    Tinted,
}

impl EntryMode {
    /// Every mode, in the order a menu lists them.
    pub const ALL: [Self; 3] = [Self::Table, Self::Own, Self::Tinted];

    /// The stable name kept in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Own => "own",
            Self::Tinted => "tinted",
        }
    }

    /// The mode of a stable name; an unknown one is [`Self::Table`].
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name() == name)
            .unwrap_or_default()
    }

    /// The tint this mode gives, when the table's own is `table`.
    #[must_use]
    pub fn tint(self, table: Option<[f32; 3]>) -> Option<[f32; 3]> {
        match self {
            Self::Table => table,
            Self::Own => None,
            Self::Tinted => Some(table.unwrap_or(LIGHT_TABLE_TINT)),
        }
    }
}

/// A layer's own settings on one light table, kept on its link so the
/// same layer can show differently on two tables: Clip Studio Paint's
/// eye, opacity and mode of an entry in the Animation Cels palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightEntry {
    /// It shows (its eye).
    pub shown: bool,
    /// How strongly, 0 to 1.
    pub opacity: f32,
    /// How it is colored.
    pub mode: EntryMode,
}

impl Default for LightEntry {
    fn default() -> Self {
        Self {
            shown: true,
            opacity: 1.0,
            mode: EntryMode::Table,
        }
    }
}

/// The settings of `layer` on `from`'s light table of `kind`; a new
/// entry's when it has none (or is not on it).
#[must_use]
pub fn entry(arena: &Arena, from: EntityId, kind: &str, layer: EntityId) -> LightEntry {
    let Some(link) = arena.relations().get(from, kind, layer) else {
        return LightEntry::default();
    };
    link_entry(&link)
}

fn link_entry(link: &Relation) -> LightEntry {
    let properties = &link.properties;
    LightEntry {
        shown: properties
            .get(ENTRY_SHOWN)
            .and_then(Value::as_bool)
            .unwrap_or(true),
        opacity: properties
            .get(ENTRY_OPACITY)
            .and_then(Value::as_f64)
            .map_or(1.0, |opacity| opacity.clamp(0.0, 1.0) as f32),
        mode: properties
            .get(ENTRY_MODE)
            .and_then(Value::as_str)
            .map(EntryMode::from_name)
            .unwrap_or_default(),
    }
}

/// The edit that gives `layer` the settings `entry` on `from`'s light
/// table of `kind`, in its place there; `None` when it is not on that
/// table or already has them.
#[must_use]
pub fn set_entry(
    arena: &Arena,
    from: EntityId,
    kind: &str,
    layer: EntityId,
    entry: LightEntry,
) -> Option<Edit> {
    let mut link = arena.relations().get(from, kind, layer)?;
    let before = self::entry(arena, from, kind, layer);
    if before == entry {
        return None;
    }
    link.properties.set(ENTRY_SHOWN, entry.shown);
    link.properties
        .set(ENTRY_OPACITY, f64::from(entry.opacity.clamp(0.0, 1.0)));
    link.properties.set(ENTRY_MODE, entry.mode.name());
    let name = if before.shown == entry.shown {
        tr!("light-table-entry-settings")
    } else {
        tr!("show-or-hide-on-light-table")
    };
    Some(Edit::new(name).then(Relate::new(link)))
}

/// The layers on `cel`'s light table, in the order they were registered.
#[must_use]
pub fn light_table(arena: &Arena, cel: EntityId) -> Vec<EntityId> {
    arena.relations().targets(cel, LIGHT_TABLE)
}

/// A new registration starts on peg, independent of the general table.
#[must_use]
pub fn light_link(cel: EntityId, layer: EntityId) -> Relation {
    let mut link = Relation::new(cel, LIGHT_TABLE, layer);
    link.properties.set(PLACE, Place::default().text());
    link
}

/// The edit that puts `layer` on `cel`'s light table.
#[must_use]
pub fn register(cel: EntityId, layer: EntityId) -> Edit {
    Edit::new(tr!("register-to-light-table")).then(Relate::new(light_link(cel, layer)))
}

/// The edit that turns `cel`'s light table upside down: its layers in
/// the reverse order. Each link gets an order key of its own (the table
/// is sorted by its keys, and links that share one, as each registered
/// with the default key does, sort by their ids, which no relinking
/// turns round) and keeps its entry's eye, opacity and color mode
/// ([`LightEntry`]): only its place on the table changes.
#[must_use]
pub fn reversed(arena: &Arena, cel: EntityId) -> Edit {
    let relations = arena.relations();
    let layers = light_table(arena, cel);
    let keys = sue_core::OrderKey::sequence(None, layers.len());
    layers.iter().rev().zip(keys).fold(
        Edit::new(tr!("reverse-layers-vertically-light-table")),
        |edit, (layer, order)| {
            let link = relations
                .get(cel, LIGHT_TABLE, *layer)
                .unwrap_or_else(|| sue_core::Relation::new(cel, LIGHT_TABLE, *layer));
            edit.then(sue_core::txn::Relate::new(sue_core::Relation {
                order,
                ..link
            }))
        },
    )
}

/// The edit that takes `layers` off `cel`'s light table.
#[must_use]
pub fn deregister(cel: EntityId, layers: &[EntityId]) -> Edit {
    layers.iter().fold(
        Edit::new(tr!("deregister-from-light-table")),
        |edit, layer| edit.then(sue_core::txn::Unrelate::new(cel, LIGHT_TABLE, *layer)),
    )
}

impl FrameView {
    /// The same with `layers` (a light table) shown at `opacity` when the
    /// frame hides them: in their own colors, or tinted `color` (the light
    /// table's Color mode).
    #[must_use]
    pub fn with_light_table(
        mut self,
        layers: &[Traced],
        opacity: f32,
        color: Option<[f32; 3]>,
    ) -> Self {
        for traced in layers {
            self.trace(*traced, opacity, color);
        }
        self
    }

    fn trace(&mut self, traced: Traced, opacity: f32, color: Option<[f32; 3]>) {
        if traced.only || traced.place.is_some() {
            self.hidden.insert(traced.layer);
        }
        let color = traced.mode.tint(color);
        let skin = Skin {
            cel: traced.layer,
            color: color.unwrap_or([0.0; 3]),
            tint: if color.is_some() { 1.0 } else { 0.0 },
            opacity: opacity * traced.opacity,
            place: traced.place,
            force: traced.only,
        };
        // Onion skin may already be showing this drawing. Replace that
        // skin so the trace takes effect immediately, exactly once.
        if let Some(old) = self.onion.iter_mut().find(|old| old.cel == skin.cel) {
            *old = skin;
        } else {
            self.onion.push(skin);
        }
    }

    /// Apply a table after the frame has expanded folder cels. A folder
    /// needs the same placement on each drawing inside it, even when
    /// onion skin has already added those drawings to the frame.
    #[must_use]
    pub fn with_light_folders(
        mut self,
        arena: &Arena,
        picture: EntityId,
        layers: &[Traced],
        opacity: f32,
        color: Option<[f32; 3]>,
    ) -> Self {
        for &traced in layers {
            if !crate::doc::is_folder(arena, traced.layer) {
                self.trace(traced, opacity, color);
                continue;
            }
            self.hidden.remove(&traced.layer);
            for layer in crate::doc::members(arena, picture, traced.layer) {
                if crate::doc::is_folder(arena, layer) {
                    self.hidden.remove(&layer);
                } else {
                    self.trace(Traced { layer, ..traced }, opacity, color);
                }
            }
        }
        self
    }
}

type Edit = Batch<Arena>;

/// The picture's timeline, if it has one.
#[must_use]
pub fn timeline(arena: &Arena, picture: EntityId) -> Option<&Sequence> {
    arena.get_by_id(picture).ok()?.ext::<Sequence>()
}

/// The picture's timeline length in frames.
#[must_use]
pub fn length(arena: &Arena, picture: EntityId) -> u32 {
    arena
        .get_by_id(picture)
        .ok()
        .and_then(|entity| entity.property(LENGTH))
        .and_then(Value::as_i64)
        .map_or(24, |frames| {
            frames.clamp(1, i64::from(MAX_TIMELINE_FRAMES)) as u32
        })
}

/// Frames a second.
#[must_use]
pub fn fps(sequence: &Sequence) -> f64 {
    f64::from(sequence.rate.numerator()) / f64::from(sequence.rate.denominator().max(1))
}

/// The tracks that are animation folders, by index.
#[must_use]
pub fn folders(sequence: &Sequence) -> Vec<usize> {
    (0..sequence.tracks.len())
        .filter(|&index| sequence.tracks[index].kind == CELS)
        .collect()
}

/// The frame whose rounded start contains this instant. Frame boundaries
/// use the same nearest flick, with halves away from zero, as
/// [Time::from_frames]. At 13 fps frame 1 begins just before 1/13 s.
/// An instant one flick before a boundary still belongs to the prior frame.
#[must_use]
pub fn frame_index(time: Time, rate: Rate) -> i64 {
    let n = i128::from(rate.numerator());
    let d = i128::from(sue_core::FLICKS_PER_SECOND) * i128::from(rate.denominator());
    let t = i128::from(time.flicks());
    let half = if t < 0 { n / 2 } else { (n - 1) / 2 };
    (t * n + half)
        .div_euclid(d)
        .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

fn key_frame(clip: &Clip, rate: Rate) -> u32 {
    frame_index(clip.start, rate).clamp(0, i64::from(u32::MAX)) as u32
}

fn key_cel(clip: &Clip) -> Option<EntityId> {
    let blank = clip.properties.get(BLANK).and_then(Value::as_bool) == Some(true);
    (!blank).then_some(clip.source)
}

/// A track's keys: their frames and cels (`None` for a blank key).
/// Track keeps clips in start order, including insertion order at ties.
#[must_use]
pub fn keys(track: &Track, rate: Rate) -> Vec<(u32, Option<EntityId>)> {
    track
        .clips()
        .iter()
        .map(|clip| (key_frame(clip, rate), key_cel(clip)))
        .collect()
}

/// The cel a track shows at `frame`: its last key at or before it.
#[must_use]
pub fn cel_at(track: &Track, rate: Rate, frame: u32) -> Option<EntityId> {
    let clips = track.clips();
    let end = clips.partition_point(|clip| key_frame(clip, rate) <= frame);
    clips[..end].last().and_then(key_cel)
}

/// The distinct drawing before or after the one being edited. Skip
/// repeated holds, blanks, planned cels and broken assignments. A locked
/// drawing can be away from the playhead, so start at its nearest hold.
#[must_use]
pub fn adjacent_cel(
    arena: &Arena,
    sequence: &Sequence,
    track: usize,
    frame: u32,
    cel: EntityId,
    next: bool,
) -> Option<EntityId> {
    let row = sequence.tracks.get(track).filter(|row| row.kind == CELS)?;
    let picture = sue_model::picture::picture_of(arena, cel)?;
    let clips = row.clips();
    let at = |clip: &Clip| key_frame(clip, sequence.rate);
    let end = clips.partition_point(|clip| at(clip) <= frame);
    // At tied starts only the last assignment is actually exposed.
    let exposed = |index: usize| {
        let clip = &clips[index];
        if clips
            .get(index + 1)
            .is_some_and(|next| at(next) == at(clip))
        {
            return None;
        }
        key_cel(clip)
    };
    let anchor = if clips[..end].last().and_then(key_cel) == Some(cel) {
        end - 1
    } else {
        (0..clips.len())
            .filter(|&i| exposed(i) == Some(cel))
            .min_by_key(|&i| {
                let start = at(&clips[i]);
                let last = clips
                    .get(i + 1)
                    .map_or(u32::MAX, |next| at(next).saturating_sub(1));
                frame.abs_diff(frame.clamp(start, last))
            })?
    };
    let valid = |id: &EntityId| {
        *id != cel
            && sue_model::picture::picture_of(arena, *id) == Some(picture)
            && may_show(arena, sequence, track, *id)
    };
    if next {
        (anchor + 1..clips.len()).filter_map(exposed).find(valid)
    } else {
        (0..anchor).rev().filter_map(exposed).find(valid)
    }
}

/// Keys crossing the visible columns, including the hold from the left.
/// Read a blank's requested name directly from its clip so a row full of
/// blanks never needs to search through the whole track for each name.
pub fn visible_keys(
    track: &Track,
    rate: Rate,
    visible: std::ops::Range<u32>,
) -> impl ExactSizeIterator<Item = (u32, Option<EntityId>, Option<&str>)> {
    let clips = track.clips();
    let last = clips.partition_point(|clip| key_frame(clip, rate) < visible.end);
    let mut first = clips[..last].partition_point(|clip| key_frame(clip, rate) < visible.start);
    if !visible.is_empty()
        && first > 0
        && (first == last || key_frame(&clips[first], rate) > visible.start)
    {
        first -= 1;
    }
    clips[first..last].iter().map(move |clip| {
        let cel = key_cel(clip);
        let wanted = if cel.is_none() {
            clip.properties
                .get(editing::WANTED_CEL)
                .and_then(Value::as_str)
        } else {
            None
        };
        (key_frame(clip, rate), cel, wanted)
    })
}

/// How the layers look at `frame`: every cel no folder shows is hidden;
/// with `onion` skin, each folder's cels before and after show faintly.
#[must_use]
pub fn view(sequence: &Sequence, frame: u32, onion: Option<&Onion>) -> FrameView {
    let mut cels = HashSet::new();
    let mut shown = HashSet::new();
    let mut faint = Vec::new();
    for index in folders(sequence) {
        let track = &sequence.tracks[index];
        let clips = track.clips();
        cels.extend(clips.iter().filter_map(key_cel));
        let now = cel_at(track, sequence.rate, frame);
        shown.extend(now);
        if let Some(onion) = onion {
            let end = clips.partition_point(|clip| key_frame(clip, sequence.rate) <= frame);
            let before = clips[..end.saturating_sub(1)]
                .iter()
                .rev()
                .filter_map(key_cel)
                .take(onion.before as usize);
            let after = clips[end..]
                .iter()
                .filter_map(key_cel)
                .take(onion.after as usize);
            let unit = |[r, g, b]: [u8; 3]| [r, g, b].map(|value| f32::from(value) / 255.0);
            for (cels, color) in [
                (before.collect::<Vec<_>>(), onion.before_color),
                (after.collect::<Vec<_>>(), onion.after_color),
            ] {
                for (away, cel) in cels.into_iter().enumerate() {
                    if Some(cel) == now || faint.iter().any(|skin: &Skin| skin.cel == cel) {
                        continue;
                    }
                    faint.push(Skin {
                        cel,
                        color: unit(color),
                        tint: onion.tint(),
                        opacity: onion.opacity_at(away as u32 + 1),
                        place: None,
                        force: false,
                    });
                }
            }
        }
    }
    FrameView {
        hidden: cels.difference(&shown).copied().collect(),
        onion: faint,
        ..FrameView::default()
    }
}

/// A track with its keys' lengths running to the next key (the last to
/// the timeline's end), as the shared model expects of clips.
fn tidy(track: &Track, rate: Rate, length: u32) -> Track {
    let mut out = track.clone();
    out.sort();
    update_holds(&mut out, rate, length);
    out
}

/// Consecutive frame boundaries can be a flick closer together than
/// frame zero and frame one. Only tied or invalid keys need a fallback.
fn hold_duration(start: Time, end: Time, rate: Rate) -> Time {
    if end > start {
        end - start
    } else {
        Time::from_frames(1, rate)
    }
}

/// The clips are already ordered. Reuse them so changing one assignment
/// leaves the other keys, track settings and layer links intact.
fn update_holds(track: &mut Track, rate: Rate, length: u32) {
    let mut end = Time::from_frames(i64::from(length), rate);
    for clip in track.clips_mut().iter_mut().rev() {
        clip.duration = hold_duration(clip.start, end, rate);
        end = clip.start;
    }
}

/// A key on `track` at `frame` showing `cel` (`None`: blank), replacing
/// one there.
#[must_use]
pub fn assign(
    sequence: &Sequence,
    track: usize,
    frame: u32,
    cel: Option<EntityId>,
    blank_source: EntityId,
    length: u32,
) -> Sequence {
    let mut out = sequence.clone();
    let Some(row) = out.tracks.get_mut(track) else {
        return out;
    };
    let rate = out.rate;
    let start = Time::from_frames(i64::from(frame), rate);
    row.clips_mut()
        .retain(|clip| key_frame(clip, rate) != frame);
    let mut clip = Clip::new(
        cel.unwrap_or(blank_source),
        start,
        Time::from_frames(1, rate),
    );
    if cel.is_none() {
        clip.properties.set(BLANK, true);
    }
    row.insert(clip);
    update_holds(row, rate, length);
    out
}

/// `track` without its key at `frame`.
#[must_use]
pub fn unassign(sequence: &Sequence, track: usize, frame: u32, length: u32) -> Sequence {
    let mut out = sequence.clone();
    let Some(row) = out.tracks.get_mut(track) else {
        return out;
    };
    let rate = out.rate;
    let count = row.clips().len();
    row.clips_mut()
        .retain(|clip| key_frame(clip, rate) != frame);
    if row.clips().len() != count {
        update_holds(row, rate, length);
    }
    out
}

/// Every track's keys after `frame` moved `by` frames (Insert Frame and
/// Delete Frame); a key moved onto or before `frame` by a deletion goes.
/// [`editing::shift_tracks`] moves the picked tracks only.
#[must_use]
pub fn shift(sequence: &Sequence, frame: u32, by: i64, length: u32) -> Sequence {
    editing::shift_tracks(sequence, frame, by, length, None)
}

/// `sequence` at `rate` instead, every key on the frame it was on and
/// `length` frames long (Edit Timeline).
#[must_use]
pub fn retimed(sequence: &Sequence, rate: Rate, length: u32) -> Sequence {
    let old = sequence.rate;
    let mut out = sequence.clone();
    out.rate = rate;
    for index in folders(sequence) {
        let track = &sequence.tracks[index];
        let mut moved = Track::new(track.name.clone(), track.kind.clone());
        moved.properties = track.properties.clone();
        moved.muted = track.muted;
        moved.locked = track.locked;
        for clip in track.clips() {
            let frame = i64::from(key_frame(clip, old));
            if frame >= i64::from(length) {
                continue;
            }
            let mut clip = clip.clone();
            clip.start = Time::from_frames(frame, rate);
            moved.insert(clip);
        }
        out.tracks[index] = tidy(&moved, rate, length);
    }
    for track in &mut out.tracks {
        cadence::shift(track, 0, 0, length);
    }
    tags::retime(&mut out, old, length);
    out
}

/// The edit that sets `picture`'s timeline to `fps` and `length` frames.
#[must_use]
pub fn edit_timeline(arena: &Arena, picture: EntityId, fps: u32, length: u32) -> Option<Edit> {
    edit_timeline_at_rate(arena, picture, Rate::new(fps.max(1), 1), length)
}

/// Change the exact rate or length in frames. Leave the sequence untouched
/// when only its display settings changed, including any subframe timing.
#[must_use]
pub fn edit_timeline_at_rate(
    arena: &Arena,
    picture: EntityId,
    rate: Rate,
    length: u32,
) -> Option<Edit> {
    let sequence = timeline(arena, picture)?;
    let length = length.clamp(1, MAX_TIMELINE_FRAMES);
    let previous = self::length(arena, picture);
    if sequence.rate == rate && previous == length {
        return None;
    }
    if length < previous {
        xdts::check_duration(sequence, length).ok()?;
    }
    let mut changed = retimed(sequence, rate, length);
    motion::retime_visual_clips(&mut changed, sequence.rate, previous, length);
    let mut edit = Edit::new(tr!("edit-timeline"))
        .then(SetExtension::set(picture, changed))
        .then(SetProperty::new(picture, LENGTH, i64::from(length)));
    if sequence.rate != rate || length < previous {
        let nodes = crate::nodes::Nodes::of(arena, picture).id();
        for layer in sue_model::picture::layers(arena, picture)
            .into_iter()
            .chain(nodes)
        {
            if let Some(change) = motion::retime_layer(arena, layer, sequence.rate, rate, length) {
                edit = edit.then(change);
            }
        }
    }
    if sequence.rate != rate {
        for change in audio::mix::snap(arena, sequence, rate) {
            edit = edit.then(change);
        }
    }
    Some(edit)
}

/// The audio tracks of `sequence`, by index.
#[must_use]
pub fn audio_tracks(sequence: &Sequence) -> Vec<usize> {
    sequence
        .tracks
        .iter()
        .enumerate()
        .filter(|(_, track)| track.kind == AUDIO)
        .map(|(index, _)| index)
        .collect()
}

/// The edit that puts the sound `pcm` named `name` on a new audio track
/// of `picture`'s timeline `sequence`, starting at `frame` (File, Import,
/// Audio). The sound is an audio entity of its own; its id is returned too.
#[must_use]
pub fn add_audio(
    picture: EntityId,
    sequence: &Sequence,
    name: &str,
    pcm: sue_core::PCMFloat1D,
    frame: u32,
) -> (Edit, EntityId) {
    let mut out = sequence.clone();
    let sound = put_sound(&mut out, name, pcm, frame);
    let id = sound.id();
    let edit = Edit::new(tr!("import-audio", name = name))
        .then(SpawnEntity::new(sound))
        .then(SetExtension::set(picture, out));
    (edit, id)
}

/// Adds an audio track named `name` that plays `pcm` from `frame` to
/// `sequence`. Returns the sound it plays.
fn put_sound(sequence: &mut Sequence, name: &str, pcm: sue_core::PCMFloat1D, frame: u32) -> Entity {
    let duration = Time::from_samples(pcm.frames() as i64, pcm.sample_rate());
    let sound = Entity::new(name, pcm).with_class(sue_model::class::AUDIO);
    let mut track = Track::new(name, AUDIO);
    track.insert(Clip::new(
        sound.id(),
        Time::from_frames(i64::from(frame), sequence.rate),
        duration,
    ));
    sequence.tracks.push(track);
    sound
}

/// `sequence` without track `track`.
#[must_use]
pub fn without_track(sequence: &Sequence, track: usize) -> Sequence {
    let mut out = sequence.clone();
    if track < out.tracks.len() {
        out.tracks.remove(track);
    }
    out
}

/// Every unmuted audio track of `sequence` mixed into one stereo sound at
/// [`MIX_RATE`] from the timeline's start, each clip from its start, or
/// `None` when there is nothing to hear.
#[must_use]
pub fn mix(arena: &Arena, sequence: &Sequence) -> Option<sue_core::PCMFloat1D> {
    let out = mixed(arena, sequence, 0, None)?;
    sue_core::PCMFloat1D::new(MIX_RATE, 2, out).ok()
}

/// As in [`mix`], limited to `count` sample frames starting at `from`.
/// A movie export need only allocate and mix the part being exported.
#[must_use]
pub fn mix_range(
    arena: &Arena,
    sequence: &Sequence,
    from: usize,
    count: usize,
) -> Option<Vec<f32>> {
    mixed(arena, sequence, from, Some(count))
}

/// The stereo samples of [`mix`] from sample frame `from` on, `count` of
/// them (`None`: to the end), mixed for that stretch only; `None` when
/// the timeline has no sound.
fn mixed(
    arena: &Arena,
    sequence: &Sequence,
    from: usize,
    count: Option<usize>,
) -> Option<Vec<f32>> {
    let mixer = audio::Mixer::new(arena, sequence);
    let frames = usize::try_from(mixer.end()?).ok()?;
    let end = count.map_or(frames, |count| from.saturating_add(count).min(frames));
    let samples = end.saturating_sub(from).checked_mul(2)?;
    let mut out = Vec::new();
    out.try_reserve_exact(samples).ok()?;
    out.resize(samples, 0.0_f32);
    mixer.render(from as u64, &mut out);
    Some(out)
}

/// How loud an audio clip plays (a clip property, 0 to 2, 1 as it is).
pub const VOLUME: &str = "audio.volume";

/// How loud `clip` plays.
#[must_use]
pub fn volume_of(clip: &Clip) -> f32 {
    clip.properties
        .get(VOLUME)
        .and_then(Value::as_f64)
        .filter(|volume| volume.is_finite())
        .map_or(1.0, |volume| volume.clamp(0.0, 2.0) as f32)
}

/// `sequence` with the clips of audio track `track` playing at `volume`
/// (Audio clip settings, Volume).
#[must_use]
pub fn with_volume(sequence: &Sequence, track: usize, volume: f32) -> Sequence {
    let mut out = sequence.clone();
    if let Some(changed) = out
        .tracks
        .get_mut(track)
        .filter(|track| track.kind == AUDIO)
    {
        for clip in changed.clips_mut() {
            audio::set_volume(clip, volume);
        }
    }
    out
}

/// One frame of the timeline's sound from `frame` on (stereo at
/// [`MIX_RATE`]), heard while the playhead is dragged (Audio scrubbing);
/// `None` when nothing sounds there.
#[must_use]
pub fn scrub(arena: &Arena, sequence: &Sequence, frame: u32) -> Option<sue_core::PCMFloat1D> {
    let from = Time::from_frames(i64::from(frame), sequence.rate).sample(MIX_RATE) as usize;
    let end = Time::from_frames(i64::from(frame) + 1, sequence.rate).sample(MIX_RATE) as usize;
    // Only this frame's stretch is mixed: a drag asks for many.
    let slice = mix_range(arena, sequence, from, end.saturating_sub(from))?;
    if slice.iter().all(|sample| *sample == 0.0) {
        return None;
    }
    sue_core::PCMFloat1D::new(MIX_RATE, 2, slice).ok()
}

/// The name a new animation folder of `picture` takes: `Folder` and the
/// next number, counting every layer folder, as Clip Studio Paint names
/// it.
#[must_use]
pub fn folder_name(arena: &Arena, picture: EntityId) -> String {
    let count = crate::doc::layers(arena, picture)
        .iter()
        .filter(|info| crate::doc::is_folder(arena, info.id))
        .count();
    tr!("folder", value = count + 1)
}

/// `sequence` with a new animation folder named `name`.
#[must_use]
pub fn with_folder(sequence: &Sequence, name: &str) -> Sequence {
    let mut out = sequence.clone();
    out.tracks.push(Track::new(name, CELS));
    out
}

/// The edit that gives `picture` a timeline of `length` frames at `fps`
/// with one animation folder, a layer folder on top of its layers.
#[must_use]
pub fn new_timeline(arena: &Arena, picture: EntityId, fps: u32, length: u32) -> Edit {
    new_timeline_at_rate(arena, picture, Rate::new(fps.max(1), 1), length)
}

/// Like [`new_timeline`], with an exact frame rate from the New dialog.
#[must_use]
pub fn new_timeline_at_rate(arena: &Arena, picture: EntityId, rate: Rate, length: u32) -> Edit {
    let name = folder_name(arena, picture);
    let (spawn, folder) = spawn_folder(&name, crate::doc::key_above(arena, picture, None), picture);
    let sequence = with_linked_folder(&Sequence::new(rate, MIX_RATE), &name, folder);
    let length = length.clamp(1, MAX_TIMELINE_FRAMES);
    Edit::new(tr!("new-timeline"))
        .then(spawn)
        .then(SetExtension::set(picture, sequence))
        .then(SetProperty::new(picture, LENGTH, i64::from(length)))
}

/// The edit that brings `frames` (a movie's) into `picture` as cels of a
/// new animation folder named `name`, one frame each from the start, at
/// `fps` when the picture has no timeline yet (File, Import, Movie). Each
/// frame is made to fit the canvas. Returns the folder's track too.
///
/// # Errors
/// If there are no frames or the picture has no size.
pub fn import_frames(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    frames: &[sue_core::RasterTile2D],
    fps: f64,
) -> Result<(Edit, usize), String> {
    import_frames_at_rate(arena, picture, below, name, frames, import_rate(fps))
}

/// Import a movie using its stream ratio when a timeline is created.
/// Every source picture occupies one frame on an existing timeline.
///
/// # Errors
/// The same errors as [`import_sequence`].
pub fn import_frames_at_rate(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    frames: &[sue_core::RasterTile2D],
    rate: Rate,
) -> Result<(Edit, usize), String> {
    let pictures = frames
        .iter()
        .enumerate()
        .map(|(index, frame)| Ok((format!("{name} {}", index + 1), frame.clone())));
    import_sequence_at_rate(
        arena,
        picture,
        below,
        name,
        pictures,
        SequenceTiming {
            new_fps: rate,
            hold_identical: false,
            retained_bytes: None,
        },
        &tr!("import-movie", name = name),
    )
}

/// The edit, called `label`, that brings `pictures` (each with the name
/// its cel gets) into `picture` as cels of a new animation folder named
/// `name`, one frame each from the start, at `fps` when the picture has
/// no timeline yet. Each picture is made to fit the canvas. Returns the
/// folder's track too.
///
/// # Errors
/// If there are no pictures or the picture has no size.
pub fn import_cels(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    pictures: Vec<(String, sue_core::RasterTile2D)>,
    fps: f64,
    label: &str,
) -> Result<(Edit, usize), String> {
    import_sequence(
        arena,
        picture,
        below,
        name,
        pictures.into_iter().map(Ok),
        SequenceTiming {
            new_fps: fps,
            ..SequenceTiming::default()
        },
        label,
    )
}

/// How the source files in an image sequence become cel exposures.
#[derive(Clone, Copy, Debug)]
pub struct SequenceTiming<R = f64> {
    /// Frames per second for a new timeline. Existing timelines keep their rate.
    pub new_fps: R,
    /// Let a run of identical pictures hold the first cel for its full duration.
    pub hold_identical: bool,
    /// Bound fitted pixels retained by this import. Repeated exposures are free.
    pub retained_bytes: Option<u64>,
}

impl Default for SequenceTiming {
    fn default() -> Self {
        Self {
            new_fps: 12.0,
            hold_identical: false,
            retained_bytes: None,
        }
    }
}

// Decimal-only callers can name the common presets by their short label
// or their quotient. Exact stream ratios never pass through this helper.
fn import_rate(fps: f64) -> Rate {
    for (label, rate) in [
        (23.976, Rate::FPS_23_976),
        (29.97, Rate::FPS_29_97),
        (59.94, Rate::FPS_59_94),
    ] {
        if fps == label || (fps - rate.as_f64()).abs() < 1e-9 {
            return rate;
        }
    }
    Rate::new(
        ((fps * 1_000_000.0).round() as u32).clamp(1_000_000, 120_000_000),
        1_000_000,
    )
}

/// Raster equality checks dimensions, format and bytes, ignoring tile
/// revisions. Float samples need a bit comparison too, including signed zero.
fn same_frame(a: &sue_core::RasterTile2D, b: &sue_core::RasterTile2D) -> bool {
    if let (Some(x), Some(y)) = (a.f32_samples(), b.f32_samples()) {
        a.width() == b.width()
            && a.height() == b.height()
            && x.iter()
                .map(|v| v.to_bits())
                .eq(y.iter().map(|v| v.to_bits()))
    } else {
        a == b
    }
}

// Insert the entire new track beside the selection. Folder cells, the
// animation folder and any ordinary enclosing group are distinct levels.
// Bisection keeps key length and call depth logarithmic for long takes.
fn import_landing(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    count: usize,
) -> (Vec<OrderKey>, Option<EntityId>) {
    fn orders(
        out: &mut Vec<OrderKey>,
        low: Option<&OrderKey>,
        high: Option<&OrderKey>,
        count: usize,
    ) {
        if count == 0 {
            return;
        }
        let middle = OrderKey::between(low, high);
        let half = count / 2;
        orders(out, low, Some(&middle), half);
        out.push(middle.clone());
        orders(out, Some(&middle), high, count - half - 1);
    }
    let stack = crate::doc::layers(arena, picture);
    let index =
        outside_animation(arena, below).and_then(|id| stack.iter().position(|l| l.id == id));
    let parent = index.and_then(|i| crate::doc::folder_of(arena, stack[i].id));
    let low = index
        .map(|i| &stack[i])
        .or_else(|| stack.last())
        .map(|l| &l.order);
    let high = index
        .and_then(|i| stack[i + 1..].iter().find(|l| l.order > stack[i].order))
        .map(|l| &l.order);
    let mut keys = Vec::with_capacity(count);
    orders(&mut keys, low, high, count);
    (keys, parent)
}

/// Read named pictures in order, making a single undoable import. Keep
/// the fitted cels and at most one preceding source for comparison. Each
/// source file consumes a frame even when its cel is held.
///
/// # Errors
/// Fails without editing the picture if decoding or fitting fails, the
/// picture has no size, or the sequence cannot fit on a timeline.
pub fn import_sequence(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    pictures: impl IntoIterator<Item = Result<(String, sue_core::RasterTile2D), String>>,
    timing: SequenceTiming,
    label: &str,
) -> Result<(Edit, usize), String> {
    let timing = SequenceTiming {
        new_fps: import_rate(timing.new_fps),
        hold_identical: timing.hold_identical,
        retained_bytes: timing.retained_bytes,
    };
    import_sequence_at_rate(arena, picture, below, name, pictures, timing, label)
}

/// Like [`import_sequence`], with an exact clock for a new timeline.
///
/// # Errors
/// The same errors as [`import_sequence`].
pub fn import_sequence_at_rate(
    arena: &Arena,
    picture: EntityId,
    below: Option<EntityId>,
    name: &str,
    pictures: impl IntoIterator<Item = Result<(String, sue_core::RasterTile2D), String>>,
    timing: SequenceTiming<Rate>,
    label: &str,
) -> Result<(Edit, usize), String> {
    let size = arena
        .get_by_id(picture)
        .ok()
        .and_then(sue_model::picture::size)
        .ok_or(tr!("the-picture-has-no-size"))?;
    if arena
        .get_by_id(picture)
        .is_ok_and(sue_model::picture::is_locked)
    {
        return Err(tr!("timeline-locked-rows"));
    }
    let mut cels = Vec::new();
    let mut starts = Vec::new();
    let mut count = 0_u32;
    let mut remaining = timing.retained_bytes;
    let mut previous = None;
    let pictures = pictures.into_iter();
    if pictures.size_hint().0 > 100_000 {
        return Err(tr!("timeline-too-long"));
    }
    for source in pictures {
        if count >= 100_000 {
            return Err(tr!("timeline-too-long"));
        }
        let (stem, frame) = source?;
        let start = count;
        count += 1;
        if timing.hold_identical {
            // Compare before scaling. Even a one-channel difference in
            // a transparent pixel matters. A clone shares its samples.
            if previous.as_ref().is_some_and(|old| same_frame(old, &frame)) {
                continue;
            }
            previous = Some(frame.clone());
        }
        if let Some(left) = &mut remaining {
            let cost = u64::from(size[0]) * u64::from(size[1]);
            let bytes = cost.saturating_mul(frame.format().bytes_per_pixel() as u64);
            *left = left
                .checked_sub(bytes)
                .ok_or_else(|| tr!("sequence-pixel-limit"))?;
        }
        let tile = if [frame.width(), frame.height()] == size {
            frame
        } else {
            crate::doc::fitted(&frame, size).ok_or_else(|| tr!("layer-not-pictures-size"))?
        };
        starts.push(start);
        cels.push((stem, tile));
    }
    drop(previous);
    if cels.is_empty() {
        return Err(tr!("the-movie-has-no-frames"));
    }
    let (mut orders, outer) = import_landing(arena, picture, below, cels.len() + 1);
    let (mut folder_spawn, folder) = spawn_folder(name, orders.pop().unwrap_or_default(), picture);
    if let Some(parent) = outer {
        folder_spawn = folder_spawn.with_relation(Relation::new(parent, MEMBER, folder));
    }
    let mut created = Edit::new(label).then(folder_spawn);
    let mut entries = Vec::with_capacity(cels.len());
    for (((stem, raster), order), start) in cels.into_iter().zip(orders).zip(starts) {
        let layer = Entity::new(stem, raster).with_class(sue_model::class::LAYER);
        let id = layer.id();
        let cel = SpawnEntity::new(layer)
            .with_relation(Relation::new(picture, CHILD, id).ordered(order))
            .with_relation(Relation::new(folder, MEMBER, id));
        created = created.then(cel);
        entries.push((start, Some(id)));
    }
    let fresh;
    let (sequence, length) = match timeline(arena, picture) {
        Some(sequence) => (sequence, length(arena, picture).max(count)),
        None => {
            fresh = Sequence::new(timing.new_fps, MIX_RATE);
            (&fresh, count)
        }
    };
    let mut sequence = sequence.clone();
    if let Some(parent) = outer {
        if !color_pins::editable(arena, picture, parent) {
            return Err(tr!("timeline-locked-rows"));
        }
        let ancestors = std::iter::once(parent)
            .chain(crate::doc::folders_around(arena, parent))
            .collect();
        editing::range::cover_ancestors(
            arena,
            &mut sequence,
            &ancestors,
            &[],
            self::length(arena, picture),
            count,
        )?;
    }
    let track = sequence.tracks.len();
    sequence
        .tracks
        .push(exposure_track(name, folder, sequence.rate, length, entries));
    let edit = created
        .then(SetExtension::set(picture, sequence))
        .then(SetProperty::new(picture, LENGTH, i64::from(length)));
    Ok((edit, track))
}

/// What a folder shows at each frame, as an exposure sheet writes it:
/// the cel a key starts (`Some(Some(cel))`), a blank key (`Some(None)`),
/// or `None` where the frame holds what came before.
#[must_use]
pub fn sheet(track: &Track, rate: Rate, length: u32) -> Vec<Option<Option<EntityId>>> {
    let mut out = vec![None; length as usize];
    for (frame, cel) in keys(track, rate) {
        if let Some(slot) = out.get_mut(frame as usize) {
            *slot = Some(cel);
        }
    }
    out
}

mod exposure_csv;
pub use exposure_csv::{MAX_SHEET_BYTES, SheetFormat, from_sheet_csv, sheet_csv, xdts};

/// The edit that sets `picture`'s timeline to `sequence`.
#[must_use]
pub fn set(picture: EntityId, sequence: Sequence, label: &str) -> Edit {
    Edit::new(label).then(SetExtension::set(picture, sequence))
}

// ----- Animation folders in the layer stack --------------------------------------
//
// As in Clip Studio Paint, an animation folder is a layer folder of the
// picture (a `sue.folder` flagged [`ANIMATION`]) and its cels are the
// layers in it, by the same membership every layer folder uses
// ([`crate::doc::MEMBER`]). Its timeline track names the folder by id
// ([`TRACK_FOLDER`]). Projects saved before this (Sue 0.0.74) have tracks
// without a folder and cels loose in the stack: they still play as they
// did, and [`gather`] puts their cels into folders.

/// A layer folder that is an animation folder (`Bool`).
pub const ANIMATION: &str = "folder.animation";
/// The animation folder a timeline track stands for (a track property
/// linking the folder entity).
pub const TRACK_FOLDER: &str = "anim.folder";

/// `true` if `id` is an animation folder.
#[must_use]
pub fn is_animation_folder(arena: &Arena, id: EntityId) -> bool {
    crate::doc::is_folder(arena, id)
        && arena
            .get_by_id(id)
            .ok()
            .and_then(|entity| entity.property(ANIMATION))
            .and_then(Value::as_bool)
            .unwrap_or(false)
}

/// The animation folder `track` stands for, if it names one.
#[must_use]
pub fn track_folder(track: &Track) -> Option<EntityId> {
    track
        .properties
        .get(TRACK_FOLDER)
        .and_then(Value::as_entity)
}

/// The track of `sequence` that stands for the animation folder `folder`.
#[must_use]
pub fn track_of(sequence: &Sequence, folder: EntityId) -> Option<usize> {
    folders(sequence)
        .into_iter()
        .find(|index| track_folder(&sequence.tracks[*index]) == Some(folder))
}

/// The animation folder `layer` is a cel of: the folder it is right in.
#[must_use]
pub fn cel_folder(arena: &Arena, layer: EntityId) -> Option<EntityId> {
    crate::doc::folder_of(arena, layer).filter(|folder| is_animation_folder(arena, *folder))
}

/// The cels of the animation folder `folder`: the layers right in it,
/// folders too (a folder cel), bottom first.
#[must_use]
pub fn cels(arena: &Arena, picture: EntityId, folder: EntityId) -> Vec<EntityId> {
    index::layers(arena, picture)
        .map(|info| info.id)
        .filter(|id| crate::doc::folder_of(arena, *id) == Some(folder))
        .collect()
}

/// The track that follows `layer`, including a drawing inside a folder cel.
#[must_use]
pub fn track_for_layer(arena: &Arena, sequence: &Sequence, layer: EntityId) -> Option<usize> {
    std::iter::once(layer)
        .chain(crate::doc::folders_around(arena, layer))
        .filter(|id| is_animation_folder(arena, *id))
        .find_map(|folder| track_of(sequence, folder))
}

/// `true` if track `track` may show `layer`: a track of an animation
/// folder shows only that folder's cels; a track without one (an older
/// project's) shows any layer.
#[must_use]
pub fn may_show(arena: &Arena, sequence: &Sequence, track: usize, layer: EntityId) -> bool {
    match sequence.tracks.get(track).and_then(track_folder) {
        Some(folder) => cel_folder(arena, layer) == Some(folder),
        None => true,
    }
}

/// A linked track follows its layer's current name, even after a rename.
#[must_use]
pub fn track_name(arena: &Arena, track: &Track) -> String {
    track_folder(track)
        .or_else(|| setup::track_layer(track))
        .and_then(|folder| arena.get_by_id(folder).ok())
        .map_or_else(|| track.name.clone(), |entity| entity.name().to_owned())
}

/// `sequence` with each folder track named as its folder is now (the
/// exposure sheet's columns).
#[must_use]
pub fn named(arena: &Arena, sequence: &Sequence) -> Sequence {
    let mut out = sequence.clone();
    for index in folders(sequence) {
        out.tracks[index].name = track_name(arena, &sequence.tracks[index]);
    }
    out
}

/// A linked animation track assembled in one pass from a file's exposure
/// keys. Each entry replaces any previous entry at its frame, including
/// explicit blank keys. Clip boundaries share the very same rounded time
/// even when a frame occupies a fractional number of flicks.
#[must_use]
pub fn exposure_track(
    name: &str,
    folder: EntityId,
    rate: Rate,
    length: u32,
    mut entries: Vec<(u32, Option<EntityId>)>,
) -> Track {
    let mut track = Track::new(name, CELS);
    track.properties.set(TRACK_FOLDER, Value::Entity(folder));
    entries.sort_by_key(|entry| entry.0);
    let clips = track.clips_mut();
    clips.reserve(entries.len());
    let mut keys = entries.into_iter().peekable();
    while let Some((frame, cel)) = keys.next() {
        if frame >= length {
            break;
        }
        let end = keys.peek().map_or(length, |k| k.0.min(length));
        if end == frame {
            continue;
        }
        let at = Time::from_frames(i64::from(frame), rate);
        let until = Time::from_frames(i64::from(end), rate);
        let mut clip = Clip::new(
            cel.unwrap_or(folder),
            at,
            Time(until.flicks() - at.flicks()),
        );
        if cel.is_none() {
            clip.properties.set(BLANK, true);
        }
        clips.push(clip);
    }
    track
}

/// `sequence` with a new animation folder track named `name` standing for
/// the folder `folder`.
#[must_use]
pub fn with_linked_folder(sequence: &Sequence, name: &str, folder: EntityId) -> Sequence {
    let mut out = with_folder(sequence, name);
    if let Some(track) = out.tracks.last_mut() {
        track.properties.set(TRACK_FOLDER, Value::Entity(folder));
    }
    out
}

/// A new animation folder entity named `name` at `order` in `picture`'s
/// stack, open, and its id.
fn spawn_folder(name: &str, order: OrderKey, picture: EntityId) -> (SpawnEntity, EntityId) {
    let folder = Entity::empty(name, sue_model::class::FOLDER)
        .with_property(crate::doc::OPEN, true)
        .with_property(ANIMATION, true);
    let id = folder.id();
    (
        SpawnEntity::new(folder).with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        id,
    )
}

/// `layer`, or the outermost animation folder around it when it is in
/// one: where a new folder or layer goes above, so it never lands among a
/// folder's cels.
#[must_use]
pub fn outside_animation(arena: &Arena, layer: Option<EntityId>) -> Option<EntityId> {
    let layer = layer?;
    Some(
        crate::doc::folders_around(arena, layer)
            .into_iter()
            .rev()
            .find(|folder| is_animation_folder(arena, *folder))
            .unwrap_or(layer),
    )
}

/// The edit that makes a new animation folder in `picture` right above
/// `near` (above the animation folder `near` is in, if any; on top when
/// `None`) with its timeline track, giving the picture a timeline first if
/// it has none. Returns the folder and its track.
#[must_use]
pub fn add_folder(
    arena: &Arena,
    picture: EntityId,
    near: Option<EntityId>,
) -> (Edit, EntityId, usize) {
    let (sequence, new) = match timeline(arena, picture) {
        Some(sequence) => (sequence.clone(), false),
        None => (Sequence::new(Rate::new(24, 1), MIX_RATE), true),
    };
    let name = folder_name(arena, picture);
    let order = crate::doc::key_above(arena, picture, outside_animation(arena, near));
    let (spawn, folder) = spawn_folder(&name, order, picture);
    let sequence = with_linked_folder(&sequence, &name, folder);
    let track = sequence.tracks.len() - 1;
    let mut edit = Edit::new(tr!("new-animation-folder"))
        .then(spawn)
        .then(SetExtension::set(picture, sequence));
    if new {
        edit = edit.then(SetProperty::new(picture, LENGTH, 24_i64));
    }
    (edit, folder, track)
}

/// The edit that puts `layer` in `folder` (`None`: in no folder), as
/// [`crate::doc::set_folder`] does. A cel leaving its animation folder
/// leaves a blank at each of its keys on every timeline.
#[must_use]
pub fn set_folder(arena: &Arena, layer: EntityId, folder: Option<EntityId>) -> Option<Edit> {
    let picture = sue_model::picture::picture_of(arena, layer)?;
    let edit = crate::doc::set_folder(arena, layer, folder)?;
    let mut block = vec![layer];
    if crate::doc::is_folder(arena, layer) {
        block.extend(crate::doc::members(arena, picture, layer));
    }
    layer_drop::with_timing(arena, picture, &[layer], &block, folder, edit)
}

/// Where a layer dropped on a row of the Layer palette goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropPlace {
    /// Right above the row's layer (or folder), in the folder it is in.
    Above,
    /// Below the row and all its contents, as a sibling in its parent.
    Below,
    /// Into the row's folder, as its top layer.
    Into,
}

/// The edit that drops `layer` (a folder with everything in it) onto the
/// Layer palette's row of `onto`: into a folder as its top layer, or
/// right above a layer, in that layer's folder. A cel dropped out of its
/// animation folder leaves its timeline ([`set_folder`]). `None` when it
/// would not move, or a folder would go inside itself.
#[must_use]
pub fn drop_layer(
    arena: &Arena,
    picture: EntityId,
    layer: EntityId,
    onto: EntityId,
) -> Option<Edit> {
    let place = if crate::doc::is_folder(arena, onto) {
        DropPlace::Into
    } else {
        DropPlace::Above
    };
    drop_layer_at(arena, picture, layer, onto, place)
}

/// The edit that removes the layer folder `folder` and every layer in it
/// and, for an animation folder, its timeline track.
#[must_use]
pub fn delete_folder(arena: &Arena, picture: EntityId, folder: EntityId) -> Edit {
    let edit = crate::doc::delete_folder(arena, picture, folder);
    let gone = crate::doc::with_members(arena, picture, &[folder]);
    cels::without_layers(arena, picture, &gone, edit).0
}

/// The edit that puts the cels of an older project's animation folders
/// (tracks that name no folder, from Sue 0.0.74 and before) into layer
/// folders of their own, as Clip Studio Paint keeps them: one animation
/// folder a track, named as the track, right above its top cel, holding
/// every cel its keys show that is in no folder yet. `None` when there is
/// nothing to gather.
#[must_use]
pub fn gather(arena: &Arena, picture: EntityId) -> Option<Edit> {
    let sequence = timeline(arena, picture)?;
    let loose: Vec<usize> = folders(sequence)
        .into_iter()
        .filter(|index| {
            track_folder(&sequence.tracks[*index])
                .is_none_or(|folder| !is_animation_folder(arena, folder))
        })
        .collect();
    if loose.is_empty() {
        return None;
    }
    let stack = crate::doc::layers(arena, picture);
    let mut top_key = stack.last().map(|info| info.order.clone());
    let mut taken = HashSet::new();
    let mut out = sequence.clone();
    let mut edit = Edit::new(tr!("gather-cels-into-animation-folders"));
    let mut found: Vec<(usize, Vec<&crate::doc::LayerInfo>)> = Vec::new();
    for index in loose {
        let keyed: HashSet<EntityId> = keys(&sequence.tracks[index], sequence.rate)
            .into_iter()
            .filter_map(|(_, cel)| cel)
            .collect();
        let cels: Vec<&crate::doc::LayerInfo> = stack
            .iter()
            .filter(|info| {
                keyed.contains(&info.id)
                    && !taken.contains(&info.id)
                    && crate::doc::folder_of(arena, info.id).is_none()
                    && !crate::doc::is_folder(arena, info.id)
            })
            .collect();
        taken.extend(cels.iter().map(|info| info.id));
        found.push((index, cels));
    }
    // Folders with cels first, so the empty ones go above them all.
    found.sort_by_key(|(_, cels)| cels.is_empty());
    for (index, cels) in found {
        let track = &sequence.tracks[index];
        // Right above its top cel, or on top of the stack.
        let order = match cels.last() {
            Some(top) => crate::doc::key_above(arena, picture, Some(top.id)),
            None => OrderKey::between(top_key.as_ref(), None),
        };
        if top_key.as_ref().is_none_or(|top| order > *top) {
            top_key = Some(order.clone());
        }
        let (spawn, folder) = spawn_folder(&track.name, order, picture);
        edit = edit.then(spawn);
        for cel in cels {
            edit = edit.then(Relate::new(Relation::new(folder, MEMBER, cel.id)));
        }
        out.tracks[index]
            .properties
            .set(TRACK_FOLDER, Value::Entity(folder));
    }
    Some(edit.then(SetExtension::set(picture, out)))
}

/// How the layers look at `frame`, as [`view`] has it, with every cel of
/// an animation folder that its track does not show at `frame` hidden too
/// (a cel put in a folder but never shown on the timeline).
#[must_use]
pub fn view_in(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    frame: u32,
    onion: Option<&Onion>,
) -> FrameView {
    index::Stack::new(arena, picture).view(sequence, frame, onion)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{Entity, ReversibleTransaction};

    #[test]
    fn light_table_places_move_and_turn_what_a_point_sees() {
        assert_eq!(place_map([0.0; 3], [100, 100]), None, "where it is");
        // Moved 10 across and 5 down: the canvas point (60, 55) sees the
        // layer's (50, 50).
        let moved = place_map([10.0, 5.0, 0.0], [100, 100]).unwrap();
        let see =
            |m: [f32; 6], x: f32, y: f32| [m[0] * x + m[1] * y + m[4], m[2] * x + m[3] * y + m[5]];
        let [x, y] = see(moved, 60.0, 55.0);
        assert!(
            (x - 50.0).abs() < 1e-4 && (y - 50.0).abs() < 1e-4,
            "{x} {y}"
        );
        // Turned a quarter about the middle: the middle stays.
        let turned = place_map([0.0, 0.0, 90.0], [100, 100]).unwrap();
        let [x, y] = see(turned, 50.0, 50.0);
        assert!((x - 50.0).abs() < 1e-4 && (y - 50.0).abs() < 1e-4);
        assert_eq!(place_text([1.5, -2.0, 30.0]), "1.5,-2,30");
    }

    #[test]
    fn a_light_table_place_scales_flips_and_reads_as_0_0_75_wrote_it() {
        // 0.0.75's three numbers read as they were, and write the same.
        let old = Place::parse("4,-2,15");
        assert_eq!(
            (old.dx, old.dy, old.degrees, old.scale, old.flip),
            (4.0, -2.0, 15.0, 1.0, false)
        );
        assert_eq!(old.text(), "4,-2,15");
        let new = Place {
            scale: 2.0,
            flip: true,
            ..old
        };
        assert_eq!(new.text(), "4,-2,15,2,1");
        assert_eq!(Place::parse(&new.text()), new);
        assert!(Place::parse("nonsense").is_still());
        assert!(
            Place::parse("1,2,3,0,0").is_still(),
            "a scale of nothing is refused"
        );
        // What a point sees is where it was put.
        let size = [100, 80];
        let see = |m: [f32; 6], [x, y]: [f32; 2]| {
            [m[0] * x + m[1] * y + m[4], m[2] * x + m[3] * y + m[5]]
        };
        for point in [[10.0, 20.0], [50.0, 40.0], [93.0, 7.0]] {
            let shown = new.forward(point, size);
            let back = see(new.map(size).unwrap(), shown);
            assert!(
                (back[0] - point[0]).abs() < 1e-3 && (back[1] - point[1]).abs() < 1e-3,
                "{back:?}"
            );
        }
        // Scaled twice about a point: that point stays, others go twice
        // as far.
        let still = Place::default();
        let about = [30.0, 30.0];
        let scaled = still.then(about, 0.0, 2.0, false, size);
        let kept = scaled.forward(about, size);
        assert!((kept[0] - 30.0).abs() < 1e-3 && (kept[1] - 30.0).abs() < 1e-3);
        let far = scaled.forward([40.0, 30.0], size);
        assert!((far[0] - 50.0).abs() < 1e-3, "{far:?}");
        // Turned a quarter about a point, then flipped about it.
        let turned = still.then(about, 90.0, 1.0, false, size);
        let moved = turned.forward([40.0, 30.0], size);
        assert!(
            (moved[0] - 30.0).abs() < 1e-3 && (moved[1] - 40.0).abs() < 1e-3,
            "{moved:?}"
        );
        let flipped = turned.then(about, 0.0, 1.0, true, size);
        let mirrored = flipped.forward([40.0, 30.0], size);
        assert!(
            (mirrored[0] - 30.0).abs() < 1e-3 && (mirrored[1] - 40.0).abs() < 1e-3,
            "{mirrored:?}"
        );
        let side = flipped.forward([30.0, 40.0], size);
        assert!(
            (side[0] - 40.0).abs() < 1e-3 && (side[1] - 30.0).abs() < 1e-3,
            "{side:?}"
        );
        // The old map is the same as before for a move and a turn.
        assert_eq!(
            place_map([10.0, 5.0, 0.0], [100, 100]),
            Place::parse("10,5,0").map([100, 100])
        );
    }

    #[test]
    fn the_exposure_sheet_shows_keys_holds_and_blanks() {
        let picture = EntityId::new();
        let (a, b) = (EntityId::new(), EntityId::new());
        let mut sequence = Sequence::new(Rate::new(12, 1), MIX_RATE);
        sequence = with_folder(&sequence, "A");
        let track = folders(&sequence)[0];
        sequence = assign(&sequence, track, 0, Some(a), picture, 6);
        sequence = assign(&sequence, track, 2, None, picture, 6);
        sequence = assign(&sequence, track, 4, Some(b), picture, 6);
        let column = sheet(&sequence.tracks[track], sequence.rate, 6);
        assert_eq!(
            column,
            vec![Some(Some(a)), None, Some(None), None, Some(Some(b)), None]
        );
    }

    #[test]
    fn a_movie_comes_in_as_cels_one_frame_each() {
        let mut arena = Arena::new();
        let (mut edit, picture) = crate::doc::create(&crate::doc::NewPicture {
            name: "Walk".to_owned(),
            width: 8,
            height: 8,
            ..crate::doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        // Three frames, the last a different size (fitted in).
        let frame = |w: u32, h: u32, shade: u8| {
            sue_core::RasterTile2D::from_bytes(
                w,
                h,
                sue_core::PixelFormat::Rgba8,
                [shade, 0, 0, 255].repeat((w * h) as usize),
            )
            .unwrap()
        };
        let frames = [frame(8, 8, 10), frame(8, 8, 20), frame(16, 8, 30)];
        let (mut edit, track) =
            import_frames(&arena, picture, None, "Clip", &frames, 12.0).unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap().clone();
        assert_eq!(fps(&sequence), 12.0);
        assert_eq!(length(&arena, picture), 3);
        let cels: Vec<EntityId> = (0..3)
            .filter_map(|f| cel_at(&sequence.tracks[track], sequence.rate, f))
            .collect();
        assert_eq!(cels.len(), 3);
        let folder = track_folder(&sequence.tracks[track]).expect("a folder of its own");
        assert_eq!(
            self::cels(&arena, picture, folder),
            cels,
            "the frames are in it"
        );
        let shade = |cel: EntityId, y: usize| {
            crate::doc::raster(&arena, cel).unwrap().bytes().unwrap()[y * 8 * 4]
        };
        assert_eq!(shade(cels[1], 4), 20);
        assert_eq!(shade(cels[2], 0), 0, "the wide frame is letterboxed");
        assert_eq!(shade(cels[2], 4), 30);
        edit.revert(&mut arena).unwrap();
        assert!(
            timeline(&arena, picture).is_none(),
            "undo takes it all away"
        );
    }

    #[test]
    fn trace_neighbors_skip_repeats_blanks_and_missing_drawings() {
        let (mut arena, picture) = small_picture();
        new_timeline(&arena, picture, 12, 16)
            .apply(&mut arena)
            .unwrap();
        let folder = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let [a, b, c] = [0, 3, 11].map(|frame| {
            let (mut edit, cel) = new_cel(&arena, picture, folder, frame).unwrap();
            edit.apply(&mut arena).unwrap();
            cel
        });
        let mut sequence = timeline(&arena, picture).unwrap().clone();
        let outside = crate::doc::layers(&arena, picture)[0].id;
        for (frame, cel) in [
            (2, None),
            (6, Some(b)),
            (7, None),
            (8, Some(EntityId::new())),
            (9, Some(outside)),
        ] {
            sequence = assign(&sequence, 0, frame, cel, picture, 16);
        }
        let neighbor = |frame, cel, next| adjacent_cel(&arena, &sequence, 0, frame, cel, next);
        assert_eq!(neighbor(5, b, false), Some(a));
        assert_eq!(neighbor(5, b, true), Some(c));
        assert_eq!(neighbor(6, b, false), Some(a));
        assert_eq!(neighbor(13, b, true), Some(c), "locked to b");
        assert_eq!(neighbor(1, a, false), None);
        assert_eq!(neighbor(13, c, true), None);
        assert_eq!(neighbor(5, EntityId::new(), true), None);
    }

    #[test]
    fn shifted_folder_replaces_an_onion_skin_and_leaves_the_frame_untouched() {
        use crate::composite::{RenderOptions, render_view};
        let (mut arena, picture) = small_picture();
        new_timeline(&arena, picture, 12, 4)
            .apply(&mut arena)
            .unwrap();
        let folder = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (mut first, ink) = new_cel(&arena, picture, folder, 0).unwrap();
        first.apply(&mut arena).unwrap();
        crate::doc::raster_mut(&mut arena, ink)
            .unwrap()
            .bytes_mut()
            .unwrap()[20..24]
            .copy_from_slice(&[255, 0, 0, 255]); // (1, 1)
        let (mut second, current) = new_cel(&arena, picture, folder, 2).unwrap();
        second.apply(&mut arena).unwrap();
        let (mut wrap, source) = crate::doc::new_folder(&arena, picture, Some(ink), true);
        wrap.apply(&mut arena).unwrap();
        let sequence = assign(
            timeline(&arena, picture).unwrap(),
            0,
            0,
            Some(source),
            picture,
            4,
        );
        set(picture, sequence, "Expose folder")
            .apply(&mut arena)
            .unwrap();
        register(current, source).apply(&mut arena).unwrap();
        let local = LightPlacement::read(&arena, Some(current), source).unwrap();
        let mut shift = shift_places(&arena, &[local], "Trace", |place| Place {
            dx: 1.0,
            ..place
        });
        shift.apply(&mut arena).unwrap();
        let pixel = |view: &FrameView, x| {
            render_view(
                &arena,
                picture,
                [x, 1, x + 1, 2],
                RenderOptions {
                    paper: false,
                    drafts: true,
                },
                Some(view),
            )
        };
        let refs = traced_on(&arena, current, LIGHT_TABLE, [4, 4]);
        for onion in [None, Some(Onion::default())] {
            let view = frame_view(&arena, picture, 2, onion.as_ref(), None)
                .unwrap()
                .with_light_folders(&arena, picture, &refs, 1.0, None);
            assert_eq!(view.onion.iter().filter(|skin| skin.cel == ink).count(), 1);
            assert_eq!(pixel(&view, 1)[3], 0, "no duplicate at the old position");
            assert_eq!(pixel(&view, 2), [255, 0, 0, 255]);
        }
        let original = frame_view(&arena, picture, 0, None, None).unwrap();
        assert_eq!(pixel(&original, 1), [255, 0, 0, 255]);
        assert_eq!(pixel(&original, 2)[3], 0);
        let current_frame = frame_view(&arena, picture, 2, None, None).unwrap();
        assert_eq!(pixel(&current_frame, 2)[3], 0);
        shift.revert(&mut arena).unwrap();
        assert_eq!(
            LightPlacement::read(&arena, Some(current), source),
            Some(local)
        );
    }

    #[test]
    fn separate_registrations_keep_their_places_across_a_general_shift_and_undo() {
        let (mut arena, picture) = small_picture();
        let layer = crate::doc::layers(&arena, picture).last().unwrap().id;
        let [a, b] = ["a", "b"].map(|name| {
            let entity = Entity::empty(name, "sue.layer");
            let id = entity.id();
            arena.insert_keep_id(entity).unwrap();
            id
        });
        // A link saved before individual placement lived on the link.
        arena.relate(Relation::new(a, LIGHT_TABLE, layer)).unwrap();
        arena
            .get_by_id_mut(layer)
            .unwrap()
            .properties_mut()
            .set(PLACE, "3,2,0");
        register(b, layer).apply(&mut arena).unwrap();
        register_general(picture, layer).apply(&mut arena).unwrap();
        let read = |arena: &Arena, cel| LightPlacement::read(arena, cel, layer).unwrap();
        let mut general = shift_places(&arena, &[read(&arena, None)], "General", |p| Place {
            dx: 9.0,
            ..p
        });
        general.apply(&mut arena).unwrap();
        assert_eq!(read(&arena, None).place.dx, 9.0);
        assert_eq!(read(&arena, Some(a)).place.dx, 3.0);
        assert!(read(&arena, Some(b)).place.is_still());
        let mut local = shift_places(&arena, &[read(&arena, Some(b))], "Local", |p| Place {
            dx: -4.0,
            ..p
        });
        local.apply(&mut arena).unwrap();
        assert_eq!(read(&arena, Some(b)).place.dx, -4.0);
        assert_eq!(read(&arena, Some(a)).place.dx, 3.0);
        assert_eq!(read(&arena, None).place.dx, 9.0);
        local.revert(&mut arena).unwrap();
        general.revert(&mut arena).unwrap();
        assert_eq!(
            arena
                .get_by_id(layer)
                .unwrap()
                .property(PLACE)
                .and_then(Value::as_str),
            Some("3,2,0")
        );
        assert!(
            arena
                .relations()
                .get(a, LIGHT_TABLE, layer)
                .unwrap()
                .properties
                .get(PLACE)
                .is_none()
        );
    }

    #[test]
    fn audio_tracks_import_move_mix_and_go() {
        let mut arena = Arena::new();
        let entity = Entity::empty("Walk", sue_model::class::IMAGE);
        let id = entity.id();
        arena.insert(entity);
        let mut edit = new_timeline(&arena, id, 24, 48);
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, id).unwrap().clone();
        // Half a second of a steady tone at 24 kHz, from frame 12.
        let tone = sue_core::PCMFloat1D::new(24_000, 1, vec![0.25; 12_000]).unwrap();
        let (mut edit, sound) = add_audio(id, &sequence, "Tone", tone, 12);
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, id).unwrap().clone();
        assert_eq!(audio_tracks(&sequence).len(), 1);
        assert_eq!(folders(&sequence).len(), 1, "the folders stay");
        assert!(arena.get_by_id(sound).is_ok(), "the sound is an entity");
        let mixed = mix(&arena, &sequence).unwrap();
        assert_eq!((mixed.sample_rate(), mixed.channels()), (MIX_RATE, 2));
        let at = |pcm: &sue_core::PCMFloat1D, seconds: f64| {
            pcm.samples()[(seconds * f64::from(MIX_RATE)) as usize * 2]
        };
        assert_eq!(at(&mixed, 0.25), 0.0, "silent before frame 12");
        assert!(
            (at(&mixed, 0.75) - 0.25).abs() < 1e-3,
            "the tone from half a second"
        );
        // Moved to frame 0 it starts at once; muted or gone, silence.
        let track = audio_tracks(&sequence)[0];
        let place = (track, sequence.tracks[track].clips()[0].id);
        let start = audio::clips::Op::Move {
            track,
            start: Time::ZERO,
        };
        let (moved, _) = audio::clips::change(&arena, &sequence, place, start).unwrap();
        assert!((at(&mix(&arena, &moved).unwrap(), 0.25) - 0.25).abs() < 1e-3);
        let gone = without_track(&sequence, track);
        assert!(mix(&arena, &gone).is_none());
        edit.revert(&mut arena).unwrap();
        assert!(arena.get_by_id(sound).is_err(), "undo takes it away");
    }

    #[test]
    fn edit_timeline_keeps_keys_on_their_frames() {
        let mut arena = Arena::new();
        let entity = Entity::empty("Walk", sue_model::class::IMAGE);
        let id = entity.id();
        arena.insert(entity);
        let mut edit = new_timeline(&arena, id, 12, 24);
        edit.apply(&mut arena).unwrap();
        let mut sequence = timeline(&arena, id).unwrap().clone();
        let (one, two, three) = (EntityId::new(), EntityId::new(), EntityId::new());
        sequence = assign(&sequence, 0, 0, Some(one), id, 24);
        sequence = assign(&sequence, 0, 6, Some(two), id, 24);
        sequence = assign(&sequence, 0, 20, Some(three), id, 24);
        let mut set_it = set(id, sequence, "Keys");
        set_it.apply(&mut arena).unwrap();
        // 24 frames a second, 12 frames long: the keys stay at frames 0
        // and 6; the one at 20 is past the end.
        let mut edit = edit_timeline(&arena, id, 24, 12).unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, id).unwrap();
        assert_eq!(fps(sequence), 24.0);
        assert_eq!(length(&arena, id), 12);
        assert_eq!(
            keys(&sequence.tracks[0], sequence.rate),
            vec![(0, Some(one)), (6, Some(two))]
        );
        edit.revert(&mut arena).unwrap();
        assert_eq!(length(&arena, id), 24, "undone");
    }

    #[test]
    fn fractional_rate_edits_preserve_cel_and_visual_frame_edges_and_audio_time() {
        let mut arena = Arena::new();
        let page = Entity::empty("Shot", sue_model::class::IMAGE);
        let picture = page.id();
        arena.insert(page);
        let old = Rate::new(13, 1);
        let target = Rate::FPS_23_976;
        new_timeline_at_rate(&arena, picture, old, 60)
            .apply(&mut arena)
            .unwrap();
        let first = EntityId::new();
        let seq = timeline(&arena, picture).unwrap();
        let mut seq = assign(seq, 0, 5, Some(first), picture, 60);
        let mut layer = setup::layer_track("Trim", first, old, 60);
        let clip = &mut layer.clips_mut()[0];
        clip.start = Time::from_frames(5, old);
        clip.duration = Time::from_frames(34, old) - clip.start;
        seq.tracks.push(layer);
        seq.tracks
            .push(setup::camera_track("Camera", EntityId::new(), old, 60));
        let mut audio = Track::new("Voice", AUDIO);
        audio.insert(Clip::new(
            EntityId::new(),
            Time::from_samples(125, MIX_RATE),
            Time::from_seconds(2.0),
        ));
        seq.tracks.push(audio);
        set(picture, seq.clone(), "Clips")
            .apply(&mut arena)
            .unwrap();
        assert!(edit_timeline_at_rate(&arena, picture, old, 60).is_none());
        let mut edit = edit_timeline_at_rate(&arena, picture, target, 60).unwrap();
        edit.apply(&mut arena).unwrap();
        let changed = timeline(&arena, picture).unwrap();
        assert_eq!(changed.rate, target);
        assert_eq!(keys(&changed.tracks[0], target), [(5, Some(first))]);
        let trimmed = &changed.tracks[1].clips()[0];
        assert_eq!(trimmed.start, Time::from_frames(5, target));
        assert_eq!(trimmed.end(), Time::from_frames(34, target));
        assert_eq!(
            changed.tracks[2].clips()[0].end(),
            Time::from_frames(60, target)
        );
        assert_eq!(changed.tracks[3], seq.tracks[3]);
        edit.revert(&mut arena).unwrap();
        assert_eq!(timeline(&arena, picture), Some(&seq));
    }

    #[test]
    fn resizing_without_a_rate_change_keeps_full_layers_and_cameras_in_step() {
        let mut arena = Arena::new();
        let page = Entity::empty("Shot", sue_model::class::IMAGE);
        let picture = page.id();
        arena.insert(page);
        let rate = Rate::FPS_23_976;
        new_timeline_at_rate(&arena, picture, rate, 24)
            .apply(&mut arena)
            .unwrap();
        let layer = EntityId::new();
        let mut seq = Sequence::new(rate, MIX_RATE);
        seq.tracks.push(setup::layer_track("Full", layer, rate, 24));
        seq.tracks
            .push(setup::camera_track("Camera", EntityId::new(), rate, 24));
        seq.tracks
            .push(setup::layer_track("Trim out", EntityId::new(), rate, 11));
        let mut trim = setup::camera_track("Trim in", EntityId::new(), rate, 24);
        let clip = &mut trim.clips_mut()[0];
        let start = Time::from_frames(2, rate);
        clip.duration = clip.end() - start;
        clip.start = start;
        seq.tracks.push(trim);
        let mut audio = Track::new("Voice", AUDIO);
        audio.insert(Clip::new(
            EntityId::new(),
            Time::ZERO,
            Time::from_frames(24, rate),
        ));
        seq.tracks.push(audio);
        set(picture, seq.clone(), "Clips")
            .apply(&mut arena)
            .unwrap();
        for length in [48, 12] {
            let mut edit = edit_timeline_at_rate(&arena, picture, rate, length).unwrap();
            edit.apply(&mut arena).unwrap();
            let changed = timeline(&arena, picture).unwrap();
            for track in &changed.tracks[..2] {
                assert_eq!(
                    track.clips()[0].end(),
                    Time::from_frames(i64::from(length), rate)
                );
            }
            assert!(!setup::off_clip(changed, length - 1).contains(&layer));
            assert!(setup::off_clip(changed, length).contains(&layer));
            assert_eq!(&changed.tracks[2..], &seq.tracks[2..]);
            edit.revert(&mut arena).unwrap();
            assert_eq!(timeline(&arena, picture), Some(&seq));
        }
    }

    #[test]
    fn a_one_flick_trim_stays_after_the_frame_sample_at_a_faster_rate() {
        let old = Rate::FPS_23_976;
        let new = Rate::FPS_59_94;
        let late = EntityId::new();
        let exact = EntityId::new();
        let mut seq = Sequence::new(old, MIX_RATE);
        for (id, offset) in [(late, Time(1)), (exact, Time::ZERO)] {
            let mut track = setup::layer_track("Trim", id, old, 12);
            let clip = &mut track.clips_mut()[0];
            clip.start = Time::from_frames(5, old) + offset;
            clip.duration = Time::from_frames(8, old) + offset - clip.start;
            seq.tracks.push(track);
        }
        assert_eq!(setup::off_clip(&seq, 5), [late]);
        assert_eq!(setup::off_clip(&seq, 8), [exact]);
        let mut changed = retimed(&seq, new, 12);
        motion::retime_visual_clips(&mut changed, old, 12, 12);
        for frame in 0..12 {
            assert_eq!(
                setup::off_clip(&changed, frame),
                setup::off_clip(&seq, frame)
            );
        }
        for (track, offset) in changed.tracks.iter().zip([Time(1), Time::ZERO]) {
            let clip = &track.clips()[0];
            assert_eq!(clip.start, Time::from_frames(5, new) + offset);
            assert_eq!(clip.end(), Time::from_frames(8, new) + offset);
        }
    }

    #[test]
    fn timeline_writers_bound_the_stored_length_to_the_playable_range() {
        let mut arena = Arena::new();
        let page = Entity::empty("Shot", sue_model::class::IMAGE);
        let picture = page.id();
        arena.insert(page);
        let rate = Rate::FPS_59_94;
        let check = |arena: &Arena, expected: u32| {
            let raw = arena
                .get_by_id(picture)
                .unwrap()
                .property(LENGTH)
                .and_then(Value::as_i64);
            assert_eq!(raw, Some(i64::from(expected)));
            assert_eq!(length(arena, picture), expected);
        };
        new_timeline_at_rate(&arena, picture, rate, 108_000)
            .apply(&mut arena)
            .unwrap();
        check(&arena, MAX_TIMELINE_FRAMES);
        edit_timeline_at_rate(&arena, picture, rate, 0)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        check(&arena, 1);
        edit_timeline_at_rate(&arena, picture, rate, u32::MAX)
            .unwrap()
            .apply(&mut arena)
            .unwrap();
        check(&arena, MAX_TIMELINE_FRAMES);
        setup::create_timeline_at_rate(
            &arena,
            picture,
            rate,
            108_000,
            &setup::Settings::named("New"),
        )
        .apply(&mut arena)
        .unwrap();
        check(&arena, MAX_TIMELINE_FRAMES);
    }

    #[test]
    fn onion_skin_settings_show_as_many_cels_as_asked_fading_away() {
        let mut arena = Arena::new();
        let entity = Entity::empty("Walk", sue_model::class::IMAGE);
        let id = entity.id();
        arena.insert(entity);
        let mut edit = new_timeline(&arena, id, 12, 12);
        edit.apply(&mut arena).unwrap();
        let mut sequence = timeline(&arena, id).unwrap().clone();
        let layer = |arena: &mut Arena| {
            let entity = Entity::empty("Cel", "sue.layer");
            let id = entity.id();
            arena.insert_keep_id(entity).unwrap();
            id
        };
        let cels: Vec<EntityId> = (0..6).map(|_| layer(&mut arena)).collect();
        for (index, cel) in cels.iter().enumerate() {
            sequence = assign(&sequence, 0, index as u32 * 2, Some(*cel), id, 12);
        }
        // At cel 3 (frame 6): two before and one after, fading by a step.
        let onion = Onion {
            before: 2,
            after: 1,
            mode: 1,
            opacity: Some((0.6, 0.2)),
            ..Onion::default()
        };
        let at = view(&sequence, 6, Some(&onion));
        let shown: Vec<(EntityId, f32)> = at
            .onion
            .iter()
            .map(|skin| (skin.cel, skin.opacity))
            .collect();
        assert_eq!(shown.len(), 3);
        assert_eq!(shown[0].0, cels[2]);
        assert!((shown[0].1 - 0.6).abs() < 1e-6);
        assert_eq!(shown[1].0, cels[1]);
        assert!((shown[1].1 - 0.4).abs() < 1e-6, "one step fainter");
        assert_eq!(shown[2].0, cels[4]);
        assert!(
            at.onion.iter().all(|skin| (skin.tint - 0.5).abs() < 1e-6),
            "half color"
        );
        // The settings read back from their text, and none shows fully.
        assert_eq!(Onion::from_text(&onion.to_text()), Some(onion));
        let full = Onion {
            opacity: None,
            ..onion
        };
        assert_eq!(Onion::from_text(&full.to_text()), Some(full));
        assert_eq!(full.opacity_at(3), 1.0);
        // A light table shows its layers in their own colors.
        let reference = layer(&mut arena);
        let traced = view(&sequence, 6, None).with_light_table(
            &[Traced {
                layer: reference,
                place: None,
                only: false,
                opacity: 1.0,
                mode: EntryMode::Table,
            }],
            0.5,
            None,
        );
        assert_eq!(traced.onion.len(), 1);
        assert_eq!(traced.onion[0].tint, 0.0);
        let mut put = register(cels[3], reference);
        put.apply(&mut arena).unwrap();
        assert_eq!(light_table(&arena, cels[3]), vec![reference]);
        let mut off = deregister(cels[3], &[reference]);
        off.apply(&mut arena).unwrap();
        assert!(light_table(&arena, cels[3]).is_empty());
        off.revert(&mut arena).unwrap();
        assert_eq!(
            light_table(&arena, cels[3]),
            vec![reference],
            "and back on undo"
        );
    }

    #[test]
    fn folders_show_one_cel_at_a_time_with_onion_skin() {
        let mut arena = Arena::new();
        let picture = Entity::empty("Walk", sue_model::class::IMAGE);
        let id = picture.id();
        arena.insert(picture);
        let mut edit = new_timeline(&arena, id, 12, 8);
        edit.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, id).unwrap().clone();
        assert_eq!(fps(&sequence), 12.0);
        assert_eq!(length(&arena, id), 8);
        assert_eq!(folders(&sequence), vec![0]);
        // Cels 1 at frame 0, 2 at frame 3, blank at frame 6.
        let (one, two) = (EntityId::new(), EntityId::new());
        let sequence = assign(&sequence, 0, 0, Some(one), id, 8);
        let sequence = assign(&sequence, 0, 3, Some(two), id, 8);
        let sequence = assign(&sequence, 0, 6, None, id, 8);
        let track = &sequence.tracks[0];
        assert_eq!(cel_at(track, sequence.rate, 2), Some(one));
        assert_eq!(cel_at(track, sequence.rate, 3), Some(two));
        assert_eq!(cel_at(track, sequence.rate, 7), None, "blank");
        assert_eq!(
            track.clips()[0].duration,
            Time::from_frames(3, sequence.rate)
        );
        let at = view(&sequence, 1, None);
        assert!(at.hidden.contains(&two) && !at.hidden.contains(&one));
        // Onion skin: the next cel shows faintly in green.
        let onion = Onion::default();
        let at = view(&sequence, 1, Some(&onion));
        assert_eq!(at.onion.len(), 1);
        assert_eq!(at.onion[0].cel, two);
        assert_eq!(at.onion[0].color, [0.0, 1.0, 0.0]);
        assert!((at.onion[0].opacity - 0.8).abs() < 1e-6);
        // Insert a frame at 1: later keys move one on; deleting moves back.
        let longer = shift(&sequence, 1, 1, 9);
        assert_eq!(cel_at(&longer.tracks[0], longer.rate, 3), Some(one));
        assert_eq!(cel_at(&longer.tracks[0], longer.rate, 4), Some(two));
        let back = shift(&longer, 1, -1, 8);
        assert_eq!(
            keys(&back.tracks[0], back.rate),
            keys(&sequence.tracks[0], sequence.rate)
        );
        let fewer = unassign(&sequence, 0, 3, 8);
        assert_eq!(cel_at(&fewer.tracks[0], fewer.rate, 4), Some(one));
        // A second folder.
        assert_eq!(folders(&with_folder(&sequence, "Folder 2")).len(), 2);
    }

    #[test]
    fn a_timeline_saves_with_its_picture() {
        let mut arena = Arena::new();
        let picture = Entity::empty("Walk", sue_model::class::IMAGE);
        let id = picture.id();
        arena.insert(picture);
        let mut edit = new_timeline(&arena, id, 24, 12);
        edit.apply(&mut arena).unwrap();
        let cel = EntityId::new();
        let sequence = assign(timeline(&arena, id).unwrap(), 0, 5, Some(cel), id, 12);
        let mut edit = set(id, sequence.clone(), "Assign");
        edit.apply(&mut arena).unwrap();
        let mut file = sue_core::SueFile::new();
        file.set_arena(&arena);
        let loaded = sue_core::SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(timeline(&loaded, id), Some(&sequence));
    }

    /// A small picture (paper and one layer) in a fresh arena.
    fn small_picture() -> (Arena, EntityId) {
        let mut arena = Arena::new();
        let (mut edit, picture) = crate::doc::create(&crate::doc::NewPicture {
            name: "Walk".to_owned(),
            width: 4,
            height: 4,
            ..crate::doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        (arena, picture)
    }

    /// What undo must bring back: the stack, every folder membership and
    /// the timeline.
    fn state(arena: &Arena, picture: EntityId) -> (Vec<(EntityId, String)>, Vec<Relation>, String) {
        let stack = crate::doc::layers(arena, picture)
            .into_iter()
            .map(|info| (info.id, info.order.as_str().to_owned()))
            .collect();
        let mut members: Vec<Relation> = arena
            .relations()
            .iter()
            .filter(|relation| relation.kind == MEMBER)
            .collect();
        members.sort_by_key(|relation| (relation.from, relation.to));
        (stack, members, format!("{:?}", timeline(arena, picture)))
    }

    #[test]
    fn animation_folders_are_layer_folders_holding_their_cels() {
        let (mut arena, picture) = small_picture();
        let before = state(&arena, picture);
        let mut made = new_timeline(&arena, picture, 12, 6);
        made.apply(&mut arena).unwrap();
        let sequence = timeline(&arena, picture).unwrap().clone();
        let one = track_folder(&sequence.tracks[0]).expect("the track names its folder");
        assert!(is_animation_folder(&arena, one));
        assert_eq!(track_of(&sequence, one), Some(0));
        let stack = crate::doc::layers(&arena, picture);
        assert_eq!(stack.last().map(|info| info.id), Some(one), "on top");
        // New Animation Cel: a layer inside the folder, shown from the
        // frame it was made on.
        let (mut first, a) = new_cel(&arena, picture, one, 0).unwrap();
        first.apply(&mut arena).unwrap();
        let (mut second, b) = new_cel(&arena, picture, one, 3).unwrap();
        second.apply(&mut arena).unwrap();
        assert_eq!(cels(&arena, picture, one), vec![a, b], "bottom first");
        assert_eq!(cel_folder(&arena, a), Some(one));
        assert_eq!(arena.get_by_id(b).unwrap().name(), "2");
        let stack: Vec<EntityId> = crate::doc::layers(&arena, picture)
            .into_iter()
            .map(|info| info.id)
            .collect();
        assert_eq!(
            &stack[stack.len() - 3..],
            &[a, b, one],
            "under their folder"
        );
        let sequence = timeline(&arena, picture).unwrap().clone();
        assert_eq!(cel_at(&sequence.tracks[0], sequence.rate, 1), Some(a));
        assert_eq!(cel_at(&sequence.tracks[0], sequence.rate, 4), Some(b));
        // A second folder: its own track and its own cels.
        let (mut folder, two, track) = add_folder(&arena, picture, Some(a));
        folder.apply(&mut arena).unwrap();
        assert_eq!(track, 1);
        let stack: Vec<EntityId> = crate::doc::layers(&arena, picture)
            .into_iter()
            .map(|info| info.id)
            .collect();
        assert_eq!(
            stack.last(),
            Some(&two),
            "above the first folder, not among its cels"
        );
        let (mut third, c) = new_cel(&arena, picture, two, 0).unwrap();
        third.apply(&mut arena).unwrap();
        assert_eq!(
            arena.get_by_id(c).unwrap().name(),
            "1",
            "each folder counts its own"
        );
        let sequence = timeline(&arena, picture).unwrap().clone();
        assert_eq!(track_for_layer(&arena, &sequence, c), Some(1));
        assert_eq!(track_for_layer(&arena, &sequence, one), Some(0));
        assert!(may_show(&arena, &sequence, 1, c) && !may_show(&arena, &sequence, 1, a));
        // A cel in a folder that its track does not show at the frame is
        // hidden, even one the timeline never showed.
        let (spawn, d) =
            crate::doc::add_raster_layer(&arena, picture, None, "4".into(), None).unwrap();
        let mut loose = Edit::new("Loose")
            .then(spawn)
            .then(Relate::new(Relation::new(one, MEMBER, d)));
        loose.apply(&mut arena).unwrap();
        let at = view_in(&arena, picture, &sequence, 1, None);
        assert!(!at.hidden.contains(&a) && at.hidden.contains(&b) && at.hidden.contains(&d));
        assert!(!at.hidden.contains(&c));
        // Deleting a folder takes its track; undo, all of it, step by step.
        let mut gone = delete_folder(&arena, picture, two);
        gone.apply(&mut arena).unwrap();
        assert_eq!(folders(timeline(&arena, picture).unwrap()).len(), 1);
        for edit in [
            &mut gone,
            &mut loose,
            &mut third,
            &mut folder,
            &mut second,
            &mut first,
            &mut made,
        ] {
            edit.revert(&mut arena).unwrap();
        }
        assert_eq!(state(&arena, picture), before);
    }

    #[test]
    fn folder_steps_keep_paper_at_the_bottom_and_cross_nested_edges_once() {
        use crate::doc;
        use LayerShift::{Back, By, Down, Front, Up};
        let (mut arena, picture) = small_picture();
        let stack = doc::layers(&arena, picture);
        let (paper, layer) = (stack[0].id, stack[1].id);
        let (mut make, folder) = doc::new_folder(&arena, picture, None, false);
        make.apply(&mut arena).unwrap();
        let (mut make, inner) = doc::new_folder(&arena, picture, Some(folder), false);
        make.apply(&mut arena).unwrap();
        assert_eq!(sibling_position(&arena, picture, folder), Some((None, 1)));
        assert_eq!(
            sibling_position(&arena, picture, inner),
            Some((Some(folder), 0))
        );
        assert!(shift_layer(&arena, picture, paper, Front).is_none());
        assert!(shift_layer(&arena, picture, layer, Back).is_none());
        let before = state(&arena, picture);
        let ids = |arena: &Arena| {
            doc::layers(arena, picture)
                .iter()
                .map(|v| v.id)
                .collect::<Vec<_>>()
        };
        for by in [Down, Back, By(i64::MIN)] {
            let mut move_it = shift_layer(&arena, picture, folder, by).unwrap();
            move_it.apply(&mut arena).unwrap();
            assert_eq!(ids(&arena), [paper, inner, folder, layer]);
            for reset in [Up, Front, By(i64::MAX)] {
                let mut edit = shift_layer(&arena, picture, folder, reset).unwrap();
                edit.apply(&mut arena).unwrap();
                assert_eq!(ids(&arena), [paper, layer, inner, folder]);
                edit.revert(&mut arena).unwrap();
            }
            move_it.revert(&mut arena).unwrap();
            assert_eq!(state(&arena, picture), before);
        }
        // A step from below reaches the outer group before the inner
        // one, including when the inner group is the lowest row.
        let mut history = Vec::new();
        for (by, parent) in [
            (Up, Some(folder)),
            (Up, Some(inner)),
            (Up, Some(folder)),
            (Up, None),
            (Down, Some(folder)),
            (Down, Some(inner)),
            (Down, Some(folder)),
            (Down, None),
        ] {
            let mut edit = shift_layer(&arena, picture, layer, by).unwrap();
            edit.apply(&mut arena).unwrap();
            assert_eq!(doc::folder_of(&arena, layer), parent);
            history.push(edit);
        }
        assert_eq!(ids(&arena), [paper, layer, inner, folder]);
        for edit in history.iter_mut().rev() {
            edit.revert(&mut arena).unwrap();
        }
        assert_eq!(state(&arena, picture), before);
    }

    #[test]
    fn dropping_below_a_folder_preserves_drawings_and_places_the_whole_stack_behind_it() {
        use crate::doc;
        let (mut arena, picture) = small_picture();
        new_timeline(&arena, picture, 12, 10)
            .apply(&mut arena)
            .unwrap();
        let neck = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (mut edit, a) = new_cel(&arena, picture, neck, 0).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, b) = new_cel(&arena, picture, neck, 4).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut add, hair, _) = add_folder(&arena, picture, None);
        add.apply(&mut arena).unwrap();
        let (mut cel, c) = new_cel(&arena, picture, hair, 0).unwrap();
        cel.apply(&mut arena).unwrap();
        let seq = timeline(&arena, picture).unwrap();
        let i = track_of(seq, hair).unwrap();
        let seq = assign(seq, i, 3, None, picture, 10);
        set(picture, assign(&seq, i, 7, Some(c), picture, 10), "Reuse")
            .apply(&mut arena)
            .unwrap();
        let before = state(&arena, picture);
        assert!(contains_animation_folder(&arena, picture, hair));
        assert!(!contains_animation_folder(&arena, picture, c));
        assert!(drop_layer_at(&arena, picture, hair, neck, DropPlace::Into).is_none());
        assert!(drop_layer_at(&arena, picture, hair, a, DropPlace::Above).is_none());
        let mut edit = drop_layer_at(&arena, picture, hair, neck, DropPlace::Below).unwrap();
        edit.apply(&mut arena).unwrap();
        let after = state(&arena, picture);
        assert_eq!(after.1, before.1);
        assert_eq!(after.2, before.2);
        let at = |id| after.0.iter().position(|(layer, _)| *layer == id).unwrap();
        assert!(at(c) < at(hair));
        assert_eq!(at(hair) + 1, at(a).min(at(b)));
        assert!(at(a).max(at(b)) < at(neck));
        assert_eq!(doc::folder_of(&arena, hair), None);
        assert!(drop_layer_at(&arena, picture, hair, neck, DropPlace::Below).is_none());
        edit.revert(&mut arena).unwrap();
        assert_eq!(before, state(&arena, picture));
        // All menu commands and relative moves must keep the entire
        // neighboring track together in either direction.
        assert!(shift_layer(&arena, picture, c, LayerShift::Down).is_none());
        assert!(shift_layer(&arena, picture, c, LayerShift::Up).is_none());
        for by in [LayerShift::Down, LayerShift::By(-1)] {
            let mut pass = shift_layer(&arena, picture, hair, by).unwrap();
            pass.apply(&mut arena).unwrap();
            assert_eq!(state(&arena, picture), after);
            let mut up = shift_layer(&arena, picture, hair, LayerShift::Up).unwrap();
            up.apply(&mut arena).unwrap();
            let ids = |s: &[(EntityId, String)]| s.iter().map(|r| r.0).collect::<Vec<_>>();
            assert_eq!(ids(&state(&arena, picture).0), ids(&before.0));
            up.revert(&mut arena).unwrap();
            pass.revert(&mut arena).unwrap();
            assert_eq!(state(&arena, picture), before);
        }
        edit.apply(&mut arena).unwrap();
        assert_eq!(after, state(&arena, picture));
    }

    #[test]
    fn a_wrapper_can_collect_tracks_but_cannot_become_a_drawing_on_another_track() {
        use crate::doc;
        let (mut arena, picture) = small_picture();
        new_timeline(&arena, picture, 12, 6)
            .apply(&mut arena)
            .unwrap();
        let face = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (mut add, hair, _) = add_folder(&arena, picture, None);
        add.apply(&mut arena).unwrap();
        let (mut create, group) = doc::new_folder(&arena, picture, None, false);
        create.apply(&mut arena).unwrap();
        let before = state(&arena, picture);
        let mut enter = drop_layer_at(&arena, picture, hair, group, DropPlace::Into).unwrap();
        enter.apply(&mut arena).unwrap();
        assert_eq!(doc::folder_of(&arena, hair), Some(group));
        assert!(contains_animation_folder(&arena, picture, group));
        assert!(drop_layer_at(&arena, picture, group, face, DropPlace::Into).is_none());
        assert!(drop_layer_at(&arena, picture, group, hair, DropPlace::Below).is_none());
        let mut join = drop_layer_at(&arena, picture, face, hair, DropPlace::Below).unwrap();
        join.apply(&mut arena).unwrap();
        assert_eq!(doc::folder_of(&arena, face), Some(group));
        assert_eq!(doc::members(&arena, picture, group), [face, hair]);
        join.revert(&mut arena).unwrap();
        enter.revert(&mut arena).unwrap();
        assert_eq!(before, state(&arena, picture));
    }

    #[test]
    fn cels_dragged_in_and_out_of_animation_folders() {
        let (mut arena, picture) = small_picture();
        let mut made = new_timeline(&arena, picture, 12, 6);
        made.apply(&mut arena).unwrap();
        let folder = track_folder(&timeline(&arena, picture).unwrap().tracks[0]).unwrap();
        let (mut edit, cel) = new_cel(&arena, picture, folder, 0).unwrap();
        edit.apply(&mut arena).unwrap();
        let layer = crate::doc::layers(&arena, picture)
            .into_iter()
            .find(|info| info.kind == sue_model::picture::LayerKind::Raster && info.id != cel)
            .unwrap()
            .id;
        let before = state(&arena, picture);
        // Out onto the plain layer: out of the folder, its key blank.
        let mut out = drop_layer(&arena, picture, cel, layer).unwrap();
        out.apply(&mut arena).unwrap();
        assert_eq!(crate::doc::folder_of(&arena, cel), None);
        let sequence = timeline(&arena, picture).unwrap();
        assert_eq!(keys(&sequence.tracks[0], sequence.rate), vec![(0, None)]);
        let stack: Vec<EntityId> = crate::doc::layers(&arena, picture)
            .into_iter()
            .map(|info| info.id)
            .collect();
        let at = |id: EntityId| stack.iter().position(|known| *known == id).unwrap();
        assert_eq!(at(cel), at(layer) + 1, "right above the layer");
        out.revert(&mut arena).unwrap();
        assert_eq!(state(&arena, picture), before, "undo puts it back");
        // The plain layer onto the folder: in, as its top layer.
        let mut into = drop_layer(&arena, picture, layer, folder).unwrap();
        into.apply(&mut arena).unwrap();
        assert_eq!(cels(&arena, picture, folder), vec![cel, layer]);
        // A folder never goes inside itself.
        assert!(drop_layer(&arena, picture, folder, layer).is_none());
        into.revert(&mut arena).unwrap();
        assert_eq!(state(&arena, picture), before);
    }

    #[test]
    fn projects_from_0_0_74_open_and_gather_their_cels() {
        // Sue 0.0.74 kept an animation folder as a timeline track only,
        // its cels loose in the layer stack.
        let (mut arena, picture) = small_picture();
        let (spawns, cels) = crate::doc::add_layers_pixels(
            &arena,
            picture,
            None,
            (1..=3)
                .map(|n| {
                    (
                        n.to_string(),
                        sue_core::RasterTile2D::new(4, 4, sue_core::PixelFormat::Rgba8).unwrap(),
                    )
                })
                .collect(),
        )
        .unwrap();
        let mut sequence = with_folder(
            &with_folder(&Sequence::new(Rate::new(12, 1), MIX_RATE), "Body"),
            "Empty",
        );
        for (frame, cel) in cels.iter().enumerate() {
            sequence = assign(&sequence, 0, frame as u32 * 2, Some(*cel), picture, 6);
        }
        let mut old = Edit::new("0.0.74")
            .then(SetExtension::set(picture, sequence))
            .then(SetProperty::new(picture, LENGTH, 6_i64));
        for spawn in spawns {
            old = old.then(spawn);
        }
        old.apply(&mut arena).unwrap();
        let mut file = sue_core::SueFile::new();
        file.set_arena(&arena);
        let mut loaded = sue_core::SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        // It opens and plays as it did.
        let sequence = timeline(&loaded, picture).unwrap().clone();
        assert!(
            sequence
                .tracks
                .iter()
                .all(|track| track_folder(track).is_none())
        );
        let played = |arena: &Arena, sequence: &Sequence| {
            (0..6)
                .map(|frame| {
                    let mut hidden: Vec<EntityId> = view_in(arena, picture, sequence, frame, None)
                        .hidden
                        .into_iter()
                        .collect();
                    hidden.sort();
                    hidden
                })
                .collect::<Vec<_>>()
        };
        let before_play = played(&loaded, &sequence);
        let before = state(&loaded, picture);
        // Gathered: one folder a track, named as it, holding its cels.
        let mut gathered = gather(&loaded, picture).expect("something to gather");
        gathered.apply(&mut loaded).unwrap();
        let sequence = timeline(&loaded, picture).unwrap().clone();
        let body = track_folder(&sequence.tracks[0]).unwrap();
        let empty = track_folder(&sequence.tracks[1]).unwrap();
        assert!(is_animation_folder(&loaded, body) && is_animation_folder(&loaded, empty));
        assert_eq!(loaded.get_by_id(body).unwrap().name(), "Body");
        assert_eq!(self::cels(&loaded, picture, body), cels);
        assert!(self::cels(&loaded, picture, empty).is_empty());
        let stack: Vec<EntityId> = crate::doc::layers(&loaded, picture)
            .into_iter()
            .map(|info| info.id)
            .collect();
        let at = |id: EntityId| stack.iter().position(|known| *known == id).unwrap();
        assert_eq!(at(body), at(cels[2]) + 1, "right above its top cel");
        assert_eq!(played(&loaded, &sequence), before_play, "it plays the same");
        assert!(gather(&loaded, picture).is_none(), "once is enough");
        // Saved again, the folders and links come back as they were.
        let mut file = sue_core::SueFile::new();
        file.set_arena(&loaded);
        let again = sue_core::SueFile::from_bytes(&file.to_bytes())
            .unwrap()
            .arena(&sue_model::registry())
            .unwrap();
        assert_eq!(state(&again, picture), state(&loaded, picture));
        gathered.revert(&mut loaded).unwrap();
        assert_eq!(state(&loaded, picture), before, "undo takes it back");
    }
}

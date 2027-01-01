//! Aseprite files as pictures and back: layers and groups as layers and
//! folders, frames as a timeline, tags as [`tags`], with what Sue has no
//! place for kept beside them so that it goes back into the file.
//!
//! The format itself is [`sue_io::ase`]. A file of several frames opens
//! as an animation drawn in Sue does: every layer of it is an animation
//! folder with a track of its own, a cel that is shown again is the same
//! cel again, and a frame the layer has no cel in is a blank key. A file
//! of one frame opens as a still picture.

mod save;
mod times;

#[cfg(test)]
mod real_tests;
#[cfg(test)]
mod save_tests;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};

use sue_core::txn::{SetExtension, SpawnEntity};
use sue_core::{
    Arena, CHILD, Color, Entity, EntityId, OrderKey, PixelFormat, RasterTile2D, Rate, Relation,
    Value,
};
use sue_io::ase::{Ase, Cel, Layer, Mode, Note, Swatch};
use sue_model::picture;
use sue_model::{BlendMode, Sequence, class};

use crate::anim::tags::{self, Tag};
use crate::anim::{self, ANIMATION, LENGTH, MIX_RATE};
use crate::doc::{self, Edit, MEMBER};

pub use save::{Colors, Reel, Saved, encode, reel, save};
pub use times::{Times, choose, millis};

/// What an Aseprite file holds that Sue has no place for, on the picture,
/// its layers and its cels (`Map`), so that saving writes it back.
pub const KEPT: &str = "sue.ase";

/// The most memory the cels of one file may take, each as large as the
/// canvas.
const MOST_BYTES: u64 = if cfg!(target_pointer_width = "64") {
    3 << 30
} else {
    1 << 30
};

/// A file as a picture.
#[derive(Debug)]
pub struct Opened {
    /// The edit that makes the picture.
    pub edit: Edit,
    /// The picture.
    pub picture: EntityId,
    /// What is not as it was in the file, in plain words.
    pub lost: Vec<String>,
}

/// `ase` as a new picture called `name`.
///
/// # Errors
/// A canvas larger than Sue's, or more cels than memory is given for.
pub fn open(ase: &Ase, name: &str, label: &str) -> Result<Opened, String> {
    let size = [ase.width, ase.height];
    if size.contains(&0) || size.into_iter().any(|side| side > doc::MAX_SIDE) {
        return Err(tr!(
            "picture-must-1-pixels-side-not",
            width = ase.width,
            height = ase.height,
            MAX_SIDE = doc::MAX_SIDE
        ));
    }
    let ms: Vec<u16> = ase.frames.iter().map(|frame| frame.ms).collect();
    let moving = ase.frames.len() > 1;
    let times = choose(&ms);
    let mut making = Making {
        ase,
        size,
        left: MOST_BYTES,
        stack: Vec::new(),
        sequence: Sequence::new(times.rate, MIX_RATE),
        starts: Vec::new(),
        length: 0,
        moving,
    };
    for span in &times.spans {
        making.starts.push(making.length);
        making.length += span;
    }
    making.layers()?;

    let mut image = Entity::empty(name.to_owned(), class::IMAGE)
        .with_property(picture::WIDTH, i64::from(ase.width))
        .with_property(picture::HEIGHT, i64::from(ase.height))
        .with_property(picture::DPI, 72.0)
        .with_property(KEPT, kept(ase, &times, moving));
    if moving {
        let tags: Vec<Tag> = ase.tags.iter().filter_map(|tag| making.tag(tag)).collect();
        tags::put(&mut making.sequence, &tags);
        image = image.with_property(LENGTH, i64::from(making.length));
    }
    let picture = image.id();
    let mut edit = Edit::new(label).then(SpawnEntity::new(image));
    let orders = OrderKey::sequence(None, making.stack.len());
    let mut members = Vec::new();
    for ((entity, folder), order) in making.stack.into_iter().zip(orders) {
        let id = entity.id();
        edit = edit.then(
            SpawnEntity::new(entity)
                .with_relation(Relation::new(picture, CHILD, id).ordered(order)),
        );
        members.extend(folder.map(|folder| Relation::new(folder, MEMBER, id)));
    }
    // A folder comes after what is in it.
    for member in members {
        edit = edit.then(sue_core::txn::Relate::new(member));
    }
    if moving && !making.sequence.tracks.is_empty() {
        edit = edit.then(SetExtension::set(picture, making.sequence));
    }
    Ok(Opened {
        edit,
        picture,
        lost: lost(ase, moving && !times.exact),
    })
}

/// What is not as it was in the file, in plain words.
fn lost(ase: &Ase, rounded: bool) -> Vec<String> {
    let what = &ase.lost;
    let mut out = Vec::new();
    let mut say = |said: bool, text: String| {
        if said {
            out.push(text);
        }
    };
    say(what.tiles, tr!("ase-tiles"));
    say(what.tiles_elsewhere, tr!("ase-tiles-elsewhere"));
    say(!ase.slices.is_empty(), tr!("ase-slices"));
    say(rounded, tr!("ase-times"));
    say(what.order, tr!("ase-order"));
    say(what.scaled, tr!("ase-scaled"));
    say(what.palettes, tr!("ase-palettes"));
    say(what.profile, tr!("ase-profile"));
    say(what.wide_pixels, tr!("ase-wide-pixels"));
    say(what.mask, tr!("ase-mask"));
    say(what.properties, tr!("ase-properties"));
    out
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Rgba => "rgba",
        Mode::Gray => "gray",
        Mode::Indexed => "indexed",
    }
}

fn kept(ase: &Ase, times: &Times, moving: bool) -> Value {
    let mut map = palette_map(&ase.palette, ase.clear);
    map.insert("mode".into(), mode_name(ase.mode).into());
    map.insert("grid".into(), Value::Vec4(ase.grid.map(f64::from)));
    if !ase.slices.is_empty() {
        map.insert("slices".into(), Value::Bytes(ase.slices.clone()));
    }
    if moving && !times.exact {
        let ms = ase.frames.iter().map(|frame| frame.ms);
        map.insert("times".into(), times.kept(ms));
    }
    if !moving && let Some(frame) = ase.frames.first() {
        map.insert("ms".into(), i64::from(frame.ms).into());
        // A still picture has no timeline to put them on.
        if !ase.tags.is_empty() {
            let tags = ase.tags.iter().map(|tag| {
                let color = tag.note.color.unwrap_or([0, 0, 0, 255]);
                Value::List(vec![
                    tag.name.clone().into(),
                    tag.play.name().into(),
                    i64::from(tag.repeat).into(),
                    i64::from(u32::from_be_bytes(color)).into(),
                    tag.note.text.clone().into(),
                ])
            });
            map.insert("tags".into(), Value::List(tags.collect()));
        }
    }
    Value::Map(map)
}

/// A palette as it is kept with a picture.
fn palette_map(palette: &[Swatch], clear: u8) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    let colors = palette.iter().flat_map(|swatch| swatch.rgba).collect();
    map.insert("palette".into(), Value::Bytes(colors));
    map.insert("clear".into(), i64::from(clear).into());
    if palette.iter().any(|swatch| !swatch.name.is_empty()) {
        let names = palette.iter().map(|swatch| swatch.name.clone().into());
        map.insert("names".into(), Value::List(names.collect()));
    }
    map
}

fn kept_map(arena: &Arena, id: EntityId) -> Option<&BTreeMap<String, Value>> {
    match arena.get_by_id(id).ok()?.property(KEPT)? {
        Value::Map(map) => Some(map),
        _ => None,
    }
}

/// The palette of the file `picture` was opened from, and its clear place.
#[must_use]
pub fn palette_of(arena: &Arena, picture: EntityId) -> Option<(Vec<Swatch>, u8)> {
    let map = kept_map(arena, picture)?;
    let Value::Bytes(colors) = map.get("palette")? else {
        return None;
    };
    let names = match map.get("names") {
        Some(Value::List(names)) => names.as_slice(),
        _ => &[],
    };
    let swatches = colors.as_chunks::<4>().0.iter().enumerate();
    let palette = swatches.map(|(at, rgba)| Swatch {
        rgba: *rgba,
        name: names
            .get(at)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    });
    let clear = map.get("clear").and_then(Value::as_i64).unwrap_or_default();
    Some((palette.collect(), u8::try_from(clear).unwrap_or_default()))
}

/// Whether `picture` was opened from a file that keeps places in its
/// palette, whose clear place is no color.
#[must_use]
pub fn is_indexed(arena: &Arena, picture: EntityId) -> bool {
    kept_map(arena, picture)
        .and_then(|map| map.get("mode")?.as_str())
        .is_some_and(|mode| mode == mode_name(Mode::Indexed))
}

struct Making<'a> {
    ase: &'a Ase,
    size: [u32; 2],
    /// The memory left for cels.
    left: u64,
    /// The layers and cels, bottom first, each with its folder.
    stack: Vec<(Entity, Option<EntityId>)>,
    sequence: Sequence,
    /// The frame of the timeline each frame of the file starts at.
    starts: Vec<u32>,
    length: u32,
    moving: bool,
}

impl Making<'_> {
    fn layers(&mut self) -> Result<(), String> {
        let ase = self.ase;
        // The cels of each layer, by frame.
        let mut cels: Vec<Vec<(usize, &Cel)>> = vec![Vec::new(); ase.layers.len()];
        for (at, frame) in ase.frames.iter().enumerate() {
            for cel in &frame.cels {
                if let Some(list) = cels.get_mut(cel.layer) {
                    list.push((at, cel));
                }
            }
        }
        // Groups come before what is in them, Sue's folders after it.
        let mut open: Vec<(Entity, Option<EntityId>, usize)> = Vec::new();
        // The frames of the file that no key of a track starts at yet.
        let mut unmarked = vec![self.moving; ase.frames.len()];
        for (layer, cels) in ase.layers.iter().zip(&cels) {
            while open
                .last()
                .is_some_and(|(.., depth)| *depth >= usize::from(layer.depth))
            {
                self.close(&mut open);
            }
            let folder = open.last().map(|(entity, ..)| entity.id());
            if layer.group {
                let group = styled(Entity::empty(layer.name.clone(), class::FOLDER), layer)
                    .with_property(doc::OPEN, layer.open);
                open.push((group, folder, usize::from(layer.depth)));
            } else if self.moving {
                self.track(layer, cels, folder, &mut unmarked)?;
            } else {
                let cel = cels.first().map(|(_, cel)| *cel);
                let entity = self.still(layer, cel)?;
                self.stack.push((entity, folder));
            }
        }
        while !open.is_empty() {
            self.close(&mut open);
        }
        self.mark(&unmarked);
        Ok(())
    }

    fn close(&mut self, open: &mut Vec<(Entity, Option<EntityId>, usize)>) {
        if let Some((entity, folder, _)) = open.pop() {
            self.stack.push((entity, folder));
        }
    }

    /// A layer of a still picture.
    fn still(&mut self, layer: &Layer, cel: Option<&Cel>) -> Result<Entity, String> {
        let (raster, at) = self.pixels(cel)?;
        let mut entity = styled(named(layer, raster), layer);
        entity = placed(entity, at);
        if let Some(cel) = cel {
            let mut more = note_map(&cel.note, "cel-");
            if cel.opacity != 255 {
                let both = f64::from(layer.opacity) / 255.0 * f64::from(cel.opacity) / 255.0;
                entity = entity.with_property(picture::OPACITY, both);
                more.insert("opacity".into(), i64::from(layer.opacity).into());
                more.insert("cel-opacity".into(), i64::from(cel.opacity).into());
            }
            entity = with_kept(entity, more);
        }
        Ok(entity)
    }

    /// A layer of an animation: a folder of its cels, and its track.
    fn track(
        &mut self,
        layer: &Layer,
        cels: &[(usize, &Cel)],
        outer: Option<EntityId>,
        unmarked: &mut [bool],
    ) -> Result<(), String> {
        let folder = styled(Entity::empty(layer.name.clone(), class::FOLDER), layer)
            .with_property(doc::OPEN, false)
            .with_property(ANIMATION, true);
        let id = folder.id();
        let mut made: HashMap<(usize, [i32; 2], u8), EntityId> = HashMap::new();
        let mut keys: Vec<(u32, Option<EntityId>)> = Vec::new();
        let mut shown = cels.iter().peekable();
        for (at, unmarked) in unmarked.iter_mut().enumerate() {
            let cel = shown
                .next_if(|(frame, _)| *frame == at)
                .map(|(_, cel)| *cel);
            // A file could name a layer twice in a frame.
            while shown.next_if(|(frame, _)| *frame == at).is_some() {}
            let now = match cel {
                None => None,
                Some(cel) => {
                    let key = (cel.drawing, cel.at, cel.opacity);
                    Some(match made.get(&key) {
                        Some(known) => *known,
                        None => {
                            let (raster, place) = self.pixels(Some(cel))?;
                            let name = (made.len() + 1).to_string();
                            let mut entity = Entity::new(name, raster).with_class(class::LAYER);
                            entity = placed(entity, place);
                            if cel.opacity != 255 {
                                let opacity = f64::from(cel.opacity) / 255.0;
                                entity = entity.with_property(picture::OPACITY, opacity);
                            }
                            entity = with_kept(entity, note_map(&cel.note, ""));
                            made.insert(key, entity.id());
                            let made = entity.id();
                            self.stack.push((entity, Some(id)));
                            made
                        }
                    })
                }
            };
            if keys.last().is_none_or(|(_, before)| *before != now) {
                keys.push((self.starts[at], now));
                *unmarked = false;
            }
        }
        self.stack.push((folder, outer));
        self.sequence.tracks.push(anim::exposure_track(
            &layer.name,
            id,
            self.sequence.rate,
            self.length,
            keys,
        ));
        Ok(())
    }

    /// Frames of the file in which nothing changes get a key too, the cel
    /// shown once more, so that the cut between them stays.
    fn mark(&mut self, unmarked: &[bool]) {
        let (rate, length) = (self.sequence.rate, self.length);
        let Some(track) = self.sequence.tracks.first() else {
            return;
        };
        let Some(folder) = anim::track_folder(track) else {
            return;
        };
        let mut keys = anim::keys(track, rate);
        let count = keys.len();
        let missing = self
            .starts
            .iter()
            .zip(unmarked)
            .filter(|(_, missing)| **missing);
        let more: Vec<_> = missing
            .map(|(start, _)| (*start, anim::cel_at(track, rate, *start)))
            .collect();
        keys.extend(more);
        if keys.len() > count {
            let name = track.name.clone();
            self.sequence.tracks[0] = anim::exposure_track(&name, folder, rate, length, keys);
        }
    }

    /// A cel's pixels on a layer as large as the canvas, larger where the
    /// cel leaves it, and where the layer starts.
    fn pixels(&mut self, cel: Option<&Cel>) -> Result<(RasterTile2D, [i64; 2]), String> {
        let canvas = self.size.map(i64::from);
        let drawing = cel.and_then(|cel| Some((cel, self.ase.drawings.get(cel.drawing)?)));
        let (mut from, mut to) = ([0, 0], canvas);
        if let Some((cel, drawing)) = drawing {
            for (side, length) in [drawing.width, drawing.height].into_iter().enumerate() {
                let at = i64::from(cel.at[side]);
                from[side] = from[side].min(at);
                to[side] = to[side].max(at + i64::from(length));
            }
        }
        let [width, height] = [to[0] - from[0], to[1] - from[1]];
        self.left = (width as u64)
            .checked_mul(height as u64 * 4)
            .and_then(|bytes| self.left.checked_sub(bytes))
            .ok_or_else(|| tr!("ase-too-big"))?;
        let why = |error: sue_core::CoreError| error.to_string();
        let (width, height) = (width as u32, height as u32);
        let Some((cel, drawing)) = drawing else {
            let blank = RasterTile2D::blank(width, height, PixelFormat::Rgba8).map_err(why)?;
            return Ok((blank, from));
        };
        if [drawing.width, drawing.height] == [width, height] {
            let bytes = drawing.rgba.to_vec();
            let raster = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes);
            return Ok((raster.map_err(why)?, from));
        }
        let mut raster = RasterTile2D::blank(width, height, PixelFormat::Rgba8).map_err(why)?;
        let [x, y] = [0, 1].map(|side| (i64::from(cel.at[side]) - from[side]) as u32);
        let rect = [x, y, drawing.width, drawing.height];
        if let Some(out) = raster.bytes_mut_in(rect) {
            let stride = width as usize * 4;
            let row = drawing.width as usize * 4;
            for (index, pixels) in drawing.rgba.chunks_exact(row.max(1)).enumerate() {
                let start = (y as usize + index) * stride + x as usize * 4;
                out[start..start + row].copy_from_slice(pixels);
            }
        }
        Ok((raster, from))
    }

    fn tag(&self, tag: &sue_io::ase::Tag) -> Option<Tag> {
        let (from, to) = (usize::from(tag.from), usize::from(tag.to.max(tag.from)));
        let from = *self.starts.get(from)?;
        let end = self.starts.get(to + 1).copied().unwrap_or(self.length);
        let [r, g, b, _] = tag.note.color.unwrap_or([0, 0, 0, 255]);
        Some(Tag {
            name: tag.name.clone(),
            from,
            to: end.saturating_sub(1).max(from),
            color: [r, g, b],
            play: tag.play,
            repeat: tag.repeat,
            note: tag.note.text.clone(),
        })
    }
}

fn named(layer: &Layer, raster: RasterTile2D) -> Entity {
    Entity::new(layer.name.clone(), raster).with_class(class::LAYER)
}

fn placed(mut entity: Entity, at: [i64; 2]) -> Entity {
    for (key, value) in [picture::X, picture::Y].into_iter().zip(at) {
        if value != 0 {
            entity = entity.with_property(key, value);
        }
    }
    entity
}

fn with_kept(mut entity: Entity, more: BTreeMap<String, Value>) -> Entity {
    if more.is_empty() {
        return entity;
    }
    let mut map = match entity.property(KEPT) {
        Some(Value::Map(map)) => map.clone(),
        _ => BTreeMap::new(),
    };
    map.extend(more);
    entity = entity.with_property(KEPT, Value::Map(map));
    entity
}

/// What is written beside a layer or a cel, its keys after `prefix`.
fn note_map(note: &Note, prefix: &str) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    if !note.text.is_empty() {
        map.insert(format!("{prefix}text"), note.text.clone().into());
    }
    if let Some(color) = note.color {
        let color = i64::from(u32::from_be_bytes(color));
        map.insert(format!("{prefix}color"), color.into());
    }
    map
}

/// `entity` with the name, mode, opacity, eye and lock of `layer`, and
/// what Sue has no place for.
fn styled(mut entity: Entity, layer: &Layer) -> Entity {
    let plain = if layer.group {
        BlendMode::Through
    } else {
        BlendMode::Normal
    };
    let folder = entity.class() == class::FOLDER;
    // An animation folder whose layer only lays itself on is Through, as
    // those made in Sue are.
    if layer.blend != plain && !(folder && !layer.group && layer.blend == BlendMode::Normal) {
        entity = entity.with_property(picture::BLEND, layer.blend.name());
    }
    if layer.opacity != 255 {
        let opacity = f64::from(layer.opacity) / 255.0;
        entity = entity.with_property(picture::OPACITY, opacity);
    }
    for (key, on, value) in [
        (picture::VISIBLE, !layer.visible, false),
        (picture::LOCKED, !layer.editable, true),
        (picture::DRAFT, layer.reference, true),
    ] {
        if on {
            entity = entity.with_property(key, value);
        }
    }
    if let Some([r, g, b, _]) = layer.note.color {
        entity = entity.with_property(doc::PALETTE_COLOR, Color::srgb8(r, g, b));
    }
    let mut more = note_map(&layer.note, "");
    for (key, on) in [
        ("background", layer.background),
        ("still", layer.still),
        ("linked", layer.linked),
    ] {
        if on {
            more.insert(key.into(), true.into());
        }
    }
    with_kept(entity, more)
}

/// The rate and the frames `rate` gives a time, for other parts that turn
/// milliseconds into frames.
#[must_use]
pub fn span(ms: u16, rate: Rate) -> u32 {
    times::span(ms, rate)
}

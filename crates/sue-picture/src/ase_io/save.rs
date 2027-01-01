//! A picture as an Aseprite file.
//!
//! Every layer and animation folder is a layer of the file, every other
//! folder a group. A frame of the file starts wherever something changes
//! on the timeline, so a cel that is held is one long frame. Pixels of
//! plain layers go in as they are. What the format has nothing like
//! (masks, clipping, effects, text, movements) is drawn into the pixels
//! of its layer, and [`Saved`] says so.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, Rate, Value};
use sue_io::ase::{self, Ase, Cel, Frame, Layer, Mode, Note, Play, Swatch, has_blend};
use sue_model::picture::{self, LayerKind};
use sue_model::{BlendMode, class};

use super::{KEPT, Times, kept_map, millis, mode_name, palette_of};
use crate::anim::{self, motion, tags};
use crate::composite::{FrameView, alone_pixels};
use crate::doc::{self, LayerInfo};
use crate::effects::Effects;

/// The colors of a Color Set: each with its name, `None` for an empty
/// cell.
pub type Colors = [Option<([u8; 3], String)>];

/// The drawings of a timeline as frames that each show as long as they
/// hold, as an Aseprite file and a sprite sheet have them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reel {
    /// The timeline's frame each starts at.
    pub starts: Vec<u32>,
    /// How long each shows, in 1/1000 s.
    pub ms: Vec<u16>,
    /// The timeline's tags over them.
    pub tags: Vec<ase::Tag>,
    /// The timeline's rate and length.
    pub rate: Rate,
    /// How many frames the timeline has.
    pub length: u32,
}

/// The frames of `picture`'s timeline, `None` without one.
///
/// # Errors
/// More frames than a file holds.
pub fn reel(arena: &Arena, picture: EntityId) -> Result<Option<Reel>, String> {
    let (starts, _, rate) = frames(arena, picture)?;
    Ok(rate.map(|rate| reel_of(arena, picture, starts, rate)))
}

fn reel_of(arena: &Arena, picture: EntityId, starts: Vec<u32>, rate: Rate) -> Reel {
    let length = anim::length(arena, picture);
    let ends = starts.iter().skip(1).copied().chain([length]);
    let spans: Vec<u32> = starts
        .iter()
        .zip(ends)
        .map(|(from, to)| to - from)
        .collect();
    let kept = kept_map(arena, picture).and_then(|map| map.get("times"));
    let times = kept.and_then(|kept| Times::kept_for(kept, &spans, rate));
    Reel {
        ms: times.unwrap_or_else(|| spans.iter().map(|span| millis(*span, rate)).collect()),
        tags: tags_out(arena, picture, &starts),
        starts,
        rate,
        length,
    }
}

/// A picture as a file, and what is not in it as it is in the picture.
#[derive(Debug)]
pub struct Saved {
    /// The file.
    pub ase: Ase,
    /// What was drawn into the pixels of its layer, in plain words.
    pub drawn: Vec<String>,
    /// What is not in the file, in plain words.
    pub left: Vec<String>,
}

/// What was seen on the way that the file cannot say.
#[derive(Default)]
struct Seen {
    text: bool,
    shapes: bool,
    three: bool,
    masks: bool,
    clipped: bool,
    effects: bool,
    moves: bool,
    corrections: bool,
    light: bool,
    spare: bool,
    modes: BTreeSet<String>,
    deep: bool,
    off_palette: bool,
}

/// `picture` as an Aseprite file, with its timeline. `colors` is the
/// Color Set that belongs to it.
///
/// # Errors
/// A picture without a size or with lines at every zoom, or one with
/// more frames than a file holds.
pub fn save(arena: &Arena, picture: EntityId, colors: Option<&Colors>) -> Result<Saved, String> {
    let size = arena.get_by_id(picture).ok().and_then(picture::size);
    let size = size.ok_or_else(|| tr!("this-picture-has-no-size"))?;
    if crate::endless::is_endless(arena, picture) {
        return Err(tr!("endless-saves-sue"));
    }
    let (starts, views, rate) = frames(arena, picture)?;
    let kept = kept_map(arena, picture);
    let value = |key: &str| kept.and_then(|map| map.get(key));
    let mut ase = Ase {
        width: size[0],
        height: size[1],
        grid: match value("grid") {
            Some(Value::Vec4(grid)) => grid.map(|side| side as i32),
            _ => [0, 0, 16, 16],
        },
        slices: match value("slices") {
            Some(Value::Bytes(slices)) => slices.clone(),
            _ => Vec::new(),
        },
        ..Ase::default()
    };
    if let Some(rate) = rate {
        let reel = reel_of(arena, picture, starts, rate);
        ase.frames.extend(reel.ms.into_iter().map(|ms| Frame {
            ms,
            cels: Vec::new(),
        }));
        ase.tags = reel.tags;
    } else {
        let ms = value("ms").and_then(Value::as_i64);
        ase.frames.push(Frame {
            ms: ms.and_then(|ms| u16::try_from(ms).ok()).unwrap_or(100),
            cels: Vec::new(),
        });
        ase.tags = still_tags(value("tags"));
    }
    let mut out = Writing {
        arena,
        picture,
        size,
        dpi: dpi(arena, picture),
        stack: doc::layers(arena, picture),
        views,
        ase,
        seen: Seen {
            deep: crate::depth::is_deep(arena, picture),
            ..Seen::default()
        },
        known: HashMap::new(),
        plain: HashMap::new(),
        looks: HashMap::new(),
    };
    out.layers(None, 0);
    let Writing {
        mut ase, mut seen, ..
    } = out;
    palette(arena, picture, colors, &mut ase, &mut seen);
    let (drawn, left) = seen.words(arena, picture);
    Ok(Saved { ase, drawn, left })
}

/// The file's bytes, and what is not in it as it is in the picture.
///
/// # Errors
/// As [`save`], or more than the format can hold.
pub fn encode(
    arena: &Arena,
    picture: EntityId,
    colors: Option<&Colors>,
) -> Result<(Vec<u8>, Saved), String> {
    let saved = save(arena, picture, colors)?;
    Ok((saved.ase.write()?, saved))
}

impl Seen {
    fn words(&self, arena: &Arena, picture: EntityId) -> (Vec<String>, Vec<String>) {
        let mut drawn = Vec::new();
        for (seen, text) in [
            (self.text, tr!("ase-text")),
            (self.shapes, tr!("ase-shapes")),
            (self.three, tr!("ase-three")),
            (self.masks, tr!("ase-masks")),
            (self.clipped, tr!("ase-clipped")),
            (self.effects, tr!("ase-effects")),
            (self.moves, tr!("ase-moves")),
        ] {
            if seen {
                drawn.push(text);
            }
        }
        let mut left = Vec::new();
        let sequence = anim::timeline(arena, picture);
        let sound = sequence.is_some_and(|sequence| {
            let mut tracks = sequence.tracks.iter();
            tracks.any(|track| track.kind == anim::AUDIO && !track.clips().is_empty())
        });
        let modes: Vec<&str> = self.modes.iter().map(String::as_str).collect();
        for (seen, text) in [
            (self.corrections, tr!("ase-corrections")),
            (self.light, tr!("ase-light-table")),
            (self.spare, tr!("ase-spare-cels")),
            (
                !modes.is_empty(),
                tr!("ase-modes", modes = modes.join(", ")),
            ),
            (self.off_palette, tr!("ase-off-palette")),
            (self.deep, tr!("ase-deep")),
            (sound, tr!("ase-sound")),
            (
                anim::setup::timelines(arena, picture).len() > 1,
                tr!("ase-timelines"),
            ),
            (
                !crate::rulers::Rulers::stored(arena, picture).is_empty(),
                tr!("psd-rulers"),
            ),
        ] {
            if seen {
                left.push(text);
            }
        }
        (drawn, left)
    }
}

fn dpi(arena: &Arena, picture: EntityId) -> f64 {
    let page = arena.get_by_id(picture).ok();
    page.and_then(|page| page.property(picture::DPI))
        .and_then(Value::as_f64)
        .unwrap_or(72.0)
}

/// Where the frames of the file start on the timeline, what each shows,
/// and the timeline's rate (`None` for a still picture).
#[allow(clippy::type_complexity)]
pub(super) fn frames(
    arena: &Arena,
    picture: EntityId,
) -> Result<(Vec<u32>, Vec<FrameView>, Option<Rate>), String> {
    let Some(sequence) = anim::timeline(arena, picture) else {
        return Ok((vec![0], vec![FrameView::default()], None));
    };
    let rate = sequence.rate;
    let length = anim::length(arena, picture);
    let mut starts = BTreeSet::from([0]);
    let at = |time| u32::try_from(anim::frame_index(time, rate).max(0)).unwrap_or(u32::MAX);
    for track in &sequence.tracks {
        if track.kind == anim::AUDIO {
            continue;
        }
        let cels = track.kind == anim::CELS;
        for clip in track.clips() {
            starts.insert(at(clip.start));
            if !cels {
                starts.insert(at(clip.end()));
            }
        }
    }
    for tag in tags::of(sequence) {
        starts.insert(tag.from);
        starts.insert(tag.to.saturating_add(1));
    }
    let view = |frame| anim::frame_view(arena, picture, frame, None, None).unwrap_or_default();
    // Movements change what shows on frames that no key starts.
    if lively(arena, picture, sequence) {
        let mut before = view(0);
        for frame in 1..length {
            let now = view(frame);
            if now != before {
                starts.insert(frame);
                before = now;
            }
        }
    }
    let mut out: Vec<u32> = Vec::new();
    // A hold of more than a minute is more than one frame can say.
    let most = (u64::from(u16::MAX) * u64::from(rate.numerator())
        / (1000 * u64::from(rate.denominator())))
    .clamp(1, u64::from(u32::MAX)) as u32;
    let ends = starts.iter().skip(1).copied().chain([length]);
    for (from, to) in starts.iter().copied().zip(ends) {
        let mut from = from;
        while from < to.min(length) {
            out.push(from);
            from = from.saturating_add(most);
        }
        if out.len() > usize::from(u16::MAX) {
            return Err(tr!("ase-too-many-frames"));
        }
    }
    let views = out.iter().map(|frame| view(*frame)).collect();
    Ok((out, views, Some(rate)))
}

/// Whether anything of `picture` moves between the keys of its cels.
fn lively(arena: &Arena, picture: EntityId, sequence: &sue_model::Sequence) -> bool {
    picture::layers(arena, picture).into_iter().any(|id| {
        crate::movie::of_layer(arena, id).is_some()
            || arena.get_by_id(id).is_ok_and(|entity| {
                entity.property(motion::KEYFRAMES).is_some()
                    || crate::camera::is_camera(arena, id)
                    || doc::swatches::link(entity).is_some()
            })
    }) || {
        // The same between two frames that no key is at, as a check for
        // what is listed nowhere above.
        let view = |frame| anim::frame_view(arena, picture, frame, None, None);
        let keys: BTreeSet<i64> = sequence
            .tracks
            .iter()
            .flat_map(|track| track.clips())
            .flat_map(|clip| [clip.start, clip.end()])
            .map(|time| anim::frame_index(time, sequence.rate))
            .collect();
        (1..anim::length(arena, picture))
            .find(|frame| !keys.contains(&i64::from(*frame)))
            .is_some_and(|frame| view(frame) != view(frame - 1))
    }
}

/// The tags on the frames of the file.
fn tags_out(arena: &Arena, picture: EntityId, starts: &[u32]) -> Vec<ase::Tag> {
    let frame = |at: u32| {
        let after = starts.partition_point(|start| *start <= at);
        u16::try_from(after.saturating_sub(1)).unwrap_or(u16::MAX)
    };
    let length = anim::length(arena, picture);
    tags::tags(arena, picture)
        .into_iter()
        .filter(|tag| tag.from < length)
        .map(|tag| {
            let [r, g, b] = tag.color;
            ase::Tag {
                from: frame(tag.from),
                to: frame(tag.to),
                name: tag.name,
                play: tag.play,
                repeat: tag.repeat,
                note: Note {
                    text: tag.note,
                    color: Some([r, g, b, 255]),
                },
            }
        })
        .collect()
}

/// The tags of a file of one frame, which has no timeline in Sue.
fn still_tags(kept: Option<&Value>) -> Vec<ase::Tag> {
    let Some(Value::List(tags)) = kept else {
        return Vec::new();
    };
    let tag = |tag: &Value| {
        let Value::List(parts) = tag else {
            return None;
        };
        let text = |at: usize| parts.get(at).and_then(Value::as_str).map(str::to_owned);
        let whole = |at: usize| parts.get(at).and_then(Value::as_i64);
        Some(ase::Tag {
            name: text(0)?,
            from: 0,
            to: 0,
            play: Play::named(&text(1)?),
            repeat: u16::try_from(whole(2)?).ok()?,
            note: Note {
                color: Some((whole(3)? as u32).to_be_bytes()),
                text: text(4)?,
            },
        })
    };
    tags.iter().filter_map(tag).collect()
}

/// The cel a layer shows: the drawing and where it sits.
type Placed = Option<(usize, [i32; 2])>;

struct Writing<'a> {
    arena: &'a Arena,
    picture: EntityId,
    size: [u32; 2],
    dpi: f64,
    stack: Vec<LayerInfo>,
    views: Vec<FrameView>,
    ase: Ase,
    seen: Seen,
    /// The drawings of the file by what they hold.
    known: HashMap<(usize, u64), Vec<usize>>,
    /// The pixels of plain layers, once cut out.
    plain: HashMap<EntityId, Placed>,
    /// Layers drawn as they look, by what of them shows.
    looks: HashMap<(EntityId, Vec<EntityId>), Placed>,
}

fn unit(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl Writing<'_> {
    /// The layers whose folder is `parent`, bottom first.
    fn layers(&mut self, parent: Option<EntityId>, depth: u16) {
        let inside: Vec<LayerInfo> = self
            .stack
            .iter()
            .filter(|info| doc::folder_of(self.arena, info.id) == parent)
            .cloned()
            .collect();
        for info in inside {
            let Ok(entity) = self.arena.get_by_id(info.id) else {
                continue;
            };
            if entity.class() == doc::CORRECTION {
                self.seen.corrections = true;
                continue;
            }
            if entity.property(anim::ONLY).and_then(Value::as_bool) == Some(true) {
                self.seen.light = true;
                continue;
            }
            // What a 3D world holds is part of what its camera sees.
            if crate::three::world::owner(self.arena, info.id).is_some() {
                self.seen.three = true;
                continue;
            }
            let folder = doc::is_folder(self.arena, info.id);
            if folder && !anim::is_animation_folder(self.arena, info.id) {
                let group = self.group(entity, &info, depth);
                self.ase.layers.push(group);
                self.layers(Some(info.id), depth.saturating_add(1));
            } else {
                self.layer(entity, &info, depth);
            }
        }
    }

    fn mode(&mut self, blend: BlendMode) -> BlendMode {
        if has_blend(blend) {
            return blend;
        }
        self.seen.modes.insert(blend.name().replace('-', " "));
        BlendMode::Normal
    }

    fn group(&mut self, entity: &Entity, info: &LayerInfo, depth: u16) -> Layer {
        let blend = self.mode(info.style.blend);
        Layer {
            group: true,
            blend,
            // A folder that lays its layers on one by one gives each its
            // opacity ([`Self::opacity`]).
            opacity: if blend == BlendMode::Through {
                255
            } else {
                unit(info.style.opacity)
            },
            open: doc::is_open(self.arena, info.id),
            ..self.named(entity, info, depth)
        }
    }

    /// What a layer says of itself beside its mode, opacity and pixels.
    fn named(&self, entity: &Entity, info: &LayerInfo, depth: u16) -> Layer {
        let kept = match entity.property(KEPT) {
            Some(Value::Map(map)) => Some(map),
            _ => None,
        };
        let on = |key: &str| {
            kept.and_then(|map| map.get(key)?.as_bool())
                .unwrap_or_default()
        };
        let mut note = note(kept, "");
        let color = match entity.property(doc::PALETTE_COLOR) {
            Some(Value::Color(color)) => Some(color.to_space(sue_core::ColorSpace::Srgb).rgb),
            _ => None,
        };
        note.color = color.map(|rgb| {
            let [r, g, b] = rgb.map(unit);
            // The alpha of a color that is still the file's.
            match note.color {
                Some(known) if known[..3] == [r, g, b] => known,
                _ => [r, g, b, 255],
            }
        });
        Layer {
            name: info.name.clone(),
            depth,
            visible: info.style.visible,
            editable: !info.locked,
            still: on("still"),
            background: on("background"),
            linked: on("linked"),
            reference: info.style.draft,
            note,
            ..Layer::default()
        }
    }

    fn layer(&mut self, entity: &Entity, info: &LayerInfo, depth: u16) {
        let id = info.id;
        let at = self.ase.layers.len();
        let cels: Option<Vec<LayerInfo>> = doc::is_folder(self.arena, id).then(|| {
            let inside = self.stack.iter();
            inside
                .filter(|cel| doc::folder_of(self.arena, cel.id) == Some(id))
                .cloned()
                .collect()
        });
        self.look(entity);
        let mut blend = info.style.blend;
        if let Some(cels) = &cels {
            for cel in cels {
                if let Ok(entity) = self.arena.get_by_id(cel.id) {
                    self.look(entity);
                }
                let never = self.views.iter().all(|view| view.hidden.contains(&cel.id));
                let drawn = || doc::raster(self.arena, cel.id).is_none_or(|r| used(r).is_some());
                if never && !self.seen.spare && drawn() {
                    self.seen.spare = true;
                }
            }
            if blend == BlendMode::Through {
                // Then the mode of its cels counts, if they share one.
                let mut modes = cels.iter().map(|cel| cel.style.blend);
                blend = modes.next().unwrap_or_default();
                if blend == BlendMode::Through || modes.any(|mode| mode != blend) {
                    blend = BlendMode::Normal;
                }
            }
        }
        let blend = self.mode(blend);
        let mut layer = Layer {
            blend,
            ..self.named(entity, info, depth)
        };

        let views = std::mem::take(&mut self.views);
        let opacities: Vec<f32> = views.iter().map(|view| self.opacity(info, view)).collect();
        let same = opacities
            .windows(2)
            .all(|pair| (pair[0] - pair[1]).abs() < 1e-6);
        if same {
            layer.opacity = unit(opacities.first().copied().unwrap_or(1.0));
        }
        self.seen.moves |= !same;
        for (index, view) in views.iter().enumerate() {
            let shown = match &cels {
                Some(cels) => self.cel(info, cels, view),
                None if view.hidden.contains(&id) => None,
                None => self
                    .pixels(info, view)
                    .map(|placed| (placed, 1.0, note_of(entity, "cel-"))),
            };
            let Some(((drawing, place), opacity, note)) = shown else {
                continue;
            };
            let all = if same {
                opacity
            } else {
                opacity * opacities[index]
            };
            self.ase.frames[index].cels.push(Cel {
                layer: at,
                drawing,
                at: place,
                opacity: unit(all),
                note,
            });
        }
        self.views = views;
        if cels.is_none() {
            self.apart(entity, &mut layer, at);
        }
        layer.background = self.is_background(entity, &layer, at);
        self.ase.layers.push(layer);
    }

    /// A still layer's opacity as the layer's and the cel's own, as the
    /// file it came from had them.
    fn apart(&mut self, entity: &Entity, layer: &mut Layer, at: usize) {
        let Some(Value::Map(kept)) = entity.property(KEPT) else {
            return;
        };
        let part = |key: &str| u8::try_from(kept.get(key)?.as_i64()?).ok();
        let (Some(whole), Some(cel)) = (part("opacity"), part("cel-opacity")) else {
            return;
        };
        let both = f32::from(whole) / 255.0 * f32::from(cel) / 255.0;
        if unit(both) == layer.opacity
            && let [frame] = self.ase.frames.as_mut_slice()
            && let Some(shown) = frame.cels.iter_mut().find(|cel| cel.layer == at)
        {
            layer.opacity = whole;
            shown.opacity = cel;
        }
    }

    /// A background is the lowest layer and has no clear pixels anywhere.
    fn is_background(&self, entity: &Entity, layer: &Layer, at: usize) -> bool {
        let meant = layer.background || entity.class() == class::PAPER;
        meant
            && at == 0
            && layer.depth == 0
            && layer.opacity == 255
            && layer.blend == BlendMode::Normal
            && self.ase.frames.iter().all(|frame| {
                let cel = frame.cels.iter().find(|cel| cel.layer == at);
                let drawing = cel.and_then(|cel| self.ase.drawings.get(cel.drawing));
                cel.is_some_and(|cel| cel.at == [0, 0] && cel.opacity == 255)
                    && drawing.is_some_and(|drawing| {
                        [drawing.width, drawing.height] == self.size
                            && drawing.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
                    })
            })
    }

    /// Notes what `entity` has that the file cannot say.
    fn look(&mut self, entity: &Entity) {
        match entity.class() {
            doc::TEXT => self.seen.text = true,
            class::LAYER | class::PAPER | class::FOLDER => {}
            three if three == crate::three::CLASS => self.seen.three = true,
            _ => self.seen.shapes = true,
        }
    }

    /// The opacity a layer shows with: its own, and that of the folders
    /// around it that lay their layers on one by one.
    fn opacity(&self, info: &LayerInfo, view: &FrameView) -> f32 {
        let mut all = view.opacity_of(info.id).unwrap_or(info.style.opacity);
        for folder in doc::folders_around(self.arena, info.id) {
            if doc::folder_blend(self.arena, folder) != BlendMode::Through {
                break;
            }
            let own = || {
                let folder = self.stack.iter().find(|info| info.id == folder);
                folder.map_or(1.0, |info| info.style.opacity)
            };
            all *= view.opacity_of(folder).unwrap_or_else(own);
        }
        all
    }

    /// What an animation folder shows, with the cel's own opacity and
    /// note.
    fn cel(
        &mut self,
        folder: &LayerInfo,
        cels: &[LayerInfo],
        view: &FrameView,
    ) -> Option<((usize, [i32; 2]), f32, Note)> {
        let mut shown = cels
            .iter()
            .filter(|cel| cel.style.visible && !view.hidden.contains(&cel.id));
        let cel = shown.next()?;
        let one = shown.next().is_none();
        let entity = self.arena.get_by_id(cel.id).ok()?;
        if one && self.is_plain(folder, view) && self.is_plain(cel, view) {
            let placed = self.cut(cel.id)?;
            let opacity = view.opacity_of(cel.id).unwrap_or(cel.style.opacity);
            return Some((placed, opacity, note_of(entity, "")));
        }
        let note = note_of(entity, "");
        self.drawn(folder, view).map(|placed| (placed, 1.0, note))
    }

    /// What a layer that is no folder shows.
    fn pixels(&mut self, info: &LayerInfo, view: &FrameView) -> Placed {
        if self.is_plain(info, view) {
            self.cut(info.id)
        } else {
            self.drawn(info, view)
        }
    }

    /// Whether the layer's pixels show as they are, its opacity aside.
    fn is_plain(&mut self, info: &LayerInfo, view: &FrameView) -> bool {
        let id = info.id;
        let Ok(entity) = self.arena.get_by_id(id) else {
            return false;
        };
        let folder = doc::is_folder(self.arena, id);
        if !folder && (info.kind != LayerKind::Raster || entity.class() == crate::three::CLASS) {
            return false;
        }
        let around = doc::folders_around(self.arena, id);
        let mut plain = true;
        let masked =
            |id: EntityId| doc::mask_of(self.arena, id).is_some() && doc::mask_on(self.arena, id);
        if masked(id) || around.iter().any(|folder| masked(*folder)) {
            self.seen.masks = true;
            plain = false;
        }
        if info.style.clip {
            self.seen.clipped = true;
            plain = false;
        }
        let colored = |id: EntityId| {
            let entity = self.arena.get_by_id(id);
            entity.is_ok_and(|entity| Effects::of(entity, self.dpi).color.is_some())
        };
        if !Effects::of(entity, self.dpi).is_plain()
            || entity.property("shade.version").is_some()
            || around.iter().any(|folder| colored(*folder))
            || view
                .fx
                .iter()
                .any(|(moved, _)| *moved == id || around.contains(moved))
        {
            self.seen.effects = true;
            plain = false;
        }
        if view.warp(self.arena, id).is_some() || view.pins.iter().any(|(moved, _)| *moved == id) {
            self.seen.moves = true;
            plain = false;
        }
        plain
            && (folder
                || doc::raster(self.arena, id)
                    .is_some_and(|raster| raster.format() == PixelFormat::Rgba8))
    }

    /// A plain layer's pixels, cut to where there are any.
    fn cut(&mut self, id: EntityId) -> Placed {
        if let Some(known) = self.plain.get(&id) {
            return *known;
        }
        let offset = self.arena.get_by_id(id).ok().map(|entity| {
            let side = |key| entity.property(key).and_then(Value::as_i64);
            [picture::X, picture::Y].map(|key| side(key).unwrap_or_default())
        });
        let raster = doc::raster(self.arena, id);
        let placed = offset
            .zip(raster)
            .and_then(|(at, raster)| self.add(raster, at));
        self.plain.insert(id, placed);
        placed
    }

    /// Adds `raster`, whose corner is at `from`, cut to where it has
    /// pixels. `None` for an empty one.
    fn add(&mut self, raster: &RasterTile2D, from: [i64; 2]) -> Placed {
        let rect = used(raster)?;
        let [x, y, width, height] = rect;
        let cut = raster.cut(rect)?;
        let bytes = cut.bytes()?;
        let mut hasher = DefaultHasher::new();
        (rect[2..]).hash(&mut hasher);
        bytes.hash(&mut hasher);
        let at = [from[0] + i64::from(x), from[1] + i64::from(y)];
        let at = at.map(|side| side.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        // Only what one layer shows again is the same cel again.
        let layer = self.ase.layers.len();
        let known = self.known.entry((layer, hasher.finish())).or_default();
        for index in known.iter() {
            let drawing = &self.ase.drawings[*index];
            if [drawing.width, drawing.height] == [width, height] && *drawing.rgba == *bytes {
                return Some((*index, at));
            }
        }
        known.push(self.ase.drawings.len());
        Some((self.ase.add(width, height, bytes), at))
    }

    /// A layer or folder drawn as it looks by itself.
    fn drawn(&mut self, info: &LayerInfo, view: &FrameView) -> Placed {
        let inside: Vec<EntityId> = self
            .stack
            .iter()
            .map(|layer| layer.id)
            .filter(|id| *id == info.id || doc::folders_around(self.arena, *id).contains(&info.id))
            .collect();
        // Nothing moves: the same cels look the same, over the same base.
        let key = is_still(view).then(|| {
            let base = self.base(info).filter(|_| info.style.clip);
            let base = base.map(|base| self.inside(base.id)).unwrap_or_default();
            let all = inside.iter().chain(&base);
            let shown = all.filter(|id| !view.hidden.contains(id));
            (info.id, shown.copied().collect::<Vec<_>>())
        });
        if let Some(known) = key.as_ref().and_then(|key| self.looks.get(key)) {
            return *known;
        }
        let pixels = self.look_of(info, &inside, view);
        let placed = pixels.and_then(|raster| self.add(&raster, [0, 0]));
        if let Some(key) = key {
            self.looks.insert(key, placed);
        }
        placed
    }

    /// The pixels of `info` on the canvas, its opacity and mode left out.
    fn look_of(
        &self,
        info: &LayerInfo,
        inside: &[EntityId],
        view: &FrameView,
    ) -> Option<RasterTile2D> {
        let [width, height] = self.size;
        let mut bytes = self.alone(info.id, inside, view, true);
        let pixels = bytes.as_chunks_mut::<4>().0;
        // The masks of the folders that are groups of the file.
        let around = doc::folders_around(self.arena, info.id);
        let grouped = around
            .iter()
            .position(|folder| doc::folder_blend(self.arena, *folder) != BlendMode::Through)
            .unwrap_or(around.len());
        for folder in &around[grouped..] {
            let mask = doc::mask_of(self.arena, *folder)
                .filter(|_| doc::mask_on(self.arena, *folder))
                .and_then(|mask| doc::raster(self.arena, mask))
                .zip(doc::mask_offset(self.arena, *folder));
            if let Some((mask, [left, top])) = mask {
                each(pixels, width, |pixel, x, y| {
                    let cover = doc::cover(mask, i64::from(x) - left, i64::from(y) - top);
                    pixel[3] = unit(f32::from(pixel[3]) / 255.0 * cover);
                });
            }
        }
        // With nothing below it to clip to, a clipped layer shows whole.
        if let Some(base) = self.base(info).filter(|_| info.style.clip) {
            let below = self.alone(base.id, &self.inside(base.id), view, false);
            let shown = self.base_shows(base, view);
            for (pixel, below) in pixels.iter_mut().zip(below.as_chunks::<4>().0) {
                let cover = if shown {
                    f32::from(below[3]) / 255.0
                } else {
                    0.0
                };
                pixel[3] = unit(f32::from(pixel[3]) / 255.0 * cover);
            }
        }
        for pixel in pixels {
            if pixel[3] == 0 {
                *pixel = [0; 4];
            }
        }
        RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, bytes).ok()
    }

    fn inside(&self, id: EntityId) -> Vec<EntityId> {
        let stack = self.stack.iter().map(|layer| layer.id);
        stack
            .filter(|layer| *layer == id || doc::folders_around(self.arena, *layer).contains(&id))
            .collect()
    }

    /// What a clipped layer clips to, as the compositor finds it: the
    /// nearest row below that is not clipped. A Through folder is no row
    /// of its own, its layers are, and any other folder is one and keeps
    /// its layers to itself.
    fn base(&self, info: &LayerInfo) -> Option<&LayerInfo> {
        let through = |id| doc::folder_blend(self.arena, id) == BlendMode::Through;
        let home = |id| {
            let mut around = doc::folders_around(self.arena, id).into_iter();
            around.find(|folder| !through(*folder))
        };
        let (at, own) = (
            self.stack.iter().position(|layer| layer.id == info.id)?,
            home(info.id),
        );
        self.stack[..at].iter().rev().find(|layer| {
            let row = if doc::is_folder(self.arena, layer.id) {
                !through(layer.id)
            } else {
                let entity = self.arena.get_by_id(layer.id);
                entity.is_ok_and(|entity| entity.class() != doc::CORRECTION)
            };
            row && !layer.style.clip && home(layer.id) == own
        })
    }

    /// Whether `base` shows in `view`, with the Through folders it is in.
    fn base_shows(&self, base: &LayerInfo, view: &FrameView) -> bool {
        let around = doc::folders_around(self.arena, base.id).into_iter();
        let through =
            around.take_while(|id| doc::folder_blend(self.arena, *id) == BlendMode::Through);
        base.style.visible
            && !base.style.draft
            && !view.hidden.contains(&base.id)
            && self
                .stack
                .iter()
                .filter(|layer| through.clone().any(|id| id == layer.id))
                .all(|folder| folder.style.visible)
    }

    /// `id` by itself in `view`, over the canvas. `whole` leaves out the
    /// opacities that the file keeps beside the pixels.
    fn alone(&self, id: EntityId, inside: &[EntityId], view: &FrameView, whole: bool) -> Vec<u8> {
        let others = self.stack.iter().map(|layer| layer.id).filter(|other| {
            !inside.contains(other)
                && !doc::is_folder(self.arena, *other)
                // A 3D world still has to see them.
                && crate::three::world::owner(self.arena, *other).is_none()
        });
        let mut view = view.clone();
        view.hidden.extend(others);
        view.hidden.remove(&id);
        view.alone = Some(id);
        if whole {
            let around = doc::folders_around(self.arena, id);
            let full = std::iter::once(id).chain(around).map(|id| (id, 1.0));
            view.opacities = full.chain(view.opacities).collect();
        }
        alone_pixels(self.arena, self.picture, &view, self.size)
    }
}

/// Whether nothing in `view` moves or changes but the cels it hides.
fn is_still(view: &FrameView) -> bool {
    *view
        == FrameView {
            hidden: view.hidden.clone(),
            ..FrameView::default()
        }
}

fn each(pixels: &mut [[u8; 4]], width: u32, mut change: impl FnMut(&mut [u8; 4], u32, u32)) {
    for (y, row) in (0..).zip(pixels.chunks_exact_mut(width as usize)) {
        for (x, pixel) in (0..).zip(row) {
            change(pixel, x, y);
        }
    }
}

/// Where `raster` has pixels that show: left, top, width and height.
pub(super) fn used(raster: &RasterTile2D) -> Option<[u32; 4]> {
    let rows = raster
        .bytes()?
        .as_chunks::<4>()
        .0
        .chunks_exact(raster.width() as usize);
    let shows = |pixel: &[u8; 4]| pixel[3] > 0;
    let (mut left, mut right) = (usize::MAX, 0);
    let (mut top, mut bottom) = (None, 0);
    for (y, row) in rows.enumerate() {
        if let Some(first) = row.iter().position(shows) {
            let last = row.iter().rposition(shows).unwrap_or(first);
            left = left.min(first);
            right = right.max(last + 1);
            top = top.or(Some(y));
            bottom = y + 1;
        }
    }
    let top = top?;
    Some([left, top, right - left, bottom - top].map(|side| side as u32))
}

fn note(kept: Option<&BTreeMap<String, Value>>, prefix: &str) -> Note {
    let value = |key: &str| kept.and_then(|map| map.get(&format!("{prefix}{key}")));
    Note {
        text: value("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        color: value("color")
            .and_then(Value::as_i64)
            .map(|color| (color as u32).to_be_bytes()),
    }
}

fn note_of(entity: &Entity, prefix: &str) -> Note {
    match entity.property(KEPT) {
        Some(Value::Map(map)) => note(Some(map), prefix),
        _ => Note::default(),
    }
}

/// The palette of `ase` and how it keeps its colors: as the file did that
/// the picture came from, and in places of the palette when the picture
/// has a Color Set of its own and no other colors.
fn palette(
    arena: &Arena,
    picture: EntityId,
    colors: Option<&Colors>,
    ase: &mut Ase,
    seen: &mut Seen,
) {
    let was = kept_map(arena, picture).and_then(|map| map.get("mode")?.as_str());
    let stored = palette_of(arena, picture);
    let clear = stored.as_ref().map(|(_, clear)| *clear);
    if let Some((palette, clear)) = &stored {
        ase.palette.clone_from(palette);
        ase.clear = *clear;
    }
    let indexed = was.is_none_or(|mode| mode == mode_name(Mode::Indexed));
    if let Some(colors) = colors {
        let before = std::mem::take(&mut ase.palette);
        ase.palette = swatches(colors, &before, indexed.then_some(clear).flatten());
        if was.is_none() {
            // A new file needs a place for clear pixels.
            match ase.palette.iter().position(|swatch| swatch.rgba[3] == 0) {
                Some(empty) => ase.clear = u8::try_from(empty).unwrap_or_default(),
                None => {
                    ase.palette.insert(0, Swatch::default());
                    ase.clear = 0;
                }
            }
        }
    }
    if was == Some(mode_name(Mode::Gray)) {
        let gray = |drawing: &ase::Drawing| {
            let mut pixels = drawing.rgba.as_chunks::<4>().0.iter();
            pixels.all(|[r, g, b, _]| r == g && g == b)
        };
        if ase.drawings.iter().all(gray) {
            ase.mode = Mode::Gray;
            return;
        }
        seen.off_palette = true;
    } else if indexed && !ase.palette.is_empty() {
        if ase.fits_palette() {
            ase.mode = Mode::Indexed;
            return;
        }
        seen.off_palette = was.is_some();
    }
    ase.mode = Mode::Rgba;
    if ase.palette.is_empty() {
        ase.palette = used_colors(ase);
    }
}

/// A Color Set as a palette. `before` is the one the picture came with,
/// for what a Color Set does not keep: how clear a color is, and the
/// color under the `clear` place.
fn swatches(colors: &Colors, before: &[Swatch], clear: Option<u8>) -> Vec<Swatch> {
    let mut out: Vec<Swatch> = colors
        .iter()
        .enumerate()
        .map(|(at, cell)| {
            let known = before.get(at);
            match cell {
                Some(([r, g, b], name)) => Swatch {
                    rgba: match known {
                        Some(known) if known.rgba[..3] == [*r, *g, *b] => known.rgba,
                        _ => [*r, *g, *b, 255],
                    },
                    name: name.clone(),
                },
                None => known
                    .filter(|known| {
                        known.rgba[3] == 0 || clear.is_some_and(|clear| usize::from(clear) == at)
                    })
                    .cloned()
                    .unwrap_or_default(),
            }
        })
        .collect();
    // The clear colors at the end, which a Color Set leaves out.
    for (at, known) in before.iter().enumerate().skip(out.len()) {
        if known.rgba[3] != 0 && clear.is_none_or(|clear| usize::from(clear) != at) {
            break;
        }
        out.push(known.clone());
    }
    out
}

/// The colors of a picture that has few, for the palette of its file.
fn used_colors(ase: &Ase) -> Vec<Swatch> {
    let mut colors = BTreeSet::new();
    for drawing in &ase.drawings {
        let mut last = [0; 4];
        for pixel in drawing.rgba.as_chunks::<4>().0 {
            if *pixel == last || pixel[3] == 0 {
                continue;
            }
            last = *pixel;
            colors.insert(*pixel);
            if colors.len() > 255 {
                return Vec::new();
            }
        }
    }
    let clear = (!colors.is_empty()).then(Swatch::default);
    let colors = colors.into_iter().map(|rgba| Swatch {
        rgba,
        name: String::new(),
    });
    clear.into_iter().chain(colors).collect()
}

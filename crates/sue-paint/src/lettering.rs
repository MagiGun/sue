//! Text layers (Clip Studio Paint's Text tool): a raster layer of class
//! [`TEXT`] that keeps its words, font, size, ink and placement, and draws
//! them again with `sue_type::raster` after every edit, so text stays sharp
//! and editable. Clicked inside a balloon, the words center in it.

use egui::{Pos2, pos2};
use sue_core::txn::{ReplaceComponent, SetExtension, SetProperty};
use sue_core::{Color, ComponentType, EntityId, PixelFormat, RasterTile2D, Value};
use sue_model::TextMarks;
use sue_wm::AppletContext;

use crate::comic::balloons::Body;
use crate::studio::SuePaint;
use crate::tools::{STYLE_BOLD, STYLE_ITALIC, STYLE_STRIKE, STYLE_UNDERLINE};
use sue_type::raster::{Justify, TextSpec, caret_slots_runs};

mod fit;
mod follow;
pub mod native;
pub(crate) mod places;
mod spans;
mod words;

pub(crate) use fit::Fitted;
pub(crate) use follow::Follow;

/// The class of a text layer.
pub use crate::doc::TEXT;
const CONTENT: &str = "text.content";
const FONT: &str = "text.font";
const SIZE: &str = "text.size";
const INK: &str = "text.color";
const AT_X: &str = "text.x";
const AT_Y: &str = "text.y";
const CENTER: &str = "text.center";
const VERTICAL: &str = "text.vertical";
/// Extra room between letters, in ems (`Float`).
const TRACKING: &str = "text.tracking";
/// Line spacing, times the font's own (`Float`).
const LEADING: &str = "text.leading";
/// How lines line up: `start`, `middle` or `end` (`Text`).
const JUSTIFY: &str = "text.justify";
/// The curve the words follow, `x,y;x,y;...` (`Text`; none when empty).
const PATH: &str = "text.path";
/// Where the drawn text is (`Text`, `x0,y0,x1,y1`), for clicking on it.
const BOX: &str = "text.box";
/// Readings over the words (ruby): a line each, `start,end,reading`.
const RUBY: &str = "text.ruby";
/// The style: heavier letters (`Bool`; off when missing).
const BOLD: &str = "text.bold";
/// The style: slanted letters (`Bool`).
const ITALIC: &str = "text.italic";
/// The style: a line under the words (`Bool`).
const UNDERLINE: &str = "text.underline";
/// The style: a line through the words (`Bool`).
const STRIKE: &str = "text.strike";
/// What Fit Text to Balloon last did ([`Fitted`]; missing: never).
const FIT: &str = "text.fit";

type Edit = sue_core::txn::Batch<sue_core::Arena>;

/// Readings use the same representation on a live text layer and on
/// a saved language of that layer.
pub(crate) fn decode_readings(text: &str) -> Vec<sue_type::raster::Ruby> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, ',');
            let start = parts.next()?.trim().parse().ok()?;
            let end = parts.next()?.trim().parse().ok()?;
            let text = parts.next()?.to_owned();
            (start < end && !text.is_empty()).then_some(sue_type::raster::Ruby {
                range: start..end,
                text,
            })
        })
        .collect()
}

pub(crate) fn encode_readings(readings: &[sue_type::raster::Ruby]) -> String {
    readings
        .iter()
        .map(|ruby| format!("{},{},{}", ruby.range.start, ruby.range.end, ruby.text))
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a text layer says and how.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lettering {
    pub content: String,
    pub font: String,
    pub size: f32,
    pub rgb: [u8; 3],
    pub at: [f32; 2],
    pub center: bool,
    pub vertical: bool,
    /// Extra room between letters, in ems.
    pub tracking: f32,
    /// Line spacing, times the font's own (0 for the font's own).
    pub leading: f32,
    /// How the lines line up with each other.
    pub justify: Justify,
    /// A curve the words follow (empty: straight lines).
    pub path: Vec<[f32; 2]>,
    /// Readings set small over some of the words (ruby, furigana).
    pub ruby: Vec<sue_type::raster::Ruby>,
    /// Bold, italic, underline and strike through.
    pub style: sue_type::raster::TextStyle,
    /// Inline overrides, in byte offsets of `content`.
    pub marks: TextMarks,
    /// What Fit Text to Balloon last did to them.
    pub fit: Option<Fitted>,
}

impl Lettering {
    /// New words at `at` in `rgb`.
    pub(crate) fn new(at: [f32; 2], rgb: [u8; 3]) -> Self {
        Self {
            content: String::new(),
            font: String::new(),
            size: 48.0,
            rgb,
            at,
            center: false,
            vertical: false,
            tracking: 0.0,
            leading: 0.0,
            justify: Justify::Start,
            path: Vec::new(),
            ruby: Vec::new(),
            style: sue_type::raster::TextStyle::default(),
            marks: TextMarks::new(),
            fit: None,
        }
    }

    /// The words moved by `by`, then all of it drawn `scale` times as
    /// large.
    pub(crate) fn moved(&self, by: [f32; 2], scale: f32) -> Self {
        let place = |[x, y]: [f32; 2]| [(x + by[0]) * scale, (y + by[1]) * scale];
        let mut out = self.clone();
        out.at = place(out.at);
        out.size *= scale;
        for point in &mut out.path {
            *point = place(*point);
        }
        out
    }

    /// Where the words begin: the place `at` names when they do not center
    /// on it.
    pub(crate) fn corner(&self) -> [f32; 2] {
        let runs = self.runs();
        let first = |center| {
            let spec = TextSpec {
                center,
                ..self.spec()
            };
            caret_slots_runs(&spec, &runs).first().map(|slot| slot.top)
        };
        match (self.center, first(true), first(false)) {
            (true, Some(a), Some(b)) => [self.at[0] + a[0] - b[0], self.at[1] + a[1] - b[1]],
            _ => self.at,
        }
    }

    /// Sets `reading` over the characters in `range` (taking away any
    /// reading it overlaps); an empty reading takes them away only.
    pub(crate) fn set_ruby(&mut self, range: std::ops::Range<usize>, reading: &str) {
        if range.start >= range.end {
            return;
        }
        self.ruby
            .retain(|ruby| ruby.range.end <= range.start || ruby.range.start >= range.end);
        let reading = reading.trim();
        if !reading.is_empty() {
            self.ruby.push(sue_type::raster::Ruby {
                range,
                text: reading.replace('\n', " "),
            });
            self.ruby.sort_by_key(|ruby| ruby.range.start);
        }
    }

    /// Keeps the readings on their words after the words changed from
    /// `before`: readings past the change move with it, readings in it
    /// go.
    pub(crate) fn follow_edit(&mut self, before: &str) {
        if !self.has_ranges() || before == self.content {
            return;
        }
        let old: Vec<char> = before.chars().collect();
        let new: Vec<char> = self.content.chars().collect();
        let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
        let tail = old[head..]
            .iter()
            .rev()
            .zip(new[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (old_end, new_end) = (old.len() - tail, new.len() - tail);
        self.move_readings(head, old_end, new_end);
        if !self.marks.marks().is_empty() {
            let bytes = |chars: &[char]| chars.iter().map(|ch| ch.len_utf8()).sum::<usize>();
            self.move_marks(
                &[bytes(&old[..head])],
                bytes(&old[head..old_end]),
                bytes(&new[head..new_end]),
            );
        }
    }

    fn move_readings(&mut self, head: usize, old_end: usize, new_end: usize) {
        let shift = |n: usize| (n - old_end).saturating_add(new_end);
        self.ruby.retain_mut(|ruby| {
            if ruby.range.end <= head {
                true
            } else if ruby.range.start >= old_end {
                ruby.range = shift(ruby.range.start)..shift(ruby.range.end);
                true
            } else {
                false
            }
        });
        if let Some(fit) = self.fit.as_mut() {
            fit.wraps.retain_mut(|(at, _)| {
                if *at >= old_end {
                    *at = shift(*at);
                    true
                } else {
                    *at < head
                }
            });
        }
    }

    /// Apply all literal matches, preserving the readings on the words
    /// between them. Byte offsets from matching become character offsets.
    pub(crate) fn replace_words(&mut self, find: &str, replacement: &str) {
        if find.is_empty() || find == replacement {
            return;
        }
        if !self.marks.marks().is_empty() {
            let starts = self
                .content
                .match_indices(find)
                .map(|(at, _)| at)
                .collect::<Vec<_>>();
            self.move_marks(&starts, find.len(), replacement.len());
        }
        if !self.ruby.is_empty() || self.fit.is_some() {
            let old = find.chars().count();
            let new = replacement.chars().count();
            let (mut byte, mut index) = (0, 0);
            let mut starts = Vec::new();
            for (at, _) in self.content.match_indices(find) {
                index += self.content[byte..at].chars().count();
                starts.push(index);
                index += old;
                byte = at + find.len();
            }
            for from in starts.into_iter().rev() {
                self.move_readings(from, from + old, from + new);
            }
        }
        self.content = self.content.replace(find, replacement);
    }

    /// The words as `sue_type` lays them out.
    pub(crate) fn spec(&self) -> sue_type::raster::TextSpec<'_> {
        sue_type::raster::TextSpec {
            text: &self.content,
            font: &self.font,
            size: self.size,
            rgb: self.rgb,
            at: self.at,
            center: self.center,
            vertical: self.vertical,
            tracking: self.tracking,
            leading: self.leading,
            justify: self.justify,
            path: &self.path,
            ruby: &self.ruby,
            style: self.style,
        }
    }

    /// A text layer's lettering.
    pub(crate) fn of(entity: &sue_core::Entity) -> Option<Self> {
        if entity.class() != TEXT {
            return None;
        }
        let number = |key, default: f64| {
            entity
                .property(key)
                .and_then(Value::as_f64)
                .unwrap_or(default) as f32
        };
        let flag = |key| {
            entity
                .property(key)
                .and_then(Value::as_bool)
                .unwrap_or(false)
        };
        let text = |key| {
            entity
                .property(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let rgb = match entity.property(INK) {
            Some(Value::Color(color)) => crate::color::bytes(color.rgb),
            _ => [0, 0, 0],
        };
        Some(Self {
            content: text(CONTENT),
            marks: entity.ext::<TextMarks>().cloned().unwrap_or_default(),
            font: text(FONT),
            size: number(SIZE, 48.0),
            rgb,
            at: [number(AT_X, 0.0), number(AT_Y, 0.0)],
            center: flag(CENTER),
            vertical: flag(VERTICAL),
            tracking: number(TRACKING, 0.0),
            leading: number(LEADING, 0.0),
            // Centered words from before justification had centered lines.
            justify: match entity.property(JUSTIFY).and_then(Value::as_str) {
                Some("middle") => Justify::Middle,
                Some("end") => Justify::End,
                Some(_) => Justify::Start,
                None if flag(CENTER) => Justify::Middle,
                None => Justify::Start,
            },
            path: text(PATH)
                .split(';')
                .filter_map(|point| {
                    let (x, y) = point.split_once(',')?;
                    Some([x.trim().parse().ok()?, y.trim().parse().ok()?])
                })
                .collect(),
            ruby: decode_readings(&text(RUBY)),
            style: sue_type::raster::TextStyle {
                bold: flag(BOLD),
                italic: flag(ITALIC),
                underline: flag(UNDERLINE),
                strike: flag(STRIKE),
            },
            fit: Fitted::decode(&text(FIT)),
        })
    }

    /// The layer's pixels for a `width` by `height` picture, and where the
    /// text is.
    fn draw(&self, width: u32, height: u32) -> (Vec<u8>, Option<[f32; 4]>) {
        let mut pixels = vec![0; (width * height * 4) as usize];
        let covered =
            sue_type::raster::draw_runs(&mut pixels, width, height, &self.spec(), &self.runs());
        (pixels, covered)
    }

    /// [`Self::draw`] as the pixels of a layer, which take memory only
    /// where the words are.
    fn raster(&self, width: u32, height: u32) -> Option<(RasterTile2D, Option<[f32; 4]>)> {
        let (spec, runs) = (self.spec(), self.runs());
        let mut raster = RasterTile2D::blank(width, height, PixelFormat::Rgba8).ok()?;
        let ink = sue_type::raster::measure_runs(&spec, &runs).bounds;
        let [x0, y0, x1, y1] = ink.map_or([0; 4], |[x0, y0, x1, y1]| {
            [x0 - 1.0, y0 - 1.0, x1 + 2.0, y1 + 2.0].map(|value| value as u32)
        });
        let pixels = raster.bytes_mut_in([x0, y0, x1 - x0, y1 - y0])?;
        let covered = sue_type::raster::draw_runs(pixels, width, height, &spec, &runs);
        Some((raster, covered))
    }

    fn properties(&self, covered: Option<[f32; 4]>) -> Vec<(&'static str, Value)> {
        let [r, g, b] = self.rgb;
        let area = covered.map_or_else(String::new, |[x0, y0, x1, y1]| {
            format!("{x0},{y0},{x1},{y1}")
        });
        let mut out = vec![
            (CONTENT, Value::from(self.content.clone())),
            (FONT, Value::from(self.font.clone())),
            (SIZE, Value::from(f64::from(self.size))),
            (INK, Value::Color(Color::srgb8(r, g, b))),
            (AT_X, Value::from(f64::from(self.at[0]))),
            (AT_Y, Value::from(f64::from(self.at[1]))),
            (CENTER, Value::from(self.center)),
            (VERTICAL, Value::from(self.vertical)),
            (TRACKING, Value::from(f64::from(self.tracking))),
            (LEADING, Value::from(f64::from(self.leading))),
            (
                PATH,
                Value::from(
                    self.path
                        .iter()
                        .map(|[x, y]| format!("{x},{y}"))
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
            ),
            (
                JUSTIFY,
                Value::from(match self.justify {
                    Justify::Start => "start",
                    Justify::Middle => "middle",
                    Justify::End => "end",
                }),
            ),
            (RUBY, Value::from(encode_readings(&self.ruby))),
            (BOX, Value::from(area)),
            (BOLD, Value::from(self.style.bold)),
            (ITALIC, Value::from(self.style.italic)),
            (UNDERLINE, Value::from(self.style.underline)),
            (STRIKE, Value::from(self.style.strike)),
        ];
        if let Some(fit) = &self.fit {
            out.push((FIT, Value::from(fit.encode())));
        }
        out
    }
}

/// A new text layer entity holding `lettering` drawn on a `width` by
/// `height` page (Batch Import Text).
#[must_use]
pub(crate) fn text_layer(
    lettering: &Lettering,
    width: u32,
    height: u32,
) -> Option<sue_core::Entity> {
    let (raster, covered) = lettering.raster(width, height)?;
    let name: String = lettering
        .content
        .lines()
        .next()
        .unwrap_or(&tr!("text"))
        .chars()
        .take(24)
        .collect();
    let mut entity = sue_core::Entity::new(name, raster).with_class(TEXT);
    if !lettering.marks.marks().is_empty() {
        entity = entity.with_ext(lettering.marks.clone());
    }
    for (key, value) in lettering.properties(covered) {
        entity.properties_mut().set(key, value);
    }
    Some(entity)
}

/// A folder's lock also protects its lettering. A layer that went away
/// while an editor was open cannot receive an edit either.
pub(crate) fn locked(arena: &sue_core::Arena, layer: EntityId) -> bool {
    std::iter::once(layer)
        .chain(crate::doc::folders_around(arena, layer))
        .any(|id| {
            arena
                .get_by_id(id)
                .ok()
                .is_none_or(sue_model::picture::is_locked)
        })
}

/// Writes the new words and their readings together. Only the changed
/// pixel rectangle belongs in history, especially for a whole story.
#[must_use]
pub(crate) fn retext(
    arena: &sue_core::Arena,
    layer: EntityId,
    lettering: &Lettering,
    width: u32,
    height: u32,
) -> Option<Edit> {
    let entity = arena.get_by_id(layer).ok()?;
    if entity.class() != TEXT || locked(arena, layer) {
        return None;
    }
    let (raster, covered) = lettering.raster(width, height)?;
    let mut edit = Edit::new(tr!("edit-text"));
    let before = entity.ext::<TextMarks>();
    if lettering.marks.marks().is_empty() {
        if before.is_some() {
            edit = edit.then(SetExtension::remove(layer, TextMarks::NAME));
        }
    } else if before != Some(&lettering.marks) {
        edit = edit.then(SetExtension::set(layer, lettering.marks.clone()));
    }
    for (key, value) in lettering.properties(covered) {
        if entity.property(key) != Some(&value) {
            edit = edit.then(SetProperty::new(layer, key, value));
        }
    }
    if lettering.fit.is_none() && entity.property(FIT).is_some() {
        edit = edit.then(SetProperty::remove(layer, FIT));
    }
    if let Some(before) = crate::doc::raster(arena, layer)
        && before.format() == PixelFormat::Rgba8
        && (before.width(), before.height()) == (width, height)
    {
        if let Some(patch) = crate::doc::repainted(before, &raster) {
            edit = edit.then(sue_core::txn::RasterEdit::new(
                layer,
                tr!("edit-text"),
                vec![patch],
            ));
        }
        return Some(edit);
    }
    Some(edit.then(ReplaceComponent::new(layer, raster, tr!("edit-text"))))
}

/// Where a text layer's text is.
pub(crate) fn area_of(entity: &sue_core::Entity) -> Option<[f32; 4]> {
    let text = entity.property(BOX).and_then(Value::as_str)?;
    let values: Vec<f32> = text
        .split(',')
        .filter_map(|value| value.parse().ok())
        .collect();
    match values.as_slice() {
        &[x0, y0, x1, y1] => Some([x0, y0, x1, y1]),
        _ => None,
    }
}

impl SuePaint {
    /// The text layer whose words are at `p` (picture pixels): the
    /// current one, else the topmost that shows and can be changed.
    fn text_under(&self, arena: &sue_core::Arena, p: Pos2) -> Option<EntityId> {
        let on = |id: EntityId, room: f32| {
            let entity = arena.get_by_id(id).ok().filter(|e| e.class() == TEXT)?;
            let [x0, y0, x1, y1] = area_of(entity)?;
            let [x, y] = sue_model::picture::LayerStyle::of(entity).offset;
            let (x, y) = (p.x - x as f32, p.y - y as f32);
            ((x0 - room..=x1 + room).contains(&x) && (y0 - room..=y1 + room).contains(&y))
                .then_some(id)
        };
        let doc = self.doc()?;
        if let Some(current) = doc.layer.and_then(|id| on(id, 8.0)) {
            return Some(current);
        }
        let view = self.frame_view(arena);
        let shows = |id: EntityId| {
            arena
                .get_by_id(id)
                .is_ok_and(|entity| sue_model::picture::LayerStyle::of(entity).visible)
                && view.as_ref().is_none_or(|view| !view.hidden.contains(&id))
        };
        crate::doc::layers(arena, doc.picture)
            .into_iter()
            .rev()
            .filter_map(|info| on(info.id, 0.0))
            .find(|id| {
                shows(*id)
                    && crate::doc::folders_around(arena, *id)
                        .into_iter()
                        .all(shows)
                    && !locked(arena, *id)
            })
    }

    /// A Text tool click at `p` (picture pixels), as in Clip Studio Paint:
    /// types into the text layer whose words it is on, centers new words
    /// in a balloon clicked inside, else starts new words there, typed
    /// right on the canvas.
    pub(crate) fn text_at(&mut self, p: Pos2, cx: &mut AppletContext<'_>) {
        // A click on the words being typed moves the caret there.
        if let Some(typing) = self.typing.as_mut()
            && typing.holds(p)
        {
            typing.quiet = false;
            typing.pick(p, false);
            return;
        }
        self.finish_typing(cx);
        let arena = &cx.world.arena;
        if let Some(layer) = self.text_under(arena, p)
            && let Some(entity) = arena.get_by_id(layer).ok()
            && let Some(lettering) = Lettering::of(entity)
        {
            if self.layer() != Some(layer) {
                self.pick_layers(arena, &[layer], crate::select::Op::Replace);
                self.reveal_layer_row(arena);
            }
            self.begin_typing(cx, Some(layer), lettering, Some(p));
            return;
        }
        let look = self.text_look();
        let mut lettering = Lettering::new([p.x, p.y], look.rgb);
        look.put(&mut lettering);
        // Inside a balloon without words: centered in it, and its words.
        let balloon = self.balloon_at(arena, [p.x, p.y]);
        let empty = balloon.filter(|(body, _)| body.accepts_text(arena));
        if let Some((_, [x0, y0, x1, y1])) = empty {
            lettering.at = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
            lettering.center = true;
            lettering.justify = Justify::Middle;
            lettering.size = ((y1 - y0).min(x1 - x0) / 5.0).clamp(12.0, 96.0);
        }
        self.begin_typing(cx, None, lettering, None);
        if let Some(typing) = self.typing.as_mut() {
            typing.balloon = empty.map(|(body, _)| body);
        }
    }

    /// Whether `p` (picture pixels) is on the words being typed.
    pub(crate) fn typing_holds(&self, p: Pos2) -> bool {
        self.typing.as_ref().is_some_and(|typing| typing.holds(p))
    }

    /// The Text tool's Text on Curve: the curve drawn, smoothed, becomes
    /// the line new words are typed along.
    pub(crate) fn text_on_curve(&mut self, points: &[[f32; 2]], cx: &mut AppletContext<'_>) {
        // A few pixels apart, then each point the mean of its neighbors.
        let mut spaced: Vec<[f32; 2]> = Vec::new();
        for point in points {
            if spaced
                .last()
                .is_none_or(|last| (last[0] - point[0]).hypot(last[1] - point[1]) >= 4.0)
            {
                spaced.push(*point);
            }
        }
        if spaced.len() < 2 {
            return;
        }
        let count = spaced.len();
        let path: Vec<[f32; 2]> = (0..count)
            .map(|index| {
                if index == 0 || index == count - 1 {
                    return spaced[index];
                }
                let (a, b, c) = (spaced[index - 1], spaced[index], spaced[index + 1]);
                [
                    (a[0] + b[0] * 2.0 + c[0]) / 4.0,
                    (a[1] + b[1] * 2.0 + c[1]) / 4.0,
                ]
            })
            .collect();
        self.finish_typing(cx);
        let look = self.text_look();
        let mut lettering = Lettering::new(path[0], look.rgb);
        look.put(&mut lettering);
        lettering.center = false;
        lettering.vertical = false;
        lettering.path = path;
        self.begin_typing(cx, None, lettering, None);
    }

    /// Writes `lettering` to `layer` (or a new text layer on top), drawn
    /// and kept, as one undo step.
    pub(crate) fn put_text(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: Option<EntityId>,
        lettering: &Lettering,
    ) {
        let Some([width, height]) = self
            .picture()
            .and_then(|picture| cx.world.arena.get_by_id(picture).ok())
            .and_then(sue_model::picture::size)
        else {
            return;
        };
        if lettering.content.trim().is_empty() {
            return;
        }
        match layer {
            Some(layer) => {
                if let Some(edit) = retext(&cx.world.arena, layer, lettering, width, height) {
                    Self::apply(cx, edit);
                } else {
                    cx.fail(tr!("story-text-protected"));
                }
            }
            None => {
                if let Some(made) = text_layer(lettering, width, height) {
                    self.land_layer(cx, made);
                }
            }
        }
    }
}

/// Words being typed on the canvas (Clip Studio Paint's Text tool): the
/// keys go to them, the canvas shows them as they grow, and they are kept
/// as one undo step when the typing ends.
pub(crate) struct Typing {
    /// A new draft remembers which balloon was clicked. No link exists
    /// until OK, and a later selection cannot retarget the new words.
    balloon: Option<Body>,
    /// The text layer being edited; `None` for new words.
    pub layer: Option<EntityId>,
    /// The words as typed so far.
    pub lettering: Lettering,
    /// How far its layer was moved. The words are placed from its corner.
    moved: egui::Vec2,
    /// The edited layer's pixels as they were (it shows empty while its
    /// words are typed over it).
    before: Option<Vec<u8>>,
    /// The picture typed in.
    picture: EntityId,
    /// The words drawn, what they say, and where (picture pixels).
    drawn: Option<(egui::TextureHandle, Lettering, [f32; 4])>,
    /// The caret's blink.
    blink: sue_type::caret::CaretBlink,
    /// Where the caret goes next frame, and the other end of what it picks
    /// (a click on the words, or a drag over them).
    place: Option<(usize, usize)>,
    /// The other end of what is picked: where a drag or Shift and a click
    /// pick from.
    anchor: usize,
    /// The Text tool's settings and the ink the words last took.
    settings: Look,
    /// The characters selected in the words, for a reading and a look of
    /// their own.
    pub selected: std::ops::Range<usize>,
    /// The ones whose look the Text tool's settings show.
    shown: std::ops::Range<usize>,
    /// Only the settings change, in Tool Property: no caret, and the keys
    /// stay where they are. It ends with the drag or the click there.
    pub quiet: bool,
    /// The reading typed in Tool Property.
    pub reading: String,
    /// The list of every character of the font, while it is open under the
    /// Symbols.
    pub characters: Option<sue_wm::fonts::CharacterList>,
}

impl Typing {
    /// Sets the reading typed over the selected characters.
    pub(crate) fn add_ruby(&mut self) {
        let reading = std::mem::take(&mut self.reading);
        self.lettering.set_ruby(self.selected.clone(), &reading);
    }

    /// Takes away the readings over the selected characters.
    pub(crate) fn remove_ruby(&mut self) {
        self.lettering.set_ruby(self.selected.clone(), "");
    }

    /// Whether a reading lies over the selected characters.
    pub(crate) fn has_ruby(&self) -> bool {
        self.lettering.ruby.iter().any(|ruby| {
            ruby.range.start < self.selected.end && ruby.range.end > self.selected.start
        })
    }
}

/// The Text tool's style bits (`tools::STYLE_*`) of `style`.
pub(crate) fn style_bits(style: sue_type::raster::TextStyle) -> u8 {
    [
        (style.bold, STYLE_BOLD),
        (style.italic, STYLE_ITALIC),
        (style.underline, STYLE_UNDERLINE),
        (style.strike, STYLE_STRIKE),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(0, |bits, (_, bit)| bits | bit)
}

pub(crate) fn text_style(bits: u8) -> sue_type::raster::TextStyle {
    sue_type::raster::TextStyle {
        bold: bits & STYLE_BOLD != 0,
        italic: bits & STYLE_ITALIC != 0,
        underline: bits & STYLE_UNDERLINE != 0,
        strike: bits & STYLE_STRIKE != 0,
    }
}

/// How the Text tool letters: everything but the words and where.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    pub font: String,
    pub size: f32,
    pub vertical: bool,
    pub center: bool,
    pub rgb: [u8; 3],
    pub tracking: f32,
    pub leading: f32,
    pub justify: Justify,
    pub style: sue_type::raster::TextStyle,
}

impl Look {
    /// The actual typography of an existing layer or draft.
    pub(crate) fn of(text: &Lettering) -> Self {
        Self {
            font: text.font.clone(),
            size: text.size,
            vertical: text.vertical,
            center: text.center,
            rgb: text.rgb,
            tracking: text.tracking,
            leading: text.leading,
            justify: text.justify,
            style: text.style,
        }
    }

    /// Shows it in the Text tool's settings (the color is the drawing
    /// color, which stays).
    fn show(&self, sub: &mut crate::tools::SubTool) {
        sub.font.clone_from(&self.font);
        sub.tip.size = self.size;
        sub.kind = u8::from(self.vertical);
        sub.whole = self.center;
        sub.tracking = self.tracking;
        sub.leading = self.leading;
        sub.justify = self.justify as u8;
        sub.text_style = style_bits(self.style);
    }

    /// `lettering` lettered this way.
    pub(crate) fn put(&self, lettering: &mut Lettering) {
        lettering.font.clone_from(&self.font);
        lettering.size = self.size;
        lettering.vertical = self.vertical;
        lettering.center = self.center;
        lettering.rgb = self.rgb;
        lettering.tracking = self.tracking;
        lettering.leading = self.leading;
        lettering.justify = self.justify;
        lettering.style = self.style;
    }
}

impl Typing {
    fn spec(&self) -> sue_type::raster::TextSpec<'_> {
        self.lettering.spec()
    }

    /// The frame round the words, in the picture.
    pub(crate) fn frame(&self) -> Option<[f32; 4]> {
        let room = self.lettering.size * 0.5;
        let [x0, y0, x1, y1] = self.area()?;
        let [x, y] = [self.moved.x, self.moved.y];
        Some([x0 + room + x, y0 + room + y, x1 - room + x, y1 - room + y])
    }

    fn slots(&self) -> Vec<sue_type::raster::CaretSlot> {
        sue_type::raster::caret_slots_runs(&self.spec(), &self.lettering.runs())
    }

    /// The picture area the words take, with room for letters that lean
    /// out of their places.
    fn area(&self) -> Option<[f32; 4]> {
        let room = self.lettering.size * 0.6;
        self.slots()
            .iter()
            .flat_map(|slot| [slot.top, slot.bottom])
            .fold(None, |area: Option<[f32; 4]>, [x, y]| {
                Some(area.map_or([x, y, x, y], |[x0, y0, x1, y1]| {
                    [x0.min(x), y0.min(y), x1.max(x), y1.max(y)]
                }))
            })
            .map(|[x0, y0, x1, y1]| [x0 - room, y0 - room, x1 + room, y1 + room])
    }

    /// The character nearest `p` (picture pixels).
    fn index_at(&self, p: Pos2) -> usize {
        let p = p - self.moved;
        let far = |slot: &sue_type::raster::CaretSlot| {
            pos2(
                (slot.top[0] + slot.bottom[0]) / 2.0,
                (slot.top[1] + slot.bottom[1]) / 2.0,
            )
            .distance_sq(p)
        };
        self.slots()
            .iter()
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .map_or(0, |slot| slot.index)
    }

    /// Whether `p` (picture pixels) is on the words.
    pub(crate) fn holds(&self, p: Pos2) -> bool {
        let p = p - self.moved;
        self.area()
            .is_some_and(|[x0, y0, x1, y1]| (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y))
    }
}

/// The color laid over the letters picked, see-through.
const PICKED: egui::Color32 = egui::Color32::from_rgba_unmultiplied_const(64, 128, 255, 90);

/// The hidden text box that takes the typed keys.
fn typing_id() -> egui::Id {
    egui::Id::unique("sue-paint-typing")
}

/// Release the canvas editor's keyboard as soon as the draft ends
/// or a touch sheet opens over it.
pub(crate) fn release_editor(ctx: &egui::Context) {
    ctx.memory_mut(|memory| memory.surrender_focus(typing_id()));
}

impl SuePaint {
    /// Starts typing `lettering` on the canvas, into `layer` or as new
    /// words, the caret at `place` (picture pixels) or at the end.
    fn begin_typing(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: Option<EntityId>,
        lettering: Lettering,
        place: Option<Pos2>,
    ) {
        self.finish_typing(cx);
        if layer.is_some_and(|layer| locked(&cx.world.arena, layer)) {
            cx.fail(tr!("story-text-protected"));
            return;
        }
        let Some(picture) = self.picture() else {
            return;
        };
        let mut before = None;
        if let Some(layer) = layer
            && let Some(bytes) =
                crate::doc::raster_mut(&mut cx.world.arena, layer).and_then(RasterTile2D::bytes_mut)
        {
            // The old words make way for the ones being typed.
            before = Some(bytes.to_vec());
            bytes.fill(0);
            self.refresh_all(cx);
        }
        // The Text tool shows the words' own settings.
        if self.toolbox.tool() == crate::tools::Tool::Text {
            Look::of(&lettering).show(self.toolbox.current_mut());
        }
        let settings = self.text_look();
        let moved = layer
            .and_then(|layer| cx.world.arena.get_by_id(layer).ok())
            .map_or(egui::Vec2::ZERO, |entity| {
                let [x, y] = sue_model::picture::LayerStyle::of(entity).offset;
                egui::vec2(x as f32, y as f32)
            });
        let mut typing = Typing {
            balloon: None,
            settings,
            layer,
            lettering,
            moved,
            before,
            picture,
            drawn: None,
            blink: sue_type::caret::CaretBlink::default(),
            place: None,
            anchor: 0,
            selected: 0..0,
            shown: 0..0,
            quiet: false,
            reading: String::new(),
            characters: None,
        };
        let caret = match place {
            Some(p) => typing.index_at(p),
            None => typing.lettering.content.chars().count(),
        };
        (typing.place, typing.anchor) = (Some((caret, caret)), caret);
        self.typing = Some(typing);
    }

    /// Ends the typing: the words are kept as one undo step (none when
    /// nothing changed).
    pub(crate) fn finish_typing(&mut self, cx: &mut AppletContext<'_>) {
        self.end_typing(cx, true);
    }

    /// Discard the draft without creating a layer or recording an edit.
    pub(crate) fn cancel_typing(&mut self, cx: &mut AppletContext<'_>) {
        self.end_typing(cx, false);
    }

    fn end_typing(&mut self, cx: &mut AppletContext<'_>, keep: bool) {
        let Some(mut typing) = self.typing.take() else {
            return;
        };
        // The tool letters as the layer again, not as the words picked last.
        typing.selected = 0..0;
        typing.show_look(self.toolbox.of_mut(crate::tools::Tool::Text));
        // Kept in the picture typed in, even when another tab is in front.
        let Some(index) = self
            .docs
            .iter()
            .position(|doc| doc.picture == typing.picture)
        else {
            return;
        };
        let active = std::mem::replace(&mut self.active, index);
        // An edited layer is hidden while the live preview is on top.
        // Cancel needs those pixels back, and OK needs them for undo.
        if let (Some(layer), Some(before)) = (typing.layer, typing.before.as_ref())
            && let Some(bytes) =
                crate::doc::raster_mut(&mut cx.world.arena, layer).and_then(RasterTile2D::bytes_mut)
            && bytes.len() == before.len()
        {
            bytes.copy_from_slice(before);
            self.refresh_all(cx);
        }
        if keep {
            self.keep_typed(cx, &typing);
        }
        self.active = active;
    }

    fn keep_typed(&mut self, cx: &mut AppletContext<'_>, typing: &Typing) {
        let unchanged = typing.layer.is_some_and(|layer| {
            cx.world
                .arena
                .get_by_id(layer)
                .ok()
                .and_then(Lettering::of)
                .is_some_and(|was| was == typing.lettering)
        });
        if let Some(body) = typing.balloon
            && !typing.lettering.content.trim().is_empty()
            && self.add_balloon_text(cx, body, &typing.lettering)
        {
            return;
        }
        if !unchanged {
            self.put_text(cx, typing.layer, &typing.lettering);
        }
    }

    /// How the Text tool letters now (the ink is the drawing color).
    fn text_look(&self) -> Look {
        let sub = self.toolbox.current();
        Look {
            font: sub.font.clone(),
            size: sub.tip.size,
            vertical: sub.kind == 1,
            center: sub.whole,
            rgb: self.drawing_color(),
            tracking: sub.tracking,
            leading: sub.leading,
            justify: match sub.justify {
                1 => Justify::Middle,
                2 => Justify::End,
                _ => Justify::Start,
            },
            style: text_style(sub.text_style),
        }
    }

    fn refresh_all(&mut self, cx: &AppletContext<'_>) {
        if let Some(doc) = self.doc_mut() {
            doc.compositor
                .refresh(&cx.world.arena, [0, 0, u32::MAX, u32::MAX]);
        }
    }

    /// The words being typed: drawn where they go, with a caret, the keys
    /// taken by a hidden text box. Esc, Ctrl and Enter, another tool or
    /// another document keep them.
    pub(crate) fn typing_ui(
        &mut self,
        ui: &mut egui::Ui,
        viewport: egui::Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
    ) {
        if self.typing.is_none() {
            self.follow_text(cx);
        }
        let Some(typing) = self.typing.as_ref() else {
            return;
        };
        // A field of Tool Property being typed in (a size, a reading, the
        // search of the font list) has the keys until it is done.
        let id = typing_id();
        let busy = ui.ctx().text_edit_focused() && !ui.memory(|memory| memory.has_focus(id));
        let sheet = self.sheet.is_some();
        let elsewhere = busy || typing.quiet || sheet;
        let done = self.toolbox.tool() != crate::tools::Tool::Text
            || self.picture() != Some(typing.picture)
            || self.dialog.is_some()
            || (typing.quiet
                && !busy
                && !ui.input(|input| input.pointer.any_down())
                && self.text_look() == typing.settings)
            || (!elsewhere
                && ui.input_mut(|input| {
                    // Escape closes the list of characters first.
                    (typing.characters.is_none()
                        && input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                        || input.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)
                }));
        if done {
            self.finish_typing(cx);
            return;
        }
        let Some(view) = self.doc().map(|doc| doc.view) else {
            return;
        };
        let motion = sue_type::caret::CaretMotion::new(&ui.visuals().text_cursor);
        if !elsewhere {
            for (key, bit) in words::STYLE_KEYS {
                if ui.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, key)) {
                    self.toolbox.current_mut().text_style ^= bit;
                }
            }
        }
        let look = self.text_look();
        let Some(typing) = self.typing.as_mut() else {
            return;
        };
        // A setting changed in Tool Property or a new color changes the
        // words being typed, those picked or all of them.
        if look != typing.settings {
            typing.restyle(look);
            // Another frame sees whether the change is over.
            ui.ctx().request_repaint();
        }
        let moved = typing.moved;
        let screen = |[x, y]: [f32; 2]| view.to_screen(viewport, size, pos2(x, y) + moved);
        let ctx = ui.ctx().clone();
        if sheet {
            release_editor(&ctx);
        }
        if let Some((caret, anchor)) = typing.place.take() {
            // The editor's id is shared by all that is typed: new words
            // must not bring cancelled ones back through its own Undo.
            let mut state = if typing.drawn.is_none() {
                egui::text_edit::TextEditState::default()
            } else {
                egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default()
            };
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::two(
                    egui::text::CCursor::new(anchor),
                    egui::text::CCursor::new(caret),
                )));
            state.store(&ctx, id);
        }
        let slots = typing.slots();
        let last = slots.len().saturating_sub(1);
        let range = egui::text_edit::TextEditState::load(&ctx, id)
            .and_then(|state| state.cursor.char_range());
        let caret = range.map_or(last, |range| usize::from(range.primary.index).min(last));
        if !elsewhere {
            let anchor = range.map_or(caret, |range| usize::from(range.secondary.index).min(last));
            typing.selected = caret.min(anchor)..caret.max(anchor);
            typing.anchor = anchor;
            typing.show_look(self.toolbox.current_mut());
        }
        // Two clicks pick a word, three its line.
        let clicks = ctx.input(|input| {
            let pointer = &input.pointer;
            let twice = pointer.button_double_clicked(egui::PointerButton::Primary);
            let thrice = pointer.button_triple_clicked(egui::PointerButton::Primary);
            (twice || thrice).then_some((pointer.interact_pos()?, thrice))
        });
        if let Some((pos, line)) = clicks
            && viewport.contains(pos)
            // The list of characters can lie over the words.
            && typing.characters.is_none()
        {
            let p = view.to_picture(viewport, size, pos);
            if typing.holds(p) {
                typing.pick_around(typing.index_at(p), line);
            }
        }
        let before = typing.lettering.content.clone();
        let (top, bottom) = slots
            .get(caret)
            .map_or((typing.lettering.at, typing.lettering.at), |slot| {
                (slot.top, slot.bottom)
            });
        // The hidden box sits on the caret, so a system's input method
        // opens its window there.
        let hidden = egui::Rect::from_min_size(screen(bottom), egui::vec2(1.0, 1.0));
        let edited = ui
            .scope_builder(egui::UiBuilder::new().max_rect(hidden), |ui| {
                let visuals = ui.visuals_mut();
                visuals.text_cursor.stroke = egui::Stroke::NONE;
                visuals.selection.bg_fill = egui::Color32::TRANSPARENT;
                visuals.selection.stroke = egui::Stroke::NONE;
                // Lines never wrap in the tiny box, so End and the arrows
                // go by the words' own lines.
                let mut lines = |ui: &egui::Ui, text: &dyn egui::TextBuffer, _: f32| {
                    let job = egui::text::LayoutJob::simple(
                        text.as_str().to_owned(),
                        egui::FontId::default(),
                        egui::Color32::TRANSPARENT,
                        f32::INFINITY,
                    );
                    ui.fonts_mut(|fonts| fonts.layout_job(job))
                };
                let response = ui.put(
                    hidden,
                    egui::TextEdit::multiline(&mut typing.lettering.content)
                        .id(id)
                        .layouter(&mut lines)
                        .frame(egui::Frame::NONE)
                        .text_color(egui::Color32::TRANSPARENT)
                        .desired_rows(1)
                        .desired_width(1.0),
                );
                // The keys stay with the words until the typing ends (or
                // while a field of Tool Property is typed in). Asked for
                // again, the focus would let go of the arrow keys.
                if !elsewhere && !response.has_focus() {
                    response.request_focus();
                }
                response.changed()
            })
            .inner;
        if edited {
            typing.lettering.follow_edit(&before);
        }
        // The words, drawn again when they change.
        let stale = typing
            .drawn
            .as_ref()
            .is_none_or(|(_, drawn, _)| *drawn != typing.lettering);
        if (edited || stale)
            && let Some([x0, y0, x1, y1]) = typing.area()
        {
            let (x0, y0) = (x0.floor(), y0.floor());
            // A long line can be wider than a texture may be: it is drawn
            // smaller then, and shown at its size.
            let most = ctx.input(|input| input.max_texture_side) as f32;
            let scale = (most / (x1 - x0).max(y1 - y0).ceil()).min(1.0);
            let [w, h] = [x1 - x0, y1 - y0]
                .map(|side| ((side * scale).ceil().max(1.0) as u32).min(most as u32));
            let (pixels, _) = typing.lettering.moved([-x0, -y0], scale).draw(w, h);
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels);
            let texture = ctx.load_texture("sue-paint-typing", image, egui::TextureOptions::LINEAR);
            typing.drawn = Some((
                texture,
                typing.lettering.clone(),
                [x0, y0, x0 + w as f32 / scale, y0 + h as f32 / scale],
            ));
        }
        let painter = ui.painter().with_clip_rect(viewport);
        if let Some((texture, _, [x0, y0, x1, y1])) = &typing.drawn {
            let corners = [[*x0, *y0], [*x1, *y0], [*x1, *y1], [*x0, *y1]].map(screen);
            let mut mesh = egui::Mesh::with_texture(texture.id());
            let uvs = [
                pos2(0.0, 0.0),
                pos2(1.0, 0.0),
                pos2(1.0, 1.0),
                pos2(0.0, 1.0),
            ];
            for (pos, uv) in corners.into_iter().zip(uvs) {
                mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv,
                    color: egui::Color32::WHITE,
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            painter.add(egui::Shape::mesh(mesh));
        }
        // The letters picked, in the color of the frame around the words.
        let mut mesh = egui::Mesh::default();
        for corners in typing.picked(&slots) {
            let first = mesh.vertices.len() as u32;
            for corner in corners {
                mesh.colored_vertex(screen(corner), PICKED);
            }
            mesh.add_triangle(first, first + 1, first + 2);
            mesh.add_triangle(first, first + 2, first + 3);
        }
        if !mesh.is_empty() {
            painter.add(egui::Shape::mesh(mesh));
        }
        if typing.quiet {
            return;
        }
        // Clip Studio Paint's frame around the words being typed.
        if let Some([x0, y0, x1, y1]) = typing.frame() {
            let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                .map(|[x, y]| view.to_screen(viewport, size, pos2(x, y)));
            let mut line = corners.to_vec();
            line.push(corners[0]);
            painter.extend(egui::Shape::dashed_line(
                &line,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(64, 128, 255)),
                4.0,
                3.0,
            ));
        }
        // The caret blinks as in Sue's editors.
        let look = typing.blink.frame(
            sue_type::caret::Frame {
                target: egui::Rect::from_two_pos(pos2(top[0], top[1]), pos2(bottom[0], bottom[1])),
                cause: ((caret as u64) << 32) | typing.lettering.content.len() as u64,
                shown: true,
                now: ctx.input(|input| input.time),
            },
            motion,
        );
        if look.lit {
            let bar = look.bar;
            let (a, b) = if typing.lettering.vertical {
                ([bar.max.x, bar.min.y], [bar.min.x, bar.min.y])
            } else {
                ([bar.min.x, bar.min.y], [bar.min.x, bar.max.y])
            };
            // Dark on a light edge, so it shows on any picture.
            for stroke in [
                egui::Stroke::new(3.5, egui::Color32::from_white_alpha(200)),
                egui::Stroke::new(1.5, egui::Color32::from_rgb(20, 20, 20)),
            ] {
                painter.line_segment([screen(a), screen(b)], stroke);
            }
        }
        if let Some(wake) = look.wake {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wake));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layer of words is known to be clear far from them, and holds all
    /// that is drawn.
    #[test]
    fn a_layer_of_words_holds_every_pixel_of_them() {
        for at in [
            [300.0, 260.0],
            [-20.0, 10.0],
            [590.0, 500.0],
            [900.0, 900.0],
        ] {
            for vertical in [false, true] {
                let mut words = Lettering::new(at, [10, 20, 30]);
                words.content = "Jag fly".to_owned();
                words.size = 70.0;
                words.vertical = vertical;
                words.style.bold = true;
                words.style.italic = true;
                words.style.underline = true;
                let (pixels, covered) = words.draw(600, 520);
                let (raster, area) = words.raster(600, 520).unwrap();
                assert_eq!(area, covered);
                assert!(raster.bytes() == Some(&pixels[..]), "{at:?} {vertical}");
                let all = RasterTile2D::from_bytes(600, 520, PixelFormat::Rgba8, pixels);
                let inked = crate::doc::inked(&all.unwrap());
                assert_eq!(crate::doc::inked(&raster), inked);
            }
        }
    }

    #[test]
    fn lettering_reads_back_from_its_layer() {
        let lettering = Lettering {
            content: "Hello\nthere".to_owned(),
            marks: TextMarks::new(),
            font: String::new(),
            size: 30.0,
            rgb: [20, 40, 60],
            at: [12.0, 34.0],
            center: true,
            vertical: true,
            tracking: 0.25,
            leading: 1.5,
            justify: Justify::End,
            path: vec![[1.0, 2.0], [30.5, 40.0]],
            ruby: vec![sue_type::raster::Ruby {
                range: 0..2,
                text: "he, lo".to_owned(),
            }],
            style: sue_type::raster::TextStyle {
                bold: true,
                underline: true,
                ..sue_type::raster::TextStyle::default()
            },
            fit: Some(Fitted {
                asked: 48.0,
                set: 30.0,
                wraps: vec![(5, " \u{3000}".to_owned())],
            }),
        };
        let (pixels, covered) = lettering.draw(200, 200);
        assert!(covered.is_some());
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[3] == 255)
        );
        let mut entity = sue_core::Entity::new(
            "Text",
            RasterTile2D::from_bytes(200, 200, PixelFormat::Rgba8, pixels).unwrap(),
        )
        .with_class(TEXT);
        for (key, value) in lettering.properties(covered) {
            entity.properties_mut().set(key, value);
        }
        assert_eq!(Lettering::of(&entity), Some(lettering));
        assert!(area_of(&entity).is_some());
    }

    #[test]
    fn words_of_a_moved_layer_are_typed_where_they_show() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            let page = paint.picture().unwrap();
            let size = cx.world.arena.get_by_id(page).ok();
            let [w, h] = size.and_then(sue_model::picture::size).unwrap();
            let mut words = Lettering::new([3.0, 4.0], [1, 2, 3]);
            words.content = "Title".to_owned();
            words.size = 8.0;
            let layer = text_layer(&words, w, h).unwrap();
            let layer = layer.with_property(sue_model::picture::X, 500_i64);
            let title = layer.id();
            let spawn = crate::doc::landed(&cx.world.arena, page, None, layer);
            assert!(SuePaint::apply(cx, spawn));
            let [x0, y0, x1, y1] = area_of(cx.world.arena.get_by_id(title).unwrap()).unwrap();
            let middle = (y0 + y1) / 2.0;
            // The end of the words, where they show.
            paint.text_at(pos2(x1 + 500.0, middle), cx);
            let typing = paint.typing.as_ref().unwrap();
            assert_eq!((typing.layer, typing.place), (Some(title), Some((5, 5))));
            assert!(typing.holds(pos2(x0 + 501.0, middle)));
            assert!(!typing.holds(pos2(x0 + 1.0, middle)));
            // A sign of the Symbols row lands at the caret, over what is
            // picked.
            let typing = paint.typing.as_mut().unwrap();
            typing.selected = 4..5;
            typing.insert("\u{2665}");
            typing.insert("!");
            assert_eq!(typing.lettering.content, "Titl\u{2665}!");
            assert_eq!(typing.place, Some((6, 6)));
            paint.finish_typing(cx);
            let entity = cx.world.arena.get_by_id(title).unwrap();
            assert_eq!(Lettering::of(entity).unwrap().content, "Titl\u{2665}!");
        });
    }

    #[test]
    fn readings_stay_on_their_words_as_the_words_change() {
        let mut lettering = Lettering::new([0.0, 0.0], [0, 0, 0]);
        lettering.content = "tokyo station".to_owned();
        lettering.set_ruby(0..5, "toukyou");
        lettering.set_ruby(6..13, "eki");
        // Typed before both: they move along.
        let before = lettering.content.clone();
        lettering.content = "big tokyo station".to_owned();
        lettering.follow_edit(&before);
        assert_eq!(lettering.ruby[0].range, 4..9);
        assert_eq!(lettering.ruby[1].range, 10..17);
        // A word changed under a reading: that reading goes.
        let before = lettering.content.clone();
        lettering.content = "big kyoto station".to_owned();
        lettering.follow_edit(&before);
        assert_eq!(lettering.ruby.len(), 1);
        assert_eq!(lettering.ruby[0].text, "eki");
        // A new reading over part of one replaces it; an empty one takes
        // it away.
        lettering.set_ruby(10..13, "sta");
        assert_eq!(lettering.ruby.len(), 1);
        lettering.set_ruby(10..13, "");
        assert!(lettering.ruby.is_empty());
    }
}

//! A picture's storyboard is an ordered list of views into its timelines.
//! Panels can hold a single drawing, play a range, or reverse a range.
//! Reordering or retiming a panel never rewrites source keys or exposures.

use super::{Edit, length, setup, timeline};
use crate::composite;
use std::collections::{BTreeMap, BTreeSet};
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, Rate, Value};

mod score;
pub use score::Score;

/// A UUID string that travels with a timeline when shown and set aside.
/// The holder entity is a temporary slot and cannot identify a timeline.
pub(super) const SOURCE_ID: &str = "anim.storyboard.source";
const BOARD: &str = "anim.storyboard";
/// Maximum number of panels per picture.
pub const MAX_PANELS: usize = 512;
/// Maximum length of one panel, in the storyboard's frames.
pub const MAX_FRAMES: u32 = 100_000;

/// One named timeline the current picture owns.
#[derive(Clone, Debug)]
pub struct Source {
    key: EntityId,
    holder: EntityId,
    revision: u64,
    tagged: bool,
    /// Name shown in the timeline chooser.
    pub name: String,
    /// Available frames including the last.
    pub length: u32,
    /// This timeline's own frame rate.
    pub rate: Rate,
}

/// One panel. Frame numbers are zero-based and both ends are included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panel {
    source: EntityId,
    /// Title shown on the card.
    pub title: String,
    /// Direction or dialogue for the shot.
    pub notes: String,
    /// First frame in the source timeline.
    pub first: u32,
    /// Last source frame, or the first again for a held drawing.
    pub last: u32,
    /// How many frames this panel takes on the board.
    pub duration: u32,
}

impl Panel {
    /// The source frame at this local time. A short panel skips frames,
    /// a long one holds them. Both endpoints survive when duration > 1.
    #[must_use]
    pub fn frame(&self, local: u32) -> u32 {
        if self.duration <= 1 || self.first == self.last {
            return self.first;
        }
        let den = u64::from(self.duration - 1);
        let span = u64::from(self.last.abs_diff(self.first));
        let t = u64::from(local.min(self.duration - 1));
        let offset = ((span * t + den / 2) / den) as u32;
        if self.first > self.last {
            self.first - offset
        } else {
            self.first + offset
        }
    }

    fn value(&self) -> Value {
        Value::Map(BTreeMap::from([
            ("timeline".to_owned(), Value::Text(self.source.to_string())),
            ("title".to_owned(), Value::Text(self.title.clone())),
            ("notes".to_owned(), Value::Text(self.notes.clone())),
            ("first".to_owned(), Value::Int(i64::from(self.first))),
            ("last".to_owned(), Value::Int(i64::from(self.last))),
            ("duration".to_owned(), Value::Int(i64::from(self.duration))),
        ]))
    }

    fn load(value: &Value) -> Option<Self> {
        let Value::Map(data) = value else { return None };
        let number = |name: &str| integer(data.get(name)?);
        let text = |name: &str| data.get(name)?.as_str();
        let title = text("title")?;
        let notes = text("notes")?;
        let first = number("first")?;
        let last = number("last")?;
        let duration = number("duration")?;
        if first >= MAX_FRAMES
            || last >= MAX_FRAMES
            || !(1..=MAX_FRAMES).contains(&duration)
            || title.len() > 1024
            || notes.len() > 4096
        {
            return None;
        }
        Some(Self {
            source: text("timeline")?.parse().ok()?,
            first,
            last,
            duration,
            title: title.to_owned(),
            notes: notes.to_owned(),
        })
    }
}

/// A frame held by one slot while a board is open. A cache can reuse
/// this for repeated drawings, including consecutive holds in a movie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Frame {
    picture: EntityId,
    holder: EntityId,
    frame: u32,
    camera: bool,
}

impl Frame {
    /// Sample one frame through its timeline's exposure sheet, camera,
    /// keyed layers and output crop without changing the active timeline.
    #[must_use]
    pub fn render(self, arena: &Arena, max: [u32; 2]) -> Option<(Vec<u8>, [u32; 2])> {
        let sequence = timeline(arena, self.holder)?;
        let view = setup::frame_on(
            arena,
            self.picture,
            sequence,
            self.frame,
            None,
            Some(self.camera),
        );
        let output = setup::OutputFrame::of(arena, self.picture).map(|frame| frame.rect());
        composite::preview_frame(arena, self.picture, max, &view, output)
    }
}

/// An editable draft. Source identity tags are written with the first
/// referencing panel only when the artist accepts the edit.
#[derive(Clone, Debug)]
pub struct Board {
    picture: EntityId,
    sources: Vec<Source>,
    active: usize,
    rate: Rate,
    /// Whether previews and exports look through the camera.
    pub camera: bool,
    /// Playback order, independent of source timeline order.
    pub panels: Vec<Panel>,
}

fn invalid() -> String {
    tr!("board-invalid")
}

fn integer(value: &Value) -> Option<u32> {
    let Value::Int(n) = value else { return None };
    u32::try_from(*n).ok()
}

impl Board {
    /// Load a board without writing IDs or changing any timeline. Refuse
    /// duplicate IDs and unsupported data rather than guessing a relink.
    pub fn open(arena: &Arena, picture: EntityId) -> Result<Self, String> {
        let page = arena.get_by_id(picture).map_err(|_| invalid())?;
        let sequence = timeline(arena, picture)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
        let mut seen = BTreeSet::new();
        let mut sources = Vec::new();
        for entry in setup::timelines(arena, picture) {
            let holder = entry.aside.unwrap_or(picture);
            let entity = arena.get_by_id(holder).map_err(|_| invalid())?;
            let tag = entity.property(SOURCE_ID);
            let key = match tag {
                Some(Value::Text(id)) => id.parse::<EntityId>().map_err(|_| invalid())?,
                None => EntityId::new(),
                _ => return Err(invalid()),
            };
            if key.is_nil() || !seen.insert(key) {
                return Err(invalid());
            }
            let source = timeline(arena, holder).ok_or_else(invalid)?;
            sources.push(Source {
                key,
                holder,
                tagged: tag.is_some(),
                revision: entity.revision(),
                name: entry.name,
                length: length(arena, holder),
                rate: source.rate,
            });
        }
        let active = sources
            .iter()
            .position(|s| s.holder == picture)
            .ok_or_else(invalid)?;
        let mut board = Self {
            picture,
            sources,
            active,
            rate: sequence.rate,
            camera: true,
            panels: Vec::new(),
        };
        if let Some(value) = page.property(BOARD) {
            let Value::Map(data) = value else {
                return Err(invalid());
            };
            let number = |name: &str| {
                data.get(name)
                    .and_then(integer)
                    .filter(|&n| n > 0)
                    .ok_or_else(invalid)
            };
            if number("version")? != 1 {
                return Err(invalid());
            }
            board.rate = Rate::new(number("rate")?, number("denominator")?);
            board.camera = data
                .get("camera")
                .and_then(Value::as_bool)
                .ok_or_else(invalid)?;
            let Some(Value::List(panels)) = data.get("panels") else {
                return Err(invalid());
            };
            if panels.len() > MAX_PANELS {
                return Err(invalid());
            }
            board.panels = panels
                .iter()
                .map(Panel::load)
                .collect::<Option<_>>()
                .ok_or_else(invalid)?;
        }
        if !(0.01..=1000.0).contains(&board.rate.as_f64()) {
            return Err(invalid());
        }
        Ok(board)
    }

    fn value(&self) -> Value {
        Value::Map(BTreeMap::from([
            ("version".to_owned(), Value::Int(1)),
            (
                "rate".to_owned(),
                Value::Int(i64::from(self.rate.numerator())),
            ),
            (
                "denominator".to_owned(),
                Value::Int(i64::from(self.rate.denominator())),
            ),
            ("camera".to_owned(), Value::Bool(self.camera)),
            (
                "panels".to_owned(),
                Value::List(self.panels.iter().map(Panel::value).collect()),
            ),
        ]))
    }

    /// Picture the board belongs to.
    #[must_use]
    pub fn picture(&self) -> EntityId {
        self.picture
    }

    /// Playback rate of the board. Switching timelines leaves it alone.
    #[must_use]
    pub fn rate(&self) -> Rate {
        self.rate
    }

    /// Source timelines in the same order as the timeline chooser.
    #[must_use]
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Index of the active timeline.
    #[must_use]
    pub fn active(&self) -> usize {
        self.active
    }

    /// The timeline of this panel, or none if it needs relinking.
    #[must_use]
    pub fn source(&self, index: usize) -> Option<usize> {
        let key = self.panels.get(index)?.source;
        self.sources.iter().position(|source| source.key == key)
    }

    /// Link to a different source and keep the interval within its bounds.
    pub fn relink(&mut self, index: usize, source: usize) {
        if let (Some(panel), Some(source)) = (self.panels.get_mut(index), self.sources.get(source))
        {
            panel.source = source.key;
            panel.first = panel.first.min(source.length - 1);
            panel.last = panel.last.min(source.length - 1);
        }
    }

    /// Add a panel to the draft. A still starts as a one-second hold.
    pub fn add(
        &mut self,
        source: usize,
        first: u32,
        last: u32,
        title: String,
    ) -> Result<usize, String> {
        if self.panels.len() >= MAX_PANELS {
            return Err(tr!("board-full"));
        }
        let source = self.sources.get(source).ok_or_else(invalid)?;
        if first.max(last) >= source.length {
            return Err(tr!("board-range"));
        }
        let seconds = if first == last {
            1.0
        } else {
            f64::from(first.abs_diff(last) + 1) / source.rate.as_f64()
        };
        let duration = (seconds * self.rate.as_f64())
            .round()
            .clamp(1.0, f64::from(MAX_FRAMES)) as u32;
        let index = self.panels.len();
        let title = if title.trim().is_empty() {
            tr!("board-default", number = index + 1)
        } else {
            title
        };
        self.panels.push(Panel {
            source: source.key,
            title,
            notes: String::new(),
            first,
            last,
            duration,
        });
        Ok(index)
    }

    /// Turn timeline labels into ordered panels. Each runs up to the next
    /// label, and the last one runs through the last timeline frame.
    pub fn add_labels(&mut self, arena: &Arena) -> Result<usize, String> {
        let source = &self.sources[self.active];
        let (length, rate) = (source.length, source.rate);
        let mut labels = setup::labels(arena, self.picture);
        labels.retain(|label| label.frame < length);
        labels.dedup_by_key(|l| l.frame);
        if labels.is_empty() {
            return Err(tr!("board-no-labels"));
        }
        if self.panels.len().saturating_add(labels.len()) > MAX_PANELS {
            return Err(tr!("board-full"));
        }
        let first = self.panels.len();
        for (i, label) in labels.iter().enumerate() {
            let end = labels.get(i + 1).map_or(length, |label| label.frame);
            let panel = self.add(self.active, label.frame, end - 1, label.name.clone())?;
            if label.frame == end - 1 {
                self.panels[panel].duration = (self.rate.as_f64() / rate.as_f64())
                    .round()
                    .clamp(1.0, f64::from(MAX_FRAMES))
                    as u32;
            }
        }
        Ok(first)
    }

    /// Total playback frames.
    #[must_use]
    pub fn frames(&self) -> u32 {
        self.panels
            .iter()
            .fold(0u32, |total, panel| total.saturating_add(panel.duration))
    }

    /// Board frame where a panel starts.
    #[must_use]
    pub fn start(&self, index: usize) -> u32 {
        self.panels
            .iter()
            .take(index)
            .fold(0u32, |total, panel| total.saturating_add(panel.duration))
    }

    /// Panel number and local frame at a board playback frame.
    #[must_use]
    pub fn at(&self, mut frame: u32) -> Option<(usize, u32)> {
        for (i, panel) in self.panels.iter().enumerate() {
            if frame < panel.duration {
                return Some((i, frame));
            }
            frame -= panel.duration;
        }
        None
    }

    /// Resolve a source without ever silently jumping to a replacement
    /// timeline or choosing a different frame after a timeline was trimmed.
    #[must_use]
    pub fn frame(&self, index: usize, local: u32) -> Option<Frame> {
        let source = &self.sources[self.source(index)?];
        let panel = &self.panels[index];
        if panel.first.max(panel.last) >= source.length || local >= panel.duration {
            return None;
        }
        Some(Frame {
            picture: self.picture,
            holder: source.holder,
            frame: panel.frame(local),
            camera: self.camera,
        })
    }

    /// A remembered panel takes precedence when several use this frame.
    #[must_use]
    pub fn current(&self, frame: u32, remembered: Option<usize>) -> Option<usize> {
        let covers = |i: usize| {
            self.source(i) == Some(self.active)
                && self.panels.get(i).is_some_and(|panel| {
                    (panel.first.min(panel.last)..=panel.first.max(panel.last)).contains(&frame)
                })
        };
        remembered
            .filter(|i| covers(*i))
            .or_else(|| (0..self.panels.len()).find(|&i| covers(i)))
    }

    /// Reject an unresolved card before playing, saving or exporting.
    pub fn validate(&self) -> Result<(), String> {
        if self.panels.len() > MAX_PANELS {
            return Err(tr!("board-full"));
        }
        for (i, panel) in self.panels.iter().enumerate() {
            if self.frame(i, 0).is_none() || panel.duration > MAX_FRAMES {
                return Err(tr!("board-relink", number = i + 1));
            }
            if panel.title.trim().is_empty() || panel.title.len() > 1024 || panel.notes.len() > 4096
            {
                return Err(tr!("board-title-error", number = i + 1));
            }
        }
        Ok(())
    }

    /// Commit the complete draft as one undo step. A jump to a different
    /// timeline swaps its slot first, then assigns any new identity tags
    /// to the correct post-swap slots.
    pub fn edit(&self, arena: &Arena, jump: Option<usize>) -> Result<Option<Edit>, String> {
        self.validate()?;
        if self.sources.iter().any(|source| {
            !arena
                .get_by_id(source.holder)
                .is_ok_and(|e| e.revision() == source.revision)
        }) {
            return Err(tr!("board-changed"));
        }
        let mut edit = Edit::new(tr!("board-edit"));
        let switch = match jump {
            Some(i) => {
                Some(self.frame(i, 0).ok_or_else(invalid)?.holder).filter(|id| *id != self.picture)
            }
            None => None,
        };
        if let Some(aside) = switch {
            edit =
                edit.then(setup::switch_timeline(arena, self.picture, aside).ok_or_else(invalid)?);
        }
        for source in &self.sources {
            if source.tagged || !self.panels.iter().any(|panel| panel.source == source.key) {
                continue;
            }
            let holder = match switch {
                Some(aside) if source.holder == self.picture => aside,
                Some(aside) if source.holder == aside => self.picture,
                _ => source.holder,
            };
            edit = edit.then(SetProperty::new(holder, SOURCE_ID, source.key.to_string()));
        }
        let page = arena.get_by_id(self.picture).map_err(|_| invalid())?;
        if self.panels.is_empty() {
            if page.property(BOARD).is_some() {
                edit = edit.then(SetProperty::remove(self.picture, BOARD))
            }
        } else {
            let value = self.value();
            if page.property(BOARD) != Some(&value) {
                edit = edit.then(SetProperty::new(self.picture, BOARD, value));
            }
        }
        Ok((!edit.is_empty()).then_some(edit))
    }
}

#[cfg(test)]
mod tests;

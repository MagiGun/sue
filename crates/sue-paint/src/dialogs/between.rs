//! Match vector strokes or guide raster drawings on a reduced proof.
//! Only Generate adds exposures to the document.

mod card;
mod controls;
mod guides;
mod marks;
mod raster;
#[cfg(test)]
mod tests;
mod timing;

use super::{Dialog, Footer, Outcome};
use crate::{anim, studio::SuePaint, three::world};
use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_picture::anim::between::{self, Pair, Plan};
use sue_wm::{AppletContext, Theme};
use timing::Schedule;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mode {
    #[default]
    Preview,
    Match,
    Bend,
}

#[derive(Clone)]
enum Before {
    Stroke(Pair),
    Matches(Vec<Pair>),
}

#[derive(Clone)]
struct Correction {
    selected: usize,
    pending: Option<usize>,
    anchor: Option<usize>,
    last: bool,
    before: Before,
}

#[derive(Clone)]
pub(crate) struct Review {
    picture: EntityId,
    folder: EntityId,
    revision: u64,
    plan: Plan,
    schedule: Schedule,
    mode: Mode,
    last: bool,
    // Index of a real pair. An unpaired first stroke may temporarily
    // await a destination in Match without inventing a Bend target.
    selected: usize,
    pending: Option<usize>,
    anchor: Option<usize>,
    undo: Vec<Correction>,
    card: card::Card,
    error: Option<String>,
    warning: Option<String>,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Between")
            .field("picture", &self.picture)
            .field("folder", &self.folder)
            .field("schedule", &self.schedule)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(
        arena: &Arena,
        picture: EntityId,
        folder: EntityId,
        frame: u32,
        fps: f64,
    ) -> Result<Self, String> {
        let plan = between::plan(arena, picture, folder, frame)?;
        let limit = plan.frame_limit(arena);
        if limit == 0 {
            return Err(tr!("between-vector-budget"));
        }
        let schedule = Schedule::new(plan.start, plan.end, limit, fps);
        let anchor = (!plan
            .pairs
            .first()
            .ok_or_else(|| tr!("between-choose"))?
            .anchors
            .is_empty())
        .then_some(0);
        Ok(Self {
            picture,
            folder,
            revision: arena.revision(),
            plan,
            schedule,
            mode: Mode::Preview,
            last: false,
            selected: 0,
            pending: None,
            anchor,
            undo: Vec::new(),
            card: card::Card::default(),
            error: None,
            warning: None,
        })
    }

    pub(super) fn can_apply(&self) -> bool {
        self.error.is_none() && self.schedule.valid()
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if arena.revision() != self.revision {
            self.error = Some(tr!("between-stale"));
        } else {
            self.layout(ui, theme, arena);
        }
        if let Some(message) = &self.error {
            super::note(ui, message, theme);
        }
        if self.can_apply() {
            Outcome::Open
        } else {
            Outcome::Invalid
        }
    }

    fn pair(&self) -> &Pair {
        &self.plan.pairs[self.selected]
    }

    fn source(&self) -> usize {
        self.pending.unwrap_or(self.pair().from)
    }

    fn select_source(&mut self, from: usize) {
        self.warning = None;
        if let Some(index) = self.plan.pair_index(from) {
            self.select(index);
        } else {
            self.pending = Some(from);
            self.card.clear_drag();
        }
    }

    fn select(&mut self, index: usize) {
        self.pending = None;
        if index != self.selected {
            self.selected = index;
            self.anchor = (!self.pair().anchors.is_empty()).then_some(0);
            self.card.clear_drag();
        }
    }

    fn fraction(&self) -> f32 {
        match self.mode {
            Mode::Preview => self.schedule.fraction(),
            Mode::Match => {
                if self.last {
                    1.
                } else {
                    0.
                }
            }
            Mode::Bend => 0.5,
        }
    }

    fn recall(&mut self) {
        let Some(change) = self.undo.pop() else {
            return;
        };
        match change.before {
            Before::Stroke(pair) => self.plan.pairs[change.selected] = pair,
            Before::Matches(pairs) => {
                if let Err(message) = self.plan.replace_pairs(pairs) {
                    self.warning = Some(message);
                    return;
                }
            }
        }
        self.selected = change.selected;
        self.pending = None;
        if self.mode == Mode::Match {
            self.pending = change.pending;
            self.last = change.last;
        }
        self.anchor = change.anchor;
        self.card.clear_drag();
        self.card.changed();
        self.warning = None;
    }

    fn remember(&mut self, matches: bool) {
        if self.undo.len() >= 24 {
            self.undo.remove(0);
        }
        // A new source can reorder every pair. Remember correspondence
        // only, and keep ordinary anchor moves to one stroke each.
        self.undo.push(Correction {
            selected: self.selected,
            pending: self.pending,
            anchor: self.anchor,
            last: self.last,
            before: if matches {
                Before::Matches(self.plan.pairs.clone())
            } else {
                Before::Stroke(self.pair().clone())
            },
        });
    }

    fn install_matches(&mut self, changed: Plan, from: usize) {
        self.remember(true);
        self.plan = changed;
        self.selected = self
            .plan
            .pair_index(from)
            .unwrap_or_else(|| self.selected.min(self.plan.pairs.len() - 1));
        self.pending = None;
        self.anchor = (!self.pair().anchors.is_empty()).then_some(0);
        self.card.clear_drag();
        self.card.changed();
        self.warning = None;
    }

    fn unpair(&mut self) {
        let from = self.source();
        let mut changed = self.plan.clone();
        if changed.unpair(from) {
            self.install_matches(changed, from);
            self.pending = Some(from);
            self.last = true;
        }
    }

    fn reset_matches(&mut self, arena: &Arena) {
        let mut changed = self.plan.clone();
        let fresh = between::plan(arena, self.picture, self.folder, self.plan.start);
        match fresh.and_then(|p| changed.replace_pairs(p.pairs)) {
            Ok(()) if changed.pairs != self.plan.pairs => {
                self.install_matches(changed, self.source());
            }
            Ok(()) => self.warning = None,
            Err(message) => self.warning = Some(message),
        }
    }

    fn match_to(&mut self, to: usize) {
        self.warning = None;
        let from = self.source();
        if self.pending.is_none() && self.pair().to == to {
            return;
        }
        let mut changed = self.plan.clone();
        if changed.rematch(from, to) {
            self.install_matches(changed, from);
        } else {
            self.warning = Some(tr!("between-match-types"));
        }
    }

    fn reverse(&mut self) {
        self.warning = None;
        self.remember(false);
        let pair = &mut self.plan.pairs[self.selected];
        pair.reverse = !pair.reverse;
        pair.anchors.clear();
        self.anchor = None;
        self.card.clear_drag();
        self.card.changed();
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Drawings {
    Vector(Box<Review>),
    Raster(Box<raster::Review>),
}

impl Drawings {
    fn open(
        arena: &Arena,
        picture: EntityId,
        folder: EntityId,
        frame: u32,
        fps: f64,
    ) -> Result<Self, String> {
        if between::raster::applicable(arena, picture, folder, frame) {
            raster::Review::new(arena, picture, folder, frame, fps)
                .map(|r| Self::Raster(Box::new(r)))
        } else {
            Review::new(arena, picture, folder, frame, fps).map(|r| Self::Vector(Box::new(r)))
        }
    }

    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: Some(tr!("between-apply")),
            ..Footer::ok_cancel()
        }
    }

    pub(super) fn can_apply(&self) -> bool {
        match self {
            Self::Vector(r) => r.can_apply(),
            Self::Raster(r) => r.can_apply(),
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        match self {
            Self::Vector(r) => r.show(ui, theme, arena),
            Self::Raster(r) => r.show(ui, theme, arena),
        }
    }
}

impl SuePaint {
    pub(crate) fn open_between(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let target = self.doc().and_then(|doc| {
            let sequence = anim::timeline(arena, doc.picture)?;
            let folder = if let Some((_, folder)) = self.world_cel_target(arena) {
                folder
            } else {
                if self
                    .layer()
                    .is_some_and(|layer| world::is_world(arena, layer))
                {
                    return None;
                }
                let track = self
                    .layer()
                    .and_then(|layer| anim::track_for_layer(arena, sequence, layer))
                    .unwrap_or(doc.track);
                anim::track_folder(sequence.tracks.get(track)?)?
            };
            Some((doc.picture, folder, doc.frame, anim::fps(sequence)))
        });
        let Some((picture, folder, frame, fps)) = target else {
            cx.fail(tr!("raster-guide-choose"));
            return;
        };
        match Drawings::open(arena, picture, folder, frame, fps) {
            Ok(review) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::Between(review));
            }
            Err(error) => cx.fail(error),
        }
    }

    pub(super) fn between_ok(&mut self, cx: &mut AppletContext<'_>, review: &mut Drawings) -> bool {
        let arena = &cx.world.arena;
        let (picture, folder, revision, schedule) = match &*review {
            Drawings::Vector(r) => (r.picture, r.folder, r.revision, &r.schedule),
            Drawings::Raster(r) => (r.picture, r.folder, r.revision, &r.schedule),
        };
        if self.picture() != Some(picture) || revision != arena.revision() {
            cx.fail(tr!("between-stale"));
            return false;
        }
        if !review.can_apply() {
            return false;
        }
        let frames = schedule.frames();
        let result = match &*review {
            Drawings::Vector(r) => r.plan.generate(arena, &frames, schedule.timing),
            Drawings::Raster(r) => {
                r.plan
                    .generate_reviewed(arena, &frames, schedule.timing, r.prepared())
            }
        };
        let (edit, inserted) = match result {
            Ok(result) => result,
            Err(error) => {
                cx.fail(error);
                return false;
            }
        };
        // A raster preview displays the exposure held at the playhead.
        // On threes and longer holds the nearest start may be the next
        // drawing. At the original keys prefer the adjacent new cel.
        let selected = match &*review {
            Drawings::Raster(_) => {
                let end = inserted.partition_point(|(frame, _)| *frame <= schedule.frame);
                inserted.get(end.saturating_sub(1))
            }
            Drawings::Vector(_) => inserted
                .iter()
                .min_by_key(|(frame, _)| frame.abs_diff(schedule.frame)),
        };
        let Some(&(frame, cel)) = selected else {
            return false;
        };
        if !Self::apply(cx, edit) {
            return false;
        }
        let track = anim::timeline(&cx.world.arena, picture)
            .and_then(|sequence| anim::track_of(sequence, folder));
        self.anim_ui.selection = None;
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
            doc.cel_lock = None;
            doc.show_lock = false;
            doc.frame = frame;
            doc.layer = Some(cel);
            doc.track = track.unwrap_or(doc.track);
            doc.picked.clear();
            doc.mask_edit = false;
        }
        self.timeline_view.reveal_current();
        true
    }
}

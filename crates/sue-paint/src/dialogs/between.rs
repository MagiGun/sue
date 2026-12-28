//! Match the actual vector strokes, edit their correspondence on a
//! reduced proof, and add only the chosen inbetween exposures on OK.

mod card;
mod controls;
mod guides;
mod marks;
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
pub(crate) struct Review {
    picture: EntityId,
    folder: EntityId,
    revision: u64,
    plan: Plan,
    schedule: Schedule,
    mode: Mode,
    last: bool,
    selected: usize,
    anchor: Option<usize>,
    undo: Vec<Vec<Pair>>,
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
            anchor,
            undo: Vec::new(),
            card: card::Card::default(),
            error: None,
            warning: None,
        })
    }

    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: Some(tr!("between-apply")),
            ..Footer::ok_cancel()
        }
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

    fn select(&mut self, index: usize) {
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
        if let Some(pairs) = self.undo.pop() {
            self.selected = pairs[0].from;
            for pair in pairs {
                let from = pair.from;
                self.plan.pairs[from] = pair;
            }
            self.anchor = (!self.pair().anchors.is_empty()).then_some(0);
            self.card.changed();
        }
    }

    fn remember(&mut self, mate: Option<usize>) {
        if self.undo.len() >= 24 {
            self.undo.remove(0);
        }
        let mut before = vec![self.pair().clone()];
        if let Some(index) = mate {
            before.push(self.plan.pairs[index].clone());
        }
        self.undo.push(before);
    }

    fn match_to(&mut self, to: usize) {
        self.warning = None;
        if self.pair().to == to {
            return;
        }
        let Some(other) = self.plan.pairs.iter().position(|p| p.to == to) else {
            return;
        };
        self.remember(Some(other));
        if self.plan.rematch(self.selected, to) {
            self.anchor = None;
            self.card.changed();
        } else {
            self.undo.pop();
            self.warning = Some(tr!("between-incompatible"));
        }
    }

    fn reverse(&mut self) {
        self.warning = None;
        self.remember(None);
        let pair = &mut self.plan.pairs[self.selected];
        pair.reverse = !pair.reverse;
        pair.anchors.clear();
        self.anchor = None;
        self.card.changed();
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
            cx.fail(tr!("between-choose"));
            return;
        };
        match Review::new(arena, picture, folder, frame, fps) {
            Ok(review) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::Between(Box::new(review)));
            }
            Err(error) => cx.fail(error),
        }
    }

    pub(super) fn between_ok(&mut self, cx: &mut AppletContext<'_>, review: &mut Review) -> bool {
        let arena = &cx.world.arena;
        if self.picture() != Some(review.picture) || review.revision != arena.revision() {
            cx.fail(tr!("between-stale"));
            return false;
        }
        if !review.can_apply() {
            return false;
        }
        let frames = review.schedule.frames();
        let (edit, inserted) = match review.plan.generate(arena, &frames, review.schedule.timing) {
            Ok(result) => result,
            Err(error) => {
                cx.fail(error);
                return false;
            }
        };
        let Some(&(frame, cel)) = inserted
            .iter()
            .min_by_key(|(frame, _)| frame.abs_diff(review.schedule.frame))
        else {
            return false;
        };
        if !Self::apply(cx, edit) {
            return false;
        }
        let track = anim::timeline(&cx.world.arena, review.picture)
            .and_then(|sequence| anim::track_of(sequence, review.folder));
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

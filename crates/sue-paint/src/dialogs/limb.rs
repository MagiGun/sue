//! Bind and animate two-part cutouts in the timeline's own composited view.
//! All pointer and number edits stay in the draft until Apply.

mod controls;
mod proof;
mod strip;
#[cfg(test)]
mod tests;

use super::{Dialog, Footer, Outcome};
use crate::{anim, studio::SuePaint};
use egui::Ui;
use std::{collections::VecDeque, sync::Arc};
use sue_core::{Arena, EntityId, Rate, Time};
use sue_picture::anim::motion::{
    Ease,
    limb::{Parts, Point, Rig, Targets},
    pins::{START_FPS, START_LENGTH},
};
use sue_wm::{AppletContext, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Bind,
    Pose,
    Preview,
}

#[derive(Clone, Debug, PartialEq)]
struct Draft {
    rig: Rig,
    mode: Mode,
    frame: u32,
    placed: usize,
    selected: usize,
    release: bool,
}

impl Draft {
    fn ready(&self) -> bool {
        self.placed == 3 && self.rig.linked() && self.rig.solved(Time::ZERO).is_some()
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    draft: Draft,
    revision: u64,
    rate: Rate,
    length: u32,
    new_timeline: bool,
    ease: Ease,
    planted: bool,
    trail: bool,
    solo: bool,
    pan: bool,
    clock: Option<(f64, u32)>,
    markers: Option<Arc<[u32]>>,
    moving_key: Option<(u32, Draft)>,
    scrub: bool,
    card: proof::Card,
    undo: VecDeque<Draft>,
    redo: Vec<Draft>,
    grouping: bool,
    update: u64,
    warning: Option<String>,
    error: Option<String>,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Limb")
            .field("parts", &self.draft.rig.parts())
            .field("mode", &self.draft.mode)
            .field("frame", &self.draft.frame)
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(arena: &Arena, picture: EntityId, layer: EntityId, frame: u32) -> Result<Self, String> {
        let rig = Rig::open(arena, picture, layer)?;
        let seq = anim::timeline(arena, picture);
        let rate = seq.map_or(Rate::new(START_FPS, 1), |s| s.rate);
        let length = seq.map_or(START_LENGTH, |_| anim::length(arena, picture).max(1));
        let mut draft = Draft {
            frame: frame.min(length - 1),
            placed: if rig.saved() { 3 } else { 0 },
            selected: 0,
            mode: Mode::Bind,
            release: false,
            rig,
        };
        if draft.ready() {
            draft.mode = Mode::Pose;
            draft.selected = 2;
        }
        Ok(Self {
            draft,
            revision: arena.revision(),
            rate,
            length,
            new_timeline: seq.is_none(),
            ease: Ease::Smooth,
            planted: false,
            trail: false,
            solo: false,
            pan: false,
            clock: None,
            markers: None,
            moving_key: None,
            scrub: false,
            card: Default::default(),
            undo: VecDeque::new(),
            redo: Vec::new(),
            grouping: false,
            update: 0,
            warning: None,
            error: None,
        })
    }

    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: Some(if self.draft.release {
                tr!("limb-release")
            } else {
                tr!("limb-apply")
            }),
            ..Footer::ok_cancel()
        }
    }

    pub(super) fn can_apply(&self) -> bool {
        self.error.is_none() && (self.draft.ready() || self.draft.release && self.draft.rig.saved())
    }

    pub(super) fn show(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if self.revision != arena.revision() {
            self.clock = None;
            self.error = Some(tr!("limb-stale"));
        } else {
            let update = self.update;
            let now = ui.input(|i| i.time);
            self.shortcuts(ui, now);
            self.tick(ui, now);
            self.layout(ui, theme, arena, now);
            if !ui.input(|i| i.pointer.primary_down()) {
                self.grouping = false;
                self.card.drag = None;
                self.moving_key = None;
                self.scrub = false;
            }
            if self.update != update {
                ui.ctx().request_repaint();
            }
        }
        if let Some(error) = &self.error {
            super::note(ui, error, theme);
        }
        if self.can_apply() {
            Outcome::Open
        } else {
            Outcome::Invalid
        }
    }

    fn at(&self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }

    // The playhead and backdrop stay at draft.frame. Direct posing edits
    // the movement the artist can actually see on that frame.
    fn movement_frame(&self) -> u32 {
        self.draft.rig.movement_frame(self.draft.frame)
    }

    fn time(&self) -> Time {
        self.at(self.movement_frame())
    }
    fn targets(&self) -> Targets {
        self.draft.rig.targets(self.time())
    }
    fn ease(&self) -> Ease {
        self.draft.rig.ease(self.time()).unwrap_or(self.ease)
    }

    fn invalidate(&mut self) {
        self.clock = None;
        self.warning = None;
        self.markers = None;
        self.update = self.update.wrapping_add(1);
    }

    /// A pointer drag, including a number field scrub, is one undo step.
    /// Bound retained curve memory as well as the number of changes.
    fn record(&mut self, before: Draft, group: bool) {
        if self.draft == before {
            return;
        }
        self.invalidate();
        self.redo.clear();
        if !group || !self.grouping {
            self.undo.push_back(before);
            let mut poses = self
                .undo
                .iter()
                .rev()
                .map(|d| d.rig.channel_key_count())
                .sum::<usize>();
            while (self.undo.len() > 40 || poses > 98_304) && self.undo.len() > 1 {
                if let Some(discarded) = self.undo.pop_front() {
                    poses = poses.saturating_sub(discarded.rig.channel_key_count());
                }
            }
        }
        self.grouping = group;
    }

    fn recall(&mut self, redo: bool) {
        let previous = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        if let Some(previous) = previous {
            let replaced = std::mem::replace(&mut self.draft, previous);
            if redo {
                self.undo.push_back(replaced);
            } else {
                self.redo.push(replaced);
            }
            self.invalidate();
            self.grouping = false;
        }
    }

    fn mode(&mut self, mode: Mode) {
        if self.draft.release {
            return;
        }
        if mode != Mode::Bind && !self.draft.ready() {
            self.warning = Some(if !self.draft.rig.linked() {
                tr!("limb-unlinked")
            } else if self.draft.placed == 3 {
                tr!("limb-short")
            } else {
                tr!("limb-place-all")
            });
            return;
        }
        self.draft.mode = mode;
        if mode == Mode::Pose {
            self.draft.selected = 2;
        }
        self.pan = false;
        self.card.drag = None;
        self.invalidate();
    }

    fn pose(&mut self, target: Targets, group: bool) {
        if self.draft.mode != Mode::Pose || self.draft.release {
            return;
        }
        let before = self.draft.clone();
        if self.draft.rig.key(self.time(), target, self.ease()) {
            self.record(before, group);
        } else {
            self.warning = Some(tr!("limb-outside"));
        }
    }

    fn flip(&mut self) {
        let mut target = self.targets();
        target.flip = !target.flip;
        self.pose(target, false);
    }

    fn remove_key(&mut self) {
        if self.draft.mode != Mode::Pose {
            return;
        }
        let before = self.draft.clone();
        if self.draft.rig.delete_key(self.time()) {
            self.record(before, false);
        }
    }

    fn position(&mut self, index: usize, at: Point, move_goal: bool, group: bool) {
        match self.draft.mode {
            Mode::Bind => {
                let before = self.draft.clone();
                if index > self.draft.placed || !self.draft.rig.bind(index, at) {
                    self.warning = Some(tr!("limb-outside"));
                    return;
                }
                self.draft.placed = self.draft.placed.max(index + 1);
                self.draft.selected = index;
                self.record(before, group);
            }
            Mode::Pose => {
                let mut target = self.targets();
                if index == 0 {
                    if move_goal {
                        target.goal =
                            std::array::from_fn(|i| target.goal[i] + at[i] - target.root[i]);
                    }
                    target.root = at;
                } else {
                    target.goal = at;
                }
                self.draft.selected = index;
                self.pose(target, group);
            }
            Mode::Preview => {}
        }
    }
}

impl SuePaint {
    pub(crate) fn open_limb(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(picture), Some(layer)) = (self.picture(), self.layer()) else {
            cx.fail(tr!("limb-select"));
            return;
        };
        let frame = self.doc().map_or(0, |d| d.frame);
        match Review::new(&cx.world.arena, picture, layer, frame) {
            Ok(review) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::Limb(Box::new(review)));
            }
            Err(reason) => cx.fail(reason),
        }
    }

    pub(super) fn limb_ok(&mut self, cx: &mut AppletContext<'_>, review: &mut Review) -> bool {
        let rig = &review.draft.rig;
        if self.picture() != Some(rig.picture()) || review.revision != cx.world.arena.revision() {
            cx.fail(tr!("limb-stale"));
            return false;
        }
        if !review.can_apply() {
            return false;
        }
        let change = if review.draft.release {
            rig.unbind(&cx.world.arena)
        } else {
            rig.edit(&cx.world.arena)
        };
        match change {
            Err(error) => {
                cx.fail(error);
                return false;
            }
            Ok(Some(edit)) => {
                if !Self::apply(cx, edit) {
                    return false;
                }
            }
            Ok(None) => {}
        }
        self.timeline_on = true;
        self.anim_ui.selection = None;
        let arena = &cx.world.arena;
        if let Some(track) = anim::timeline(arena, rig.picture())
            .and_then(|seq| anim::setup::track_of_layer(seq, rig.parts().upper))
        {
            self.pick_timing(arena, track, review.draft.frame, true);
        } else {
            self.go_to_frame(arena, i64::from(review.draft.frame));
        }
        self.timeline_view.reveal_current();
        true
    }
}

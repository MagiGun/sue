//! Edit one layer's effect route without modifying the source artwork.
//! A draft supplies the same sampled settings to the preview, the canvas
//! and the ordinary animation renderer. Only OK creates an undo step.

use super::{Dialog, Outcome};
use crate::{
    anim::{
        self,
        motion::{
            self, Ease,
            fx::{self, Draft, Kind},
        },
    },
    composite::{self, FrameView},
    studio::SuePaint,
};
use sue_core::{Arena, EntityId, Rate, Time};
use sue_wm::{AppletContext, Theme, ui as wm};

mod compact;
mod controls;
mod preview;
#[cfg(test)]
mod tests;

/// Temporary view state and a copy of just the selected layer's FX keys.
#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    layer: EntityId,
    revision: u64,
    rate: Rate,
    length: u32,
    frame: u32,
    draft: Draft,
    selection: usize,
    add: usize,
    stack_open: bool,
    compare: bool,
    preview: preview::Preview,
}

impl Form {
    fn open(arena: &Arena, picture: EntityId, layer: EntityId, frame: u32) -> Result<Self, String> {
        let rate = anim::timeline(arena, picture)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?
            .rate;
        let entity = arena
            .get_by_id(layer)
            .ok()
            .filter(|_| fx::target(arena, picture, layer))
            .ok_or_else(|| tr!("timeline-fx-target"))?;
        if !anim::editing::range::layer_editable(arena, layer) {
            return Err(tr!("is-locked", name = entity.name()));
        }
        // Do not silently wake dormant transform keys while adding an FX.
        if !motion::keyframes_on(entity) && !motion::key_times(arena, layer).is_empty() {
            return Err(tr!("timeline-fx-paused"));
        }
        let length = anim::length(arena, picture);
        Ok(Self {
            picture,
            layer,
            revision: entity.revision(),
            rate,
            length,
            frame: frame.min(length.saturating_sub(1)),
            draft: Draft::read(entity),
            selection: 0,
            add: 0,
            stack_open: false,
            compare: false,
            preview: preview::Preview::default(),
        })
    }

    fn current(&self, arena: &Arena) -> bool {
        arena
            .get_by_id(self.layer)
            .is_ok_and(|e| e.revision() == self.revision)
            && anim::timeline(arena, self.picture).is_some_and(|seq| seq.rate == self.rate)
            && anim::length(arena, self.picture) == self.length
            && fx::target(arena, self.picture, self.layer)
            && anim::editing::range::layer_editable(arena, self.layer)
    }

    fn time(&self) -> Time {
        Time::from_frames(i64::from(self.frame), self.rate)
    }

    fn view(&self, arena: &Arena) -> Option<FrameView> {
        let mut view = anim::frame_view(arena, self.picture, self.frame, None, None)?;
        let sample = if self.compare {
            None
        } else {
            self.draft.sample(self.time())
        };
        view.preview_fx(self.layer, sample);
        Some(view)
    }

    fn select(&mut self, index: usize) {
        self.selection = index.min(self.draft.stages().len().saturating_sub(1));
    }

    fn seek_key(&self, next: bool) -> Option<u32> {
        let times = self.draft.stages().get(self.selection)?.times();
        let mut visible = times
            .into_iter()
            .map(|time| anim::frame_index(time, self.rate))
            .filter_map(|f| u32::try_from(f).ok())
            .filter(|&frame| frame < self.length);
        if next {
            visible.find(|&frame| frame > self.frame)
        } else {
            visible.rev().find(|&frame| frame < self.frame)
        }
    }
}

impl SuePaint {
    pub(crate) fn ask_timeline_fx(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(picture), Some(layer)) = (self.picture(), self.layer()) else {
            cx.fail(tr!("timeline-fx-target"));
            return;
        };
        let frame = self.doc().map_or(0, |doc| doc.frame);
        match Form::open(&cx.world.arena, picture, layer, frame) {
            Err(reason) => cx.fail(reason),
            Ok(form) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::TimelineFx(Box::new(form)));
            }
        }
    }

    pub(crate) fn timeline_fx_preview(&self, arena: &Arena) -> Option<FrameView> {
        let Dialog::TimelineFx(form) = self.dialog.as_ref()? else {
            return None;
        };
        if self.picture() != Some(form.picture) || !form.current(arena) {
            return None;
        }
        form.view(arena)
    }

    pub(super) fn timeline_fx_ok(&mut self, cx: &mut AppletContext<'_>, form: Form) {
        let arena = &cx.world.arena;
        if self.picture() != Some(form.picture)
            || self.layer() != Some(form.layer)
            || !form.current(arena)
        {
            cx.fail(tr!("timeline-fx-changed"));
            return;
        }
        let edit = form
            .draft
            .edit(arena, form.picture, form.layer, tr!("timeline-fx-title"));
        if edit.is_none_or(|edit| Self::apply(cx, edit)) {
            self.timeline_on = true;
            self.go_to_frame(&cx.world.arena, i64::from(form.frame));
        }
    }
}

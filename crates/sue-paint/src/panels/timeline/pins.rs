//! A private pose draft. The timeline and raster stay untouched until
//! the artist accepts the dialog, including on a page with no timeline.

mod controls;
mod preview;
#[cfg(test)]
mod tests;

use crate::anim;
use crate::anim::motion::Ease;
use crate::anim::motion::pins::{LIMIT, Rig, START_FPS, START_LENGTH};
use crate::composite::FrameView;
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;
use std::collections::VecDeque;
use std::sync::Arc;
use sue_core::{Arena, EntityId, Rate, Time};
use sue_wm::AppletContext;

/// One playhead view for the pin and limb proofs. Reuse the rendered
/// texture across a hold only when the rest of the shot also matches.
/// The same tick can have a new camera, fade, cel or other actor.
#[derive(Clone, Default)]
pub(crate) struct PoseSource {
    current: Option<(u32, u32, Arc<FrameView>)>,
    stamp: u64,
}

impl PoseSource {
    pub(crate) fn stamp(&self) -> u64 {
        self.stamp
    }

    pub(crate) fn frame(
        &mut self,
        arena: &Arena,
        picture: EntityId,
        frame: u32,
        tick: u32,
    ) -> Arc<FrameView> {
        if let Some((prior, held, view)) = &self.current
            && *prior == frame
            && *held == tick
        {
            return view.clone();
        }
        let next = anim::frame_view(arena, picture, frame, None, None).unwrap_or_default();
        if let Some((prior, held, view)) = &mut self.current
            && *held == tick
            && **view == next
        {
            *prior = frame;
            return view.clone();
        }
        let view = Arc::new(next);
        self.current = Some((frame, tick, view.clone()));
        self.stamp = self.stamp.wrapping_add(1);
        view
    }
}

#[derive(Clone, Debug)]
struct Draft {
    rig: Rig,
    index: usize,
    frame: u32,
    bind: bool,
}

#[derive(Clone, Debug)]
struct Drag {
    before: Draft,
    start: [f32; 2],
    point: [f32; 2],
}

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    layer_name: String,
    rate: Rate,
    length: u32,
    new_timeline: bool,
    draft: Draft,
    markers: Option<(usize, Arc<[u32]>)>,
    undo: VecDeque<Draft>,
    redo: Vec<Draft>,
    drag: Option<Drag>,
    marker_drag: Option<(u32, Draft)>,
    number_drag: Option<Draft>,
    ease: Ease,
    playing: Option<(f64, u32)>,
    solo: bool,
    preview: preview::Preview,
    error: Option<String>,
}

impl Form {
    fn open(arena: &Arena, picture: EntityId, layer: EntityId, frame: u32) -> Result<Self, String> {
        let rig = Rig::open(arena, picture, layer)?;
        let entity = arena
            .get_by_id(layer)
            .map_err(|_| tr!("pins-select-layer"))?;
        let seq = anim::timeline(arena, picture);
        let rate = seq.map_or(Rate::new(START_FPS, 1), |seq| seq.rate);
        let length = seq.map_or(START_LENGTH, |_| anim::length(arena, picture).max(1));
        let frame = frame.min(length - 1);
        let draft = Draft {
            bind: rig.is_empty(),
            rig,
            index: 0,
            frame,
        };
        Ok(Self {
            picture,
            layer_name: entity.name().to_owned(),
            rate,
            length,
            new_timeline: seq.is_none(),
            draft,
            markers: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            drag: None,
            marker_drag: None,
            number_drag: None,
            ease: Ease::Smooth,
            playing: None,
            solo: false,
            preview: Default::default(),
            error: None,
        })
    }

    fn at(&self, frame: u32) -> Time {
        Time::from_frames(i64::from(frame), self.rate)
    }

    fn movement_frame(&self) -> u32 {
        self.draft.rig.movement_frame(self.draft.frame)
    }

    fn time(&self) -> Time {
        self.at(self.movement_frame())
    }

    fn ease(&self) -> Ease {
        self.draft
            .rig
            .ease(self.draft.index, self.time())
            .unwrap_or(self.ease)
    }

    fn seek(&mut self, frame: u32) {
        self.playing = None;
        self.draft.frame = frame.min(self.length - 1);
        self.error = None;
    }

    fn key_frames(&mut self) -> Arc<[u32]> {
        if let Some((i, frames)) = &self.markers
            && *i == self.draft.index
        {
            return frames.clone();
        }
        let mut frames: Vec<_> = self
            .draft
            .rig
            .times(self.draft.index)
            .into_iter()
            .filter_map(|t| u32::try_from(crate::anim::frame_index(t, self.rate)).ok())
            .filter(|frame| *frame < self.length)
            .collect();
        frames.dedup();
        let frames: Arc<[u32]> = frames.into();
        self.markers = Some((self.draft.index, frames.clone()));
        frames
    }

    fn toggle_play(&mut self, now: f64) {
        if self.playing.take().is_some() || self.draft.rig.is_empty() {
            return;
        }
        self.draft.bind = false;
        if self.draft.frame + 1 == self.length {
            self.seek(0);
        }
        self.playing = Some((now, self.draft.frame));
    }

    fn tick(&mut self, now: f64) {
        if let Some((start, frame)) = self.playing {
            let elapsed = ((now - start).max(0.) * self.rate.as_f64()).floor() as u32;
            let next = frame.saturating_add(elapsed);
            if next >= self.length {
                self.seek(self.length - 1);
            } else {
                self.draft.frame = next;
            }
        }
    }

    fn remember(&mut self, before: Draft) {
        if before.rig == self.draft.rig {
            return;
        }
        self.preview.invalidate();
        self.markers = None;
        self.redo.clear();
        self.undo.push_back(before);
        // Controls are shared. Count them conservatively as if every
        // key changed so repeated edits to long curves also stay small.
        let mut keys = self.undo.iter().map(|d| d.rig.key_count()).sum::<usize>();
        while self.undo.len() > 1 && (self.undo.len() > 48 || keys > 65_536) {
            if let Some(old) = self.undo.pop_front() {
                keys = keys.saturating_sub(old.rig.key_count());
            }
        }
        self.error = None;
    }

    fn history(&mut self, redo: bool) {
        if self.drag.is_some() || self.marker_drag.is_some() || self.number_drag.is_some() {
            return;
        }
        let prior = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        if let Some(draft) = prior {
            self.playing = None;
            self.error = None;
            let old = std::mem::replace(&mut self.draft, draft);
            if redo {
                self.undo.push_back(old);
            } else {
                self.redo.push(old);
            }
            self.preview.invalidate();
            self.markers = None;
        }
    }

    fn add(&mut self, at: [f32; 2]) {
        let before = self.draft.clone();
        if let Some(index) = self.draft.rig.add(at) {
            self.draft.index = index;
            self.remember(before);
        } else {
            self.error = Some(if self.draft.rig.len() == LIMIT {
                tr!("pins-full")
            } else {
                tr!("pins-outside")
            });
        }
    }

    fn remove(&mut self) {
        let before = self.draft.clone();
        self.draft.rig.remove(self.draft.index);
        self.draft.index = self.draft.index.min(self.draft.rig.len().saturating_sub(1));
        if self.draft.rig.is_empty() {
            self.draft.bind = true;
        }
        self.remember(before);
    }

    /// An absolute destination in layer pixels, including for a drag
    /// that crossed another control between two pointer samples.
    fn place(&mut self, at: [f32; 2]) {
        let i = self.draft.index;
        if self.draft.bind {
            let size = self.draft.rig.size();
            self.draft.rig.bind(
                i,
                std::array::from_fn(|axis| at[axis].clamp(0., size[axis] as f32)),
            );
        } else {
            let (time, ease) = (self.time(), self.ease());
            self.draft.rig.key(i, time, at, ease);
        }
        self.preview.invalidate();
        self.error = None;
    }

    fn key(&mut self, all: bool, rest: bool) {
        let before = self.draft.clone();
        let time = self.time();
        for index in 0..self.draft.rig.len() {
            if (all || index == self.draft.index)
                && let Some(pin) = self.draft.rig.pin(index, time)
            {
                let ease = self.draft.rig.ease(index, time).unwrap_or(self.ease);
                self.draft
                    .rig
                    .key(index, time, if rest { pin.from } else { pin.to }, ease);
            }
        }
        self.remember(before);
    }

    fn delete_key(&mut self) {
        let before = self.draft.clone();
        let time = self.time();
        self.draft.rig.delete_key(self.draft.index, time);
        self.remember(before);
    }

    // Rebuild from the press so crossing another key never erases it.
    // The diamond is an exact source key. The drop follows the visible
    // tick, which can already be occupied even on an empty-looking frame.
    fn drag_key(&mut self, frame: u32) {
        let Some((from, before)) = &self.marker_drag else {
            return;
        };
        let from = *from;
        let mut next = before.clone();
        let to = if frame == from {
            from
        } else {
            next.rig.movement_frame(frame)
        };
        next.frame = frame;
        self.error = None;
        if to != from
            && (next.rig.ease(next.index, self.at(to)).is_some()
                || !next.rig.move_key(next.index, self.at(from), self.at(to)))
        {
            self.error = Some(tr!("limb-collision"));
            next.frame = from;
        }
        self.draft = next;
        self.preview.invalidate();
    }
}

impl SuePaint {
    pub(crate) fn open_pins(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(picture), Some(layer)) = (self.picture(), self.layer()) else {
            cx.fail(tr!("pins-select-layer"));
            return;
        };
        let frame = self.doc().map_or(0, |d| d.frame);
        match Form::open(&cx.world.arena, picture, layer, frame) {
            Err(reason) => cx.fail(reason),
            Ok(form) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Pins(Box::new(form)))));
            }
        }
    }

    pub(crate) fn pins_ok(&mut self, cx: &mut AppletContext<'_>, form: &Form) {
        if self.picture() != Some(form.picture) || self.layer() != Some(form.draft.rig.layer()) {
            cx.fail(tr!("pins-stale"));
            return;
        }
        match form.draft.rig.edit(&cx.world.arena) {
            Err(reason) => cx.fail(reason),
            Ok(Some(edit)) => {
                if Self::apply(cx, edit) {
                    self.timeline_on = true;
                    self.go_to_frame(&cx.world.arena, i64::from(form.draft.frame));
                }
            }
            Ok(None) => {}
        }
    }
}

//! Bind existing drawing layers, shape parameter stops and try a 2D avatar.
//! Draft edits never change the layers. Keep Rig is one picture transaction.
//! Player export uses this same draft and does not require committing it first.
mod broadcast;
mod canvas;
mod controls;
mod motion;
mod player;
mod shapes;
#[cfg(test)]
mod tests;

use super::{Dialog, Footer, Outcome, note};
use crate::studio::SuePaint;
use egui::{Key, Ui};
use std::{collections::VecDeque, sync::Arc};
use sue_core::{Arena, EntityId};
use sue_picture::avatar::{Channel, Expression, Format, Keyform, Pin, Pose, Rig, Role, Studio};
use sue_wm::{AppletContext, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Pose,
    Parts,
    Warp,
    Motion,
    Export,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Turn,
    Look,
    Tilt,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    Shape,
    Move,
    Pivot,
}

#[derive(Default)]
struct Cache {
    studio: Option<Studio>,
    dirty: bool,
    error: Option<String>,
    job: Option<player::Pending>,
    live: Option<sue_picture::avatar::live::Live>,
}

// Dialog snapshots need only the lightweight rig settings. A duplicate can
// rebuild its texture cache when opened. Never duplicate a live file job.
impl Clone for Cache {
    fn clone(&self) -> Self {
        Self {
            dirty: true,
            ..Default::default()
        }
    }
}

#[derive(Clone)]
pub(crate) struct Review {
    picture: EntityId,
    revision: u64,
    rig: Arc<Rig>,
    cache: Cache,
    canvas: canvas::Stage,
    names: Vec<String>,
    selected: usize,
    page: Page,
    pan: bool,
    tool: Tool,
    gesture: Gesture,
    radius: f32,
    channel: Channel,
    stop: usize,
    performance: Option<f64>,
    motion: motion::Transport,
    speak: bool,
    mirror: bool,
    preset_name: String,
    selected_preset: usize,
    undo: VecDeque<Arc<Rig>>,
    redo: Vec<Arc<Rig>>,
    grouping: bool,
    recalling: bool,
    message: Option<String>,
    output: player::Output,
    broadcast: broadcast::Broadcast,
}

impl std::fmt::Debug for Review {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Avatar")
            .field("picture", &self.picture)
            .field("page", &self.page)
            .field("selected", &self.selected)
            .finish_non_exhaustive()
    }
}

impl Review {
    fn new(a: &Arena, picture: EntityId, current: Option<EntityId>) -> Result<Self, String> {
        let rig = Rig::load(a, picture)?;
        let names = rig
            .parts
            .iter()
            .map(|s| {
                a.get_by_id(s.layer)
                    .map(|e| e.name().to_owned())
                    .unwrap_or_default()
            })
            .collect();
        let selected = rig
            .parts
            .iter()
            .position(|s| Some(s.layer) == current && s.role != Role::Ignore)
            .or_else(|| rig.parts.iter().position(|s| s.role == Role::Face))
            .or_else(|| rig.parts.iter().position(|s| s.role != Role::Ignore))
            .unwrap_or_default();
        let mut review = Self {
            picture,
            revision: a.revision(),
            rig: Arc::new(rig),
            cache: Cache::default(),
            canvas: canvas::Stage::default(),
            names,
            selected,
            page: Page::Pose,
            pan: false,
            tool: Tool::Shape,
            gesture: Gesture::Turn,
            radius: 0.09,
            channel: Channel::HeadYaw,
            stop: 4,
            performance: None,
            motion: motion::Transport::default(),
            speak: false,
            mirror: true,
            preset_name: String::new(),
            selected_preset: 0,
            undo: VecDeque::new(),
            redo: Vec::new(),
            grouping: false,
            recalling: false,
            message: None,
            output: player::Output::default(),
            broadcast: broadcast::Broadcast::default(),
        };
        review.rebuild(a);
        if review.cache.error.is_some() {
            review.page = Page::Parts;
        }
        Ok(review)
    }
    fn rebuild(&mut self, a: &Arena) {
        self.cache.dirty = false;
        self.cache.error = None;
        self.canvas.invalidate();
        if self
            .cache
            .studio
            .as_mut()
            .is_some_and(|s| s.rebind(a, self.picture, &self.rig))
        {
            return;
        }
        self.cache.studio = None;
        match Studio::capture(a, self.picture, &self.rig) {
            Ok(s) => self.cache.studio = Some(s),
            Err(error) => {
                self.performance = None;
                self.cache.error = Some(error);
            }
        }
    }
    fn go(&mut self, page: Page) {
        if self.page != page {
            self.motion.enter(&self.rig.take);
        }
        self.page = page;
        self.pan = false;
        self.performance = None;
        self.canvas.drag = None;
        self.canvas.selected_pin = None;
        self.message = None;
    }
    fn select(&mut self, i: usize) {
        self.selected = i;
        self.canvas.selected_pin = None;
        self.canvas.drag = None;
        self.message = None;
    }
    fn mesh_index(&self) -> Option<usize> {
        let id = self.rig.parts.get(self.selected)?.layer;
        self.cache
            .studio
            .as_ref()?
            .parts()
            .iter()
            .position(|p| p.layer == id)
    }
    fn pose(&self, now: f64) -> Pose {
        if self.page == Page::Motion {
            return self.motion.pose(&self.rig);
        }
        let base = self.rig.pose;
        if self.page == Page::Warp {
            if self.tool == Tool::Pivot {
                return Pose::default();
            }
            return base.with(self.channel, self.channel.axis()[self.stop]);
        }
        if let Some(start) = self.performance {
            let t = (now - start) as f32;
            let talk = if self.speak {
                (0.28 + 0.54 * (t * 13.).sin() + 0.3 * (t * 22.).sin()).clamp(0., 1.)
            } else {
                0.
            };
            return base.performed(t, None, talk);
        }
        base
    }
    fn set_pose(&mut self, p: Pose) {
        if self.page == Page::Motion {
            self.record_key(p);
            return;
        }
        self.performance = None;
        if self.rig.pose != p {
            Arc::make_mut(&mut self.rig).pose = p;
        }
    }
    fn recall(&mut self, redo: bool) {
        if self.grouping || self.cache.job.is_some() {
            return;
        }
        if redo {
            let Some(r) = self.redo.pop() else {
                return;
            };
            self.undo.push_back(std::mem::replace(&mut self.rig, r));
        } else {
            let Some(r) = self.undo.pop_back() else {
                return;
            };
            self.redo.push(std::mem::replace(&mut self.rig, r));
        }
        self.recalling = true;
        self.motion.enter(&self.rig.take);
        self.performance = None;
        self.canvas.selected_pin = None;
        self.message = None;
    }
    fn shortcuts(&mut self, ui: &Ui, now: f64) {
        if ui.ctx().text_edit_focused()
            || self.grouping
            || self.canvas.drag.is_some()
            || !ui.is_enabled()
        {
            return;
        }
        let mods = ui.input(|i| i.modifiers);
        let key = |k| ui.input_mut(|i| i.consume_key(mods, k));
        if mods.command {
            if key(Key::Z) {
                self.recall(mods.shift);
            } else if key(Key::Y) {
                self.recall(true);
            }
        } else if mods == egui::Modifiers::NONE && self.page == Page::Motion {
            if key(Key::Space) {
                self.toggle_take(now);
            } else if key(Key::ArrowLeft) {
                self.step_frame(false);
            } else if key(Key::ArrowRight) {
                self.step_frame(true);
            } else if key(Key::K) {
                self.record_key(self.motion.pose(&self.rig));
            }
        } else if mods == egui::Modifiers::NONE && self.page == Page::Pose && key(Key::Space) {
            self.toggle(now);
        }
    }
    fn toggle(&mut self, now: f64) {
        if self.cache.studio.is_some() {
            self.performance = if self.performance.is_some() {
                None
            } else {
                Some(now)
            };
        }
    }

    pub(super) fn footer(&self) -> Footer {
        Footer {
            accept: Some(tr!("avatar-keep")),
            ..Footer::ok_cancel()
        }
    }
    pub(super) fn can_apply(&self) -> bool {
        self.cache.job.is_none()
            && self.cache.error.is_none()
            && self.cache.studio.is_some()
            && !self.cache.dirty
    }

    fn remember(&mut self, ui: &Ui, before: Arc<Rig>, a: &Arena) {
        let changed = *before != *self.rig;
        if changed {
            if before.parts != self.rig.parts
                || before.sort != self.rig.sort
                || before.head != self.rig.head
            {
                self.rebuild(a);
            }
            if !self.recalling {
                if !self.grouping {
                    self.undo.push_back(before);
                    self.trim_history();
                }
                self.redo.clear();
            }
            self.grouping = true;
            ui.ctx().request_repaint();
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.grouping = false;
            self.canvas.drag = None;
        }
        self.recalling = false;
    }
    fn trim_history(&mut self) {
        // Keep a long history for ordinary rigs and a bounded one for
        // heavily pinned meshes. No snapshot contains image pixels.
        let mut bytes = 0;
        let mut retain = 0;
        for rig in self.undo.iter().rev().take(64) {
            bytes += std::mem::size_of_val(rig.take.keyframes());
            for part in &rig.parts {
                bytes += std::mem::size_of_val(part) + std::mem::size_of_val(&*part.forms);
                for form in &part.forms {
                    bytes += std::mem::size_of_val(&*form.pins);
                }
            }
            if bytes > 8 * 1024 * 1024 && retain > 0 {
                break;
            }
            retain += 1;
        }
        self.undo.drain(..self.undo.len() - retain);
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        cx: &mut AppletContext<'_>,
        paint: &mut SuePaint,
    ) -> Outcome {
        let a = &cx.world.arena;
        if self.revision != a.revision() || paint.picture() != Some(self.picture) {
            self.cache.error = Some(tr!("avatar-stale"));
            note(ui, &tr!("avatar-stale"), theme);
            return Outcome::Invalid;
        }
        if self.cache.job.is_some() {
            if let Some((bytes, format)) = self.finished(ui, theme) {
                paint.export_bytes(cx, bytes, format.extension());
            }
            return Outcome::Invalid;
        }
        if self.cache.dirty {
            self.rebuild(a);
        }
        let now = ui.input(|input| input.time);
        let before = Arc::clone(&self.rig);
        self.motion.tick(now, &self.rig.take);
        self.shortcuts(ui, now);
        self.layout(ui, theme, a, now);
        self.remember(ui, before, a);
        if self.motion.playing() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(
                    0.48 / f64::from(self.rig.take.fps()),
                ));
        } else if self.performance.is_some() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
        if self.can_apply() {
            Outcome::Open
        } else {
            Outcome::Invalid
        }
    }
}

impl SuePaint {
    pub(crate) fn new_avatar(&mut self, cx: &mut AppletContext<'_>) {
        match sue_picture::avatar::template(&tr!("avatar-name"), [1200, 1350]) {
            Err(err) => cx.fail(err),
            Ok((edit, picture, face)) => self.start_work(cx, |paint, cx| {
                if Self::apply(cx, edit) {
                    paint.activate(&cx.world.arena, picture);
                    if let Some(doc) = paint.doc_mut() {
                        doc.layer = Some(face);
                    }
                }
            }),
        }
    }

    pub(crate) fn open_avatar(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            cx.fail(tr!("avatar-picture"));
            return;
        };
        match Review::new(&cx.world.arena, picture, self.layer()) {
            Err(e) => cx.fail(e),
            Ok(review) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::Avatar(Box::new(review)));
            }
        }
    }
    pub(super) fn avatar_ok(&mut self, cx: &mut AppletContext<'_>, review: &Review) -> bool {
        if self.picture() != Some(review.picture) || review.revision != cx.world.arena.revision() {
            cx.fail(tr!("avatar-stale"));
            return false;
        }
        if !review.can_apply() {
            return false;
        }
        match review.rig.edit(&cx.world.arena, review.picture) {
            Ok(Some(edit)) => Self::apply(cx, edit),
            Ok(None) => true,
            Err(error) => {
                cx.fail(error);
                false
            }
        }
    }
}

//! The World camera owns one optional light. Local model lighting stays
//! in the selected model's inspector. Numeric edits become keys only
//! after the artist keys this light for the first time.

mod controls;
mod member;
#[cfg(test)]
mod tests;

use super::{Arena, EntityId, SuePaint, Theme, Ui, anim};
use crate::anim::motion::{self, Ease};
use crate::three::world::lighting::{self, Light};
use sue_core::Time;
use sue_wm::{icons::Icon, ui};

/// A transient drag and its eventual edit address the very same camera,
/// revision and project instant, even if a timeline changes underneath.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    camera: EntityId,
    revision: u64,
    time: Option<Time>,
}

impl Target {
    fn of(paint: &SuePaint, arena: &Arena, camera: EntityId) -> Option<Self> {
        if paint.layer() != Some(camera) {
            return None;
        }
        Some(Self {
            camera,
            revision: arena.get_by_id(camera).ok()?.revision(),
            time: paint.timeline_time_3d(arena),
        })
    }

    fn current(self, paint: &SuePaint, arena: &Arena, camera: EntityId) -> bool {
        Self::of(paint, arena, camera) == Some(self)
            && paint.doc().is_some_and(|doc| doc.playing.is_none())
            && lighting::editable(arena, camera)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Change {
    Enabled(bool),
    Casts(member::Member, bool),
    Receives(member::Member, bool),
    Static(Light),
    NewTimeline,
    Key(Time, Light),
    Reset(Time),
    Remove(Time),
    Ease(Time, Ease),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Request {
    target: Target,
    pub(crate) change: Change,
}

impl Request {
    pub(crate) fn current(self, paint: &SuePaint, arena: &Arena, camera: EntityId) -> bool {
        self.target.current(paint, arena, camera)
            && match self.change {
                Change::Casts(member, _) | Change::Receives(member, _) => {
                    member.current(paint, arena, camera)
                }
                _ => true,
            }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct State {
    target: Target,
    value: Light,
    frame: u32,
    yaw: f32,
    writable: bool,
    playing: bool,
    create: bool,
    paused: bool,
    keyed: bool,
    here: bool,
    ease: Option<Ease>,
}

impl State {
    pub(super) fn of(paint: &SuePaint, arena: &Arena, camera: EntityId) -> Option<Self> {
        let target = Target::of(paint, arena, camera)?;
        let entity = arena.get_by_id(camera).ok()?;
        let time = target.time;
        let doc = paint.doc()?;
        Some(Self {
            target,
            value: time
                .and_then(|time| lighting::at(arena, camera, time))
                .unwrap_or_else(|| Light::of(entity)),
            frame: paint.world_frame(),
            yaw: paint.view3d_now(arena, camera).map_or(0., |view| view.yaw),
            writable: lighting::editable(arena, camera),
            playing: doc.playing.is_some(),
            create: anim::timeline(arena, doc.picture).is_none(),
            paused: motion::keyframes_paused(entity),
            keyed: lighting::keyed(entity),
            here: time.is_some_and(|time| lighting::has_key(entity, time)),
            ease: time.and_then(|time| lighting::ease_at(entity, time)),
        })
    }

    fn request(self, change: Change) -> Request {
        Request {
            target: self.target,
            change,
        }
    }

    fn can_adjust(self) -> bool {
        self.writable
            && !self.playing
            && self.value.enabled
            && (!self.keyed || (self.target.time.is_some() && !self.paused))
    }

    fn adjustment(self, value: Light) -> Option<Change> {
        if !self.can_adjust() || value == self.value {
            return None;
        }
        Some(if self.keyed {
            Change::Key(self.target.time?, value)
        } else {
            Change::Static(value)
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Editor {
    pub(super) open: bool,
    shadows: bool,
    draft: Option<(Target, Light)>,
    cancelled: bool,
}

impl SuePaint {
    /// Only paused canvas views call this. Export reads the saved light.
    pub(crate) fn world_light_preview(&self, arena: &Arena) -> Option<(EntityId, Light)> {
        let (target, value) = self.extras.world.lighting.draft?;
        target
            .current(self, arena, target.camera)
            .then_some((target.camera, value))
    }
}

impl Editor {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        state: Option<State>,
    ) -> Option<Request> {
        let title = tr!("world-light-title");
        let mut button = ui::toggle_button("world-light", &title, self.open).icon(Icon::Sun);
        let density = ui::Density::of(ui);
        if button.size(ui.painter(), theme, density).x > ui.available_width() {
            button = ui::toggle_button("world-light", &title, self.open);
        }
        let rect = ui
            .allocate_space(egui::vec2(ui.available_width(), density.control_height()))
            .1;
        if button
            .hint(&tr!("world-light-help"))
            .show_at(ui, rect, theme)
            .clicked()
        {
            self.open = !self.open;
            self.draft = None;
            if self.open {
                // The controls lie under the button, often past the end
                // of a short palette or a phone's sheet.
                ui.scroll_to_rect_animation(
                    rect,
                    Some(egui::Align::Min),
                    egui::style::ScrollAnimation::none(),
                );
            }
            ui.ctx().request_repaint();
        }
        if !self.open {
            return None;
        }
        let state = state?;
        ui.push_id("world-light-controls", |ui| self.panel(ui, theme, state))
            .inner
    }

    fn panel(&mut self, ui: &mut Ui, theme: &Theme, state: State) -> Option<Request> {
        let down = ui.input(|input| input.pointer.any_down());
        let up = ui.input(|input| input.pointer.any_released());
        if let Some((target, _)) = self.draft
            && (target != state.target
                || !state.can_adjust()
                || !ui.is_enabled()
                || ui.input(|input| input.key_pressed(egui::Key::Escape)))
        {
            self.draft = None;
            self.cancelled = true;
        }
        // A hidden or closed inspector can miss the release. Never
        // commit an old drag just because the inspector was reopened.
        if !down && !up {
            self.draft = None;
        }
        let mut value = self.draft.map_or(state.value, |(_, light)| light);
        let (action, slid) = self.controls(ui, theme, state, &mut value);
        if self.cancelled {
            self.cancelled = down;
            return None;
        }
        if let Some(action) = action {
            self.draft = None;
            return Some(state.request(action));
        }
        self.stage(state, value, up || slid.released)
    }

    fn stage(&mut self, state: State, value: Light, released: bool) -> Option<Request> {
        self.draft = None;
        let change = state.adjustment(value)?;
        if released {
            Some(state.request(change))
        } else {
            self.draft = Some((state.target, value));
            None
        }
    }
}

//! Commit a shared-light gesture once, outside the inspector's borrow.
//! The camera switch never changes keys. Numeric edits may change one
//! lighting key without touching motion or the selected model.

use super::SuePaint;
use crate::anim::motion::Ease;
use crate::panels::tool_property::world::lighting::{Change, Request};
use crate::three::world::lighting;
use sue_core::EntityId;
use sue_wm::AppletContext;

impl SuePaint {
    pub(super) fn commit_world_light(
        &mut self,
        cx: &mut AppletContext<'_>,
        camera: EntityId,
        request: Request,
    ) {
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            return;
        };
        if !request.current(self, arena, camera) {
            return;
        }
        let mut show_keys = true;
        let edit = match request.change {
            Change::Enabled(enabled) => {
                show_keys = false;
                lighting::set_enabled(arena, camera, enabled)
            }
            Change::Casts(member, enabled) => {
                show_keys = false;
                lighting::set_casts(arena, member.id, enabled)
            }
            Change::Receives(member, enabled) => {
                show_keys = false;
                lighting::set_receives(arena, member.id, enabled)
            }
            Change::Static(value) => {
                show_keys = false;
                lighting::set(arena, camera, &value)
            }
            Change::NewTimeline => {
                self.run("anim.timeline.new", cx);
                return;
            }
            Change::Key(time, value) => lighting::key(arena, camera, time, &value, Ease::Smooth),
            Change::Reset(time) => lighting::reset(arena, camera, time, Ease::Smooth),
            Change::Remove(time) => lighting::remove(arena, camera, time),
            Change::Ease(time, ease) => lighting::set_ease(arena, camera, time, ease),
        };
        match edit {
            Ok(edit) => {
                if Self::apply(cx, edit) {
                    self.clean.insert(picture, u64::MAX);
                    if show_keys {
                        self.panels.timeline = true;
                    }
                }
            }
            Err(reason) => cx.fail(reason),
        }
    }
}

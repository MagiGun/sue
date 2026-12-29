//! Shadow participation belongs to the linked plane or model. Keep the
//! two switches together with the World layer picker, even in Local mode.

use super::{Arena, Change, EntityId, Request, State, SuePaint, Theme, Ui, lighting};
use crate::panels::tool_property::small_text;
use crate::three::world;
use sue_wm::ui::{self, Density, Tip};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Member {
    pub(crate) id: EntityId,
    revision: u64,
}

impl Member {
    pub(super) fn of(arena: &Arena, camera: EntityId, selected: EntityId) -> Option<Self> {
        let id = world::member(arena, selected);
        if world::owner(arena, id) != Some(camera) {
            return None;
        }
        Some(Self {
            id,
            revision: arena.get_by_id(id).ok()?.revision(),
        })
    }

    pub(super) fn current(self, paint: &SuePaint, arena: &Arena, camera: EntityId) -> bool {
        paint
            .extras
            .world
            .selected
            .and_then(|id| Self::of(arena, camera, id))
            == Some(self)
            && lighting::member_editable(arena, self.id)
    }
}

impl State {
    pub(in crate::panels::tool_property::world) fn member_controls(
        self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        selected: EntityId,
    ) -> Option<Request> {
        let member = Member::of(arena, self.target.camera, selected)?;
        let writable = self.writable && lighting::member_editable(arena, member.id);
        let caption = if self.value.enabled {
            tr!("world-light-member-shadows")
        } else {
            tr!("world-light-member-local")
        };
        ui.label(small_text(theme)(&caption));
        let enabled = writable && !self.playing;
        let casts = lighting::casts(arena, member.id);
        let receives = lighting::receives(arena, member.id);
        let cast_label = tr!("world-light-member-cast");
        let receive_label = tr!("world-light-member-receive");
        let cast = ui::checkbox(("world-cast", member.id), &cast_label, casts).enabled(enabled);
        let receive =
            ui::checkbox(("world-receive", member.id), &receive_label, receives).enabled(enabled);
        let density = Density::of(ui);
        let width = cast.size(ui.painter(), theme, density).x
            + receive.size(ui.painter(), theme, density).x
            + ui.spacing().item_spacing.x;
        let draw = |ui: &mut Ui| {
            let a = ui::tooltip(
                cast.show(ui, theme),
                &Tip::new(&cast_label).help(&tr!("world-light-member-cast-help")),
                theme,
            );
            let b = ui::tooltip(
                receive.show(ui, theme),
                &Tip::new(&receive_label).help(&tr!("world-light-member-receive-help")),
                theme,
            );
            if a.clicked() {
                Some(self.request(Change::Casts(member, !casts)))
            } else if b.clicked() {
                Some(self.request(Change::Receives(member, !receives)))
            } else {
                None
            }
        };
        let action = if width <= ui.available_width() {
            ui.horizontal(draw).inner
        } else {
            draw(ui)
        };
        if self.writable && !writable {
            ui.label(small_text(theme)(&tr!("world-light-member-locked")));
        }
        action
    }
}

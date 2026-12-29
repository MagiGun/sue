//! One set of light controls for a model on its own or seen from a World camera.

use super::{Icon, Slid, SuePaint, TextRole, Theme, Tip, Ui, light_rows, ui};
use crate::{
    anim::{
        self,
        motion::{Ease, light},
    },
    three::View3D,
};
use sue_core::{Arena, EntityId};

impl SuePaint {
    /// Fold away the member's light separately from the World lens. The
    /// normal Tool Property draft still owns previews, release and cancel.
    pub(super) fn world_light_rows(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Slid {
        let Some(layer) = self.light_target(arena) else {
            return Slid::default();
        };
        let id = ui.make_persistent_id("world-member-light");
        let mut open = ui.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
        let row = ui::tree_row("world-member-light", &tr!("light-key-member"))
            .expanded(open)
            .show(ui, theme);
        if row.toggled || row.response.clicked() {
            open = !open;
            ui.data_mut(|data| data.insert_temp(id, open));
        }
        if !open {
            return Slid::default();
        }
        if let Some(camera) = self.layer()
            && let Ok(entity) = arena.get_by_id(camera)
            && crate::three::world::is_camera(entity)
            && crate::three::world::lighting::Light::of(entity).enabled
        {
            ui.label(super::super::small_text(theme)(&tr!("world-light-member")));
        }
        let Some(now) = self.view3d_now(arena, layer) else {
            return Slid::default();
        };
        let mut view = now;
        let slid = ui
            .push_id(("world-light", layer), |ui| {
                self.light_controls(ui, theme, arena, layer, &mut view)
            })
            .inner;
        if !self.three_held_back && view != now {
            self.stage_view(arena, layer, now, view);
        }
        slid
    }

    pub(super) fn light_controls(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        layer: EntityId,
        view: &mut View3D,
    ) -> Slid {
        let Ok(entity) = arena.get_by_id(layer) else {
            return Slid::default();
        };
        let time = self.timeline_time_3d(arena);
        let animated = time.is_some() && light::active(entity);
        let paused_keys = anim::motion::keyframes_paused(entity);
        let paused = paused_keys || (time.is_none() && light::keyed(entity));
        let here = time.is_some_and(|time| light::has_key(entity, time));
        let writable = light::editable(arena, layer);
        let create = self
            .picture()
            .is_some_and(|id| anim::timeline(arena, id).is_none());
        let caption = if animated {
            tr!("light-key-active", frame = self.world_frame() + 1)
        } else if paused {
            tr!("light-key-paused")
        } else {
            tr!("light-key-static")
        };
        ui.label(
            egui::RichText::new(caption)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.text_muted()),
        )
        .on_hover_text(tr!("light-key-help"));
        let help = if paused_keys {
            tr!("enable-keyframes-on-this-layer")
        } else if create {
            tr!("light-key-start")
        } else if time.is_none() {
            tr!("world-timeline-off")
        } else {
            tr!("light-key-help")
        };
        ui.horizontal_wrapped(|ui| {
            let key = ui::button("light-key", &tr!("light-key-add"))
                .icon(Icon::KeyframeAdd)
                .enabled(writable && !paused && (create || time.is_some()))
                .show(ui, theme);
            if ui::tooltip(key, &Tip::new(&help), theme).clicked() {
                self.pending_command = Some("figure.light.key");
            }
            if animated {
                if ui::icon_button("light-reset", Icon::Reset, &tr!("light-key-reset"))
                    .enabled(writable)
                    .show(ui, theme)
                    .on_hover_text(tr!("light-key-reset-help"))
                    .clicked()
                {
                    self.pending_command = Some("figure.light.reset");
                }
                if ui::icon_button("light-remove", Icon::Delete, &tr!("light-key-remove"))
                    .enabled(writable && here)
                    .show(ui, theme)
                    .clicked()
                {
                    self.pending_command = Some("figure.light.remove");
                }
            }
        });
        if animated {
            let mut options = vec![
                tr!("keyframe-smooth"),
                tr!("keyframe-linear"),
                tr!("keyframe-hold"),
            ];
            let mut selected = time
                .and_then(|time| light::ease_at(entity, time))
                .and_then(|mode| Ease::ALL.iter().position(|&ease| ease == mode))
                .unwrap_or_else(|| {
                    options.push(if here {
                        tr!("figure-key-mixed")
                    } else {
                        tr!("figure-key-tween")
                    });
                    options.len() - 1
                });
            if ui::dropdown(("light-ease", layer), &mut selected, &options)
                .width(ui.available_width())
                .label(&tr!("light-key-mode"))
                .enabled(writable && here)
                .show(ui, theme)
                .changed()
                && selected < Ease::ALL.len()
            {
                self.pending_command = Some(
                    [
                        "figure.light.smooth",
                        "figure.light.linear",
                        "figure.light.hold",
                    ][selected],
                );
            }
        }
        ui.add_enabled_ui(writable, |ui| light_rows(ui, theme, view))
            .inner
    }
}

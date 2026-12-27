//! An optional parent picker beside the local position fields. Changing a
//! dropdown never moves anything until the user chooses an action.
use super::{Action, WorldTools, buttons_enabled};
use crate::{
    anim::motion,
    figure,
    three::world::{self, Parent},
};
use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_wm::{Theme, icons::Icon, ui};

#[derive(Debug)]
pub(super) struct Pick {
    child: EntityId,
    original: Option<Parent>,
    target: Option<Parent>,
}

fn choices(arena: &Arena, id: EntityId, members: &[EntityId]) -> Vec<EntityId> {
    let mut blocked = std::collections::HashSet::from([id]);
    let mut visit = vec![id];
    while let Some(parent) = visit.pop() {
        for child in world::children(arena, parent) {
            if blocked.insert(child) {
                visit.push(child);
            }
        }
    }
    members
        .iter()
        .copied()
        .filter(|id| !blocked.contains(id))
        .collect()
}

fn name(arena: &Arena, id: EntityId) -> String {
    arena.get_by_id(id).map_or_else(
        |_| tr!("world-parent-gone"),
        |layer| layer.name().to_owned(),
    )
}

fn select(
    ui: &mut Ui,
    theme: &Theme,
    key: &str,
    title: &str,
    index: &mut usize,
    labels: &[String],
) {
    ui.label(super::super::small_text(theme)(title));
    ui::input::dropdown_wheel_on_focus(ui, |ui| {
        ui::dropdown(key, index, labels)
            .label(title)
            .width(ui.available_width())
            .show(ui, theme)
    });
}

impl WorldTools {
    pub(super) fn attachment(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        child: EntityId,
        members: &[EntityId],
    ) {
        let original = world::parent(arena, child);
        let linked = world::has_parent(arena, child);
        if !linked && members.len() < 2 {
            self.attachment = None;
            return;
        }
        let changed = self
            .attachment
            .as_ref()
            .is_some_and(|p| p.child != child || p.original != original);
        if changed {
            self.attachment = None;
        }
        let open = self.attachment.is_some();
        let label = if linked {
            tr!("world-parent-attached")
        } else {
            tr!("world-parent-pick")
        };
        if ui::toggle_button("parent-open", &label, open)
            .icon(Icon::Link)
            .full_width()
            .hint(&tr!("world-parent-help"))
            .show(ui, theme)
            .clicked()
        {
            self.attachment = (!open).then_some(Pick {
                child,
                original,
                target: original.or_else(|| {
                    let [first, second] = members else {
                        return None;
                    };
                    Some(Parent {
                        member: if *first == child { *second } else { *first },
                        joint: None,
                    })
                }),
            });
        }
        if let Some(p) = original {
            let mut parent = name(arena, p.member);
            if let Some(point) = p.joint
                && let Some(model) =
                    figure::of_layer(arena, p.member).and_then(|id| arena.get_by_id(id).ok())
                && let Some(joint) = figure::Body::of(model).joints().get(point)
            {
                parent.push_str(" / ");
                parent.push_str(&crate::localize(joint.name));
            }
            ui.label(super::super::small_text(theme)(&tr!(
                "world-parent-local",
                name = parent
            )));
        }
        let Some(pick) = self.attachment.as_mut() else {
            return;
        };
        let healthy = !linked || world::parent_valid(arena, child);
        let keyed = motion::placement_keyed(arena, child);
        if linked
            && buttons_enabled(
                ui,
                theme,
                [(
                    "parent-release",
                    Icon::LayerTransferDown,
                    tr!("world-parent-unbind"),
                    tr!("world-parent-unbind-help"),
                )],
                [!healthy || !keyed],
            )[0]
            .clicked()
        {
            self.pending = Some(Action::Release(child));
            return;
        }
        if !healthy || keyed {
            let message = if !healthy {
                tr!("world-parent-missing")
            } else {
                tr!("world-parent-keys")
            };
            crate::dialogs::note(ui, &message, theme);
            return;
        }

        let sources = choices(arena, child, members);
        if sources.is_empty() {
            crate::dialogs::note(ui, &tr!("world-parent-no-choice"), theme);
            return;
        }
        let mut names = vec![tr!("world-parent-choose")];
        names.extend(sources.iter().map(|&id| name(arena, id)));
        let mut index = pick
            .target
            .and_then(|p| sources.iter().position(|&id| p.member == id))
            .map_or(0, |i| i + 1);
        select(
            ui,
            theme,
            "parent-layer",
            &tr!("world-parent-layer"),
            &mut index,
            &names,
        );
        let Some(&member) = index.checked_sub(1).and_then(|i| sources.get(i)) else {
            pick.target = None;
            return;
        };
        let mut parent = pick
            .target
            .filter(|p| p.member == member)
            .unwrap_or(Parent {
                member,
                joint: None,
            });
        let joints = figure::of_layer(arena, member)
            .and_then(|model| arena.get_by_id(model).ok())
            .map(|model| figure::Body::of(model).joints())
            .unwrap_or_default();
        if joints.is_empty() {
            parent.joint = None;
        } else {
            let mut labels = vec![tr!("world-parent-origin")];
            labels.extend(joints.iter().map(|j| crate::localize(j.name)));
            let mut socket = parent
                .joint
                .filter(|&i| i < joints.len())
                .map_or(0, |i| i + 1);
            select(
                ui,
                theme,
                "parent-joint",
                &tr!("world-parent-point"),
                &mut socket,
                &labels,
            );
            parent.joint = socket.checked_sub(1);
        }
        pick.target = Some(parent);
        let [bind, snap] = buttons_enabled(
            ui,
            theme,
            [
                (
                    "parent-follow",
                    Icon::Link,
                    tr!("world-parent-keep"),
                    tr!("world-parent-keep-help"),
                ),
                (
                    "parent-move",
                    Icon::Pin,
                    tr!("world-parent-move"),
                    tr!("world-parent-move-help"),
                ),
            ],
            [original != Some(parent), true],
        );
        if bind.clicked() || snap.clicked() {
            self.pending = Some(Action::Bind(child, parent, snap.clicked()));
        }
    }
}

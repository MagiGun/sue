//! The camera strip stays above the shot. Member controls sit along the
//! lower edge, folding into a menu when there isn't room for the labels.

use super::{Action, Gesture, SuePaint, Tool, world};
use crate::canvas::marks;
use crate::panels::tool_property::world::{CelAction, CelInfo, Mode};
use crate::three;
use egui::{Pos2, Rect, StrokeKind, Ui, vec2};
use sue_core::EntityId;
use sue_wm::ui::{self, Radius, Space};
use sue_wm::{AppletContext, Theme};

struct Item {
    title: String,
    hint: String,
    action: Action,
    active: bool,
    enabled: bool,
}

impl Item {
    fn new(title: String, hint: String, action: Action) -> Self {
        Self {
            title,
            hint,
            action,
            active: false,
            enabled: true,
        }
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

fn cel_items(out: &mut Vec<Item>, member: EntityId, info: CelInfo) {
    for (title, hint, action, enabled) in [
        (
            info.title,
            tr!("world-cel-current-help"),
            CelAction::Draw,
            info.drawing,
        ),
        (
            tr!("world-cel-new"),
            tr!("world-cel-new-help"),
            CelAction::New,
            info.editable,
        ),
        (
            tr!("world-cel-previous"),
            tr!("world-cel-previous-help"),
            CelAction::Previous,
            info.previous,
        ),
        (
            tr!("world-cel-next"),
            tr!("world-cel-next-help"),
            CelAction::Next,
            info.next,
        ),
    ] {
        out.push(Item::new(title, hint, Action::Cel(member, action)).enabled(enabled));
    }
}

impl SuePaint {
    fn stage_items(
        &self,
        arena: &sue_core::Arena,
        world: EntityId,
        member: Option<EntityId>,
    ) -> Vec<Item> {
        let mut out = Vec::new();
        let editing = self.layer() != Some(world);
        if !editing {
            for mode in [Mode::Move, Mode::Depth, Mode::Turn, Mode::Scale] {
                out.push(Item {
                    title: mode.label(),
                    hint: match mode {
                        Mode::Move => tr!("world-arrange-help"),
                        Mode::Depth => tr!("world-depth-help"),
                        Mode::Turn => tr!("world-turn-help"),
                        Mode::Scale => tr!("world-scale-help"),
                    },
                    action: Action::Arrange(mode),
                    active: self.pose_controls.camera(world).is_none()
                        && self.extras.world.mode == mode,
                    enabled: true,
                });
            }
        }
        if let Some(member) = member {
            let mut additional = Vec::new();
            if !three::is_3d(arena, member) {
                let cel = self
                    .doc()
                    .and_then(|d| CelInfo::of(arena, d.picture, member, self.world_frame()));
                let live = world::is_live_plane(arena, member);
                let animated = cel.is_some();
                let has_source = cel.as_ref().is_none_or(|info| info.drawing);
                if let Some(info) = cel {
                    let duplicate = info.editable && info.drawing;
                    cel_items(
                        if editing { &mut out } else { &mut additional },
                        member,
                        info,
                    );
                    additional.push(
                        Item::new(
                            tr!("world-cel-duplicate"),
                            tr!("world-cel-duplicate-help"),
                            Action::Cel(member, CelAction::Duplicate),
                        )
                        .enabled(duplicate),
                    );
                }
                if live {
                    if !editing {
                        out.push(Item::new(
                            tr!("world-panel-edit"),
                            tr!("world-live-edit-help"),
                            Action::Edit(member),
                        ));
                    }
                } else if editing && self.extras.world.projected == self.layer() {
                    out.push(
                        Item::new(
                            tr!("world-flat"),
                            tr!("world-panel-edit-plane"),
                            Action::Edit(member),
                        )
                        .enabled(has_source),
                    );
                } else {
                    out.push(
                        Item::new(
                            tr!("world-draw-here"),
                            tr!("world-draw-here-help"),
                            Action::Draw(member),
                        )
                        .enabled(has_source),
                    );
                }
                out.push(Item::new(
                    tr!("world-fit-plane"),
                    tr!("world-fit-plane-help"),
                    Action::Frame(member),
                ));
                if self.extras.world.back.is_some_and(|p| {
                    p.world == world
                        && p.key == self.camera_time_3d(arena, world)
                        && self.doc().is_some_and(|d| d.frame == p.frame)
                }) {
                    out.push(Item::new(
                        tr!("world-last-view"),
                        tr!("world-last-view-help"),
                        Action::Back,
                    ));
                }
                if !animated
                    && !live
                    && self.picture().is_some_and(|picture| {
                        world::cels::can_convert(arena, picture, world, member)
                    })
                {
                    additional.push(Item::new(
                        tr!("world-cel-animate"),
                        tr!("world-cel-animate-help"),
                        Action::Cel(member, CelAction::Animate),
                    ));
                }
            }
            if !editing && crate::figure::of_layer(arena, member).is_some() {
                let writable = crate::anim::motion::figure::editable(arena, member);
                out.push(
                    Item::new(
                        tr!("poses"),
                        tr!("figure-key-library"),
                        Action::Poses(member),
                    )
                    .enabled(writable),
                );
                let timing = self
                    .timeline_time_3d(arena)
                    .and_then(|t| crate::anim::motion::figure::timing(arena, member, t));
                let mut key_pose = Item::new(
                    tr!("key-figure"),
                    tr!("figure-key-help"),
                    Action::KeyFigure(member),
                )
                .enabled(writable);
                key_pose.active = crate::studio_mode::PoseKey::at(timing).keyed();
                out.push(key_pose);
                additional.push(Item::new(
                    tr!("world-panel-edit"),
                    tr!("world-panel-edit-model"),
                    Action::Edit(member),
                ));
                if let Some(keys) = timing {
                    for (next, label, active) in [
                        (false, tr!("figure-key-prev"), keys.previous.is_some()),
                        (true, tr!("figure-key-next"), keys.next.is_some()),
                    ] {
                        additional.push(
                            Item::new(
                                label,
                                tr!("pose-rail-nav-help"),
                                Action::StepPose(member, next),
                            )
                            .enabled(active),
                        );
                    }
                }
            }
            let auto = self.camera_time_3d(arena, member).is_some()
                && crate::anim::motion::placement_keyed(arena, member);
            out.push(Item::new(
                if auto {
                    tr!("world-update-key")
                } else {
                    tr!("world-key-member")
                },
                tr!("world-key-member-help"),
                Action::KeyMember(member),
            ));
            if editing {
                // The overflow button should displace framing actions
                // before it hides a drawing's placement key.
                out.sort_by_key(|item| match item.action {
                    Action::Cel(_, CelAction::Draw | CelAction::New) => 0,
                    Action::KeyMember(_) => 1,
                    _ => 2,
                });
            }
            out.append(&mut additional);
        }
        if !editing {
            out.push(Item::new(
                tr!("world-panel-new"),
                tr!("world-panel-new-help"),
                Action::AddPlane,
            ));
            out.push(Item::new(
                tr!("world-panel-key"),
                tr!("world-panel-key-help"),
                Action::Key,
            ));
        }
        if let Some(member) = member
            && !three::is_3d(arena, member)
            && !editing
        {
            // The per-plane override never rewrites the plane's placement
            // or its rotation keys. Match view once explicitly changes them.
            let follows = world::faces_camera(arena, world, member);
            out.push(Item::new(
                if follows {
                    tr!("world-original-angle")
                } else {
                    tr!("world-always-face")
                },
                tr!("world-toggle-facing-help"),
                Action::PlaneFacing(member, Some(!follows)),
            ));
            out.push(Item::new(
                tr!("world-align-now"),
                tr!("world-align-now-help"),
                Action::Align(member),
            ));
        }
        out
    }

    pub(crate) fn world_strip(
        &mut self,
        ui: &mut Ui,
        stage: &crate::canvas::stage::Stage,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let viewport = stage.canvas;
        if !self.ready
            || self.touch.fullscreen
            || self.dialog.is_some()
            || self.sheet.is_some()
            || self.files.dialog_open()
            || self.menubar.is_open()
            || self.transform.is_some()
            || self.warp.is_some()
            || self.doc().is_some_and(|doc| doc.playing.is_some())
        {
            return;
        }
        let Some(layer) = self.layer() else { return };
        let arena = &cx.world.arena;
        let (world, member) = if world::is_world(arena, layer) {
            if self.toolbox.tool() != Tool::Operation || self.toolbox.current().mode != 0 {
                return;
            }
            let selected = self
                .extras
                .world
                .selected
                .filter(|&id| world::owner(arena, id) == Some(layer));
            (layer, selected)
        } else if let Some(owner) = world::owner(arena, layer) {
            if three::is_3d(arena, layer) {
                return;
            }
            (owner, Some(layer))
        } else {
            return;
        };
        if !three::scene::editable(arena, world) {
            return;
        }
        let member = member.map(|id| world::member(arena, id));
        let arranging = matches!(self.gesture, Some(Gesture::World(_)));
        if self.gesture.is_some() && !arranging {
            return;
        }
        if let (Some(id), Some(doc)) = (member, self.doc())
            && !three::is_3d(arena, id)
            && (world == layer || self.extras.world.projected == Some(layer))
        {
            let map = if layer == world {
                self.stage_map(arena, world, id)
            } else {
                None
            };
            let chosen = map.as_ref().or_else(|| {
                self.extras
                    .world
                    .ink_map
                    .as_ref()
                    .filter(|(source, _)| *source == layer)
                    .map(|(_, map)| map)
            });
            if let Some(corners) = chosen.and_then(world::render::Drawing::corners) {
                let screen = corners.map(|p| doc.view.to_screen(viewport, size, Pos2::from(p)));
                let painter = ui.painter().with_clip_rect(viewport);
                if screen.iter().all(|p| p.is_finite()) {
                    marks::guide(&painter, screen.to_vec(), true, theme);
                    for corner in screen {
                        marks::dot(&painter, corner, true, theme);
                    }
                }
            }
        }
        if arranging {
            return;
        }
        let pad = theme.space(Space::P2);
        let Some(room) = stage.actions else {
            return;
        };
        let mut items = self.stage_items(arena, world, member);
        if items.is_empty() {
            return;
        }
        let id = egui::Id::unique(("world-strip", world, layer));
        let density = stage.density;
        let more = tr!("world-more");
        let width = |title: &str| {
            ui::button("world-size", title)
                .size(ui.painter(), theme, density)
                .x
                .max(density.min_hit())
                + theme.space(Space::P4)
        };
        let cap = room.width() - pad * 2.;
        let compact_more = width(&more) > cap;
        let more_size = if compact_more {
            density.min_hit()
        } else {
            width(&more)
        };
        // A phone keeps the chosen transform, drawing and keying in reach.
        // Changing mode in More promotes that mode into the first slot.
        if layer == world && member.is_some() && cap < theme.space(Space::P48) * 12. {
            let current = self.extras.world.mode;
            items.sort_by_key(|item| match item.action {
                Action::Arrange(mode) if mode == current => 0,
                Action::Draw(_) | Action::Poses(_) => 1,
                Action::Edit(id) if world::is_live_plane(arena, id) => 1,
                Action::KeyFigure(_) => 2,
                Action::KeyMember(_) => 3,
                _ => 4,
            });
            if cap < theme.space(Space::P48) * 8. {
                for item in &mut items {
                    match item.action {
                        Action::Draw(_) => item.title = tr!("world-narrow-draw"),
                        Action::KeyFigure(_) => item.title = tr!("world-pose-key"),
                        Action::KeyMember(target) => {
                            item.title = tr!("world-narrow-key");
                            item.active = self.camera_time_3d(arena, target).is_some()
                                && crate::anim::motion::placement_keyed(arena, target);
                        }
                        _ => {}
                    }
                }
            }
        }
        // Dragging now moves the shot. Promote its own key, and never
        // leave a bare "Key" that would silently move a different track.
        if layer == world && self.pose_controls.camera(world).is_some() {
            for item in &mut items {
                match item.action {
                    Action::Key => item.active = self.camera_time_3d(arena, world).is_some(),
                    Action::KeyMember(_) => item.title = tr!("world-key-member"),
                    _ => {}
                }
            }
            items.sort_by_key(|item| match item.action {
                Action::Key => 0,
                Action::Arrange(Mode::Move) => 1,
                Action::KeyMember(_) => 3,
                _ => 2,
            });
        }
        let mut widths = items
            .iter()
            .map(|item| width(&item.title))
            .collect::<Vec<_>>();
        let height = density.control_height().max(density.min_hit());
        let bar;
        let extra;
        if stage.column {
            let rows = ((room.height() - 2. * pad) / height).floor() as usize;
            if rows == 0 || more_size > cap {
                return;
            }
            let fit = widths.iter().take(rows).take_while(|&&w| w <= cap).count();
            extra = fit < items.len();
            widths.truncate(fit.min(rows - usize::from(extra)));
            let used = (widths.len() + usize::from(extra)) as f32 * height + 2. * pad;
            bar = Rect::from_center_size(room.center(), vec2(room.width(), used));
            widths.fill(cap);
        } else {
            let mut total = widths.iter().sum::<f32>();
            while total
                + if widths.len() < items.len() {
                    more_size
                } else {
                    0.
                }
                > cap
                && !widths.is_empty()
            {
                total -= widths.pop().unwrap_or_default();
            }
            extra = widths.len() < items.len();
            if extra {
                total += more_size;
            }
            if total > cap {
                return;
            }
            let outer = total + 2. * pad;
            bar = Rect::from_center_size(room.center(), vec2(outer, room.height()));
        }
        if layer == world
            && let Some(target) = stage.picker
            && !stage.members.is_empty()
        {
            crate::launchers::note(ui.ctx(), target);
            sue_wm::cover::cover(ui.ctx(), ui.layer_id(), target);
            let chosen =
                self.extras
                    .world
                    .pick_member_at(ui, theme, arena, &stage.members, Some(target));
            if Some(chosen) != member {
                self.pose_controls.arrange_world();
            }
        }
        let inner = bar.shrink(pad);
        let painter = ui.painter().with_clip_rect(room);
        painter.rect_filled(bar, theme.corner(Radius::Lg), theme.panel);
        painter.rect_stroke(
            bar,
            theme.corner(Radius::Lg),
            theme.hairline(),
            StrokeKind::Inside,
        );
        crate::launchers::note(ui.ctx(), bar);
        sue_wm::cover::cover(ui.ctx(), ui.layer_id(), bar);
        let mut clicked = None;
        let mut origin = inner.min;
        for (i, (&width, item)) in widths.iter().zip(&items).enumerate() {
            let at = Rect::from_min_size(origin, vec2(width, height));
            let button = if matches!(item.action, Action::Arrange(_)) || item.active {
                ui::toggle_button(id.with(i), &item.title, item.active)
            } else {
                ui::button(id.with(i), &item.title)
            };
            if button
                .enabled(item.enabled)
                .hint(&item.hint)
                .show_at(ui, at, theme)
                .clicked()
            {
                clicked = Some(item.action);
            }
            if stage.column {
                origin.y += height;
            } else {
                origin.x += width;
            }
        }
        if extra {
            let at = Rect::from_min_max(origin, inner.max);
            let answer = if compact_more {
                ui::icon_button(id.with("more"), sue_wm::icons::Icon::More, &more)
                    .caption(&more)
                    .show_at(ui, at, theme)
            } else {
                ui::button(id.with("more"), &more).show_at(ui, at, theme)
            };
            self.extras.world.choices(answer, theme, |ui| {
                for (index, item) in items.iter().enumerate().skip(widths.len()) {
                    // The strip's short captions are ambiguous side by side.
                    let title = match item.action {
                        Action::KeyFigure(_) => tr!("pose-rail-world-pose"),
                        Action::KeyMember(_) => tr!("pose-rail-world-place"),
                        _ => item.title.clone(),
                    };
                    let response = ui::list_row(index, &title)
                        .enabled(item.enabled)
                        .selected(
                            item.active
                                && !matches!(item.action, Action::KeyMember(_) | Action::Key),
                        )
                        .show(ui, theme)
                        .response;
                    if response.on_hover_text(&item.hint).clicked() {
                        return Some(item.action);
                    }
                }
                None
            });
        }
        if let Some(action) = clicked.or_else(|| self.extras.world.pending.take()) {
            self.world_action(cx, action);
        }
    }
}

#[cfg(test)]
mod live_tests {
    use super::*;

    #[test]
    fn live_sources_offer_native_edit_and_keep_raster_only_actions_off_the_strip() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            let page = paint.picture().unwrap();
            paint.new_world(cx);
            let camera = paint.layer().unwrap();
            let (make, source) =
                crate::doc::add_vector_layer(&cx.world.arena, page, None, "Ink".into()).unwrap();
            assert!(SuePaint::apply(cx, make));
            paint.world_action(cx, Action::Attach(source));
            let items = paint.stage_items(&cx.world.arena, camera, Some(source));
            assert!(items.iter().any(|item| item.action == Action::Edit(source)));
            assert!(
                items
                    .iter()
                    .any(|item| item.action == Action::Frame(source))
            );
            assert!(!items.iter().any(|item| matches!(
                item.action,
                Action::Draw(_) | Action::Cel(_, CelAction::Animate)
            )));
            paint.world_action(cx, Action::Edit(source));
            // A stale press or undo cannot turn an editable source into a paint plane.
            paint.extras.world.projected = Some(source);
            paint.prepare_world_input(&cx.world.arena);
            assert!(paint.extras.world.projected.is_none());
            assert!(paint.extras.world.ink_map.is_none());
            assert_eq!(paint.world_canvas_state(&cx.world.arena).0, Some(source));
            paint.enter_world(cx);
            paint.world_action(cx, Action::AddPlane);
            let raster = paint.layer().unwrap();
            paint.enter_world(cx);
            let items = paint.stage_items(&cx.world.arena, camera, Some(raster));
            assert!(items.iter().any(|item| item.action == Action::Draw(raster)));
            assert!(
                items
                    .iter()
                    .any(|item| item.action == Action::Cel(raster, CelAction::Animate))
            );
        });
    }
}

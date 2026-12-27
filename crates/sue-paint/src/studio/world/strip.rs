//! The camera strip stays above the shot. Member controls sit along the
//! lower edge, folding into a menu when there isn't room for the labels.

use super::{Action, Gesture, SuePaint, Tool, world};
use crate::canvas::marks;
use crate::panels::tool_property::world::{CelAction, CelInfo, Mode};
use crate::three;
use egui::{Pos2, Rect, StrokeKind, Ui, vec2};
use sue_core::EntityId;
use sue_wm::ui::{self, Density, Radius, Space};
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
                if editing && self.extras.world.projected == self.layer() {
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
                out.push(
                    Item::new(
                        tr!("key-figure"),
                        tr!("figure-key-help"),
                        Action::KeyFigure(member),
                    )
                    .enabled(writable),
                );
                additional.push(Item::new(
                    tr!("world-panel-edit"),
                    tr!("world-panel-edit-model"),
                    Action::Edit(member),
                ));
                if let Some(keys) = self
                    .timeline_time_3d(arena)
                    .and_then(|t| crate::anim::motion::figure::timing(arena, member, t))
                {
                    for (next, label, active) in [
                        (false, tr!("figure-key-prev"), keys.previous.is_some()),
                        (true, tr!("figure-key-next"), keys.next.is_some()),
                    ] {
                        additional.push(
                            Item::new(
                                label,
                                tr!("figure-key-help"),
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
        viewport: Rect,
        size: [u32; 2],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let slot = ui.scope_id().with("sue-world-camera-area");
        let camera_bar = ui.data_mut(|data| data.remove_temp::<Option<Rect>>(slot).flatten());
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
        let room = viewport.shrink(theme.space(if self.ruler_bar {
            Space::P32
        } else {
            Space::P8
        }));
        if room.width() < 70. || room.height() < if layer == world { 150. } else { 116. } {
            return;
        }
        let mut items = self.stage_items(arena, world, member);
        if items.is_empty() {
            return;
        }
        let id = egui::Id::unique(("world-strip", world, layer));
        let density = Density::of(ui);
        let more = tr!("world-more");
        let width = |title: &str| {
            ui::button("world-size", title)
                .size(ui.painter(), theme, density)
                .x
                .max(density.min_hit())
                + theme.space(Space::P4)
        };
        let cap = room.width() - pad * 2.;
        let more_size = width(&more);
        // A phone keeps the chosen transform, drawing and keying in reach.
        // Changing mode in More promotes that mode into the first slot.
        if layer == world && member.is_some() && cap < theme.space(Space::P48) * 12. {
            let current = self.extras.world.mode;
            items.sort_by_key(|item| match item.action {
                Action::Arrange(mode) if mode == current => 0,
                Action::Draw(_) | Action::Poses(_) => 1,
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
        let extra = widths.len() < items.len();
        if extra {
            total += more_size;
        }
        if total > cap {
            return;
        }
        let height = density.control_height().max(density.min_hit());
        let bar = Rect::from_center_size(
            room.center_bottom() - egui::Vec2::Y * (height * 0.5 + pad),
            vec2(total, height) + egui::Vec2::splat(pad + pad),
        );
        if layer == world
            && let Some(doc) = self.doc()
        {
            let gap = theme.space(Space::P4);
            let slot = theme.space(Space::P48);
            let target_size = vec2((slot * 4.).min(room.width()), height);
            let right = Rect::from_min_size(
                room.right_top() - egui::Vec2::X * target_size.x,
                target_size,
            );
            let below = Rect::from_center_size(
                bar.center_top() - egui::Vec2::Y * (height * 0.5 + gap),
                target_size,
            );
            let target = if camera_bar.is_none_or(|top| !top.expand(gap).intersects(right)) {
                right
            } else {
                below
            };
            if room.contains_rect(target)
                && camera_bar.is_none_or(|top| !top.expand(gap).intersects(target))
            {
                let mut members = world::members(arena, doc.picture, world);
                if !members.is_empty() {
                    members.reverse();
                    crate::launchers::note(ui.ctx(), target);
                    sue_wm::cover::cover(ui.ctx(), ui.layer_id(), target);
                    let chosen =
                        self.extras
                            .world
                            .pick_member_at(ui, theme, arena, &members, Some(target));
                    if Some(chosen) != member {
                        self.pose_controls.arrange_world();
                    }
                }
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
        let mut x = inner.left();
        for (i, (&width, item)) in widths.iter().zip(&items).enumerate() {
            let at = Rect::from_min_size(egui::pos2(x, inner.top()), vec2(width, height));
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
            x += width;
        }
        if extra {
            let at = Rect::from_min_max(egui::pos2(x, inner.top()), inner.max);
            let answer = ui::button(id.with("more"), &more).show_at(ui, at, theme);
            self.extras.world.choices(answer, theme, |ui| {
                for (index, item) in items.iter().enumerate().skip(widths.len()) {
                    if ui::list_row(index, &item.title)
                        .enabled(item.enabled)
                        .show(ui, theme)
                        .response
                        .clicked()
                    {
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

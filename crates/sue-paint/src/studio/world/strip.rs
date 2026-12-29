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

/// A narrow phone can give up button padding, never its touch target.
/// The standard button uses two-point insets below `BUTTON_MIN_WIDTH` on
/// touch screens. Keep the full measured size above that boundary.
fn phone_width(ui: &Ui, theme: &Theme, title: &str, regular: f32, hit: f32) -> f32 {
    if ui::Density::of(ui) == ui::Density::Touch {
        let text = ui.painter().layout_no_wrap(
            title.to_owned(),
            theme.text_font(ui::TextRole::BodyStrong),
            theme.text,
        );
        let tight = (text.size().x.ceil() + theme.space(Space::P8)).max(hit);
        if tight < ui::BUTTON_MIN_WIDTH {
            return tight;
        }
    }
    regular
}

/// A full-height phone has a separate row reserved for the selected layer.
/// Use the unused width next to the picker. The side rail and source editor
/// have no such row, so their readout belongs inside the action area.
fn phone_frame(
    room: &mut Rect,
    picker: &mut Option<Rect>,
    column: bool,
    label: egui::Vec2,
    hit: f32,
    gap: f32,
) -> Option<Rect> {
    if label.y > room.height() {
        return None;
    }
    let width = label.x.ceil() + 4. * gap;
    if column {
        let height = label.y.ceil() + gap;
        if room.height() < height + hit + gap || room.width() < label.x {
            return None;
        }
        let rect = Rect::from_min_size(room.min, vec2(room.width(), height));
        room.min.y = rect.bottom();
        return Some(rect);
    }
    if let Some(pick) = picker
        && pick.bottom() <= room.top()
        && (pick.center().x - room.center().x).abs() < 0.5
        && room.width() >= width + gap + hit * 2.
    {
        let select = pick.width().min(room.width() - width - gap);
        let left = room.center().x - (width + gap + select) / 2.;
        let rect = Rect::from_min_size(egui::pos2(left, pick.top()), vec2(width, pick.height()));
        pick.min.x = rect.right() + gap;
        pick.max.x = pick.left() + select;
        return Some(rect);
    }
    if room.width() >= width + hit + 2. * gap {
        let rect = Rect::from_min_size(room.min, vec2(width, room.height()));
        room.min.x = rect.right() + gap;
        return Some(rect);
    }
    None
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
        phone: bool,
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
            // Match place_world on phones. A layer with other keyframes
            // enabled can record its first placement on the next drag.
            let auto = self.camera_time_3d(arena, member).is_some()
                && (phone || crate::anim::motion::placement_keyed(arena, member));
            let mut key = Item::new(
                if auto {
                    tr!("world-update-key")
                } else {
                    tr!("world-key-member")
                },
                tr!("world-key-member-help"),
                Action::KeyMember(member),
            );
            key.active = phone && auto;
            out.push(key);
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
            let auto = phone && self.camera_time_3d(arena, world).is_some();
            let mut key = Item::new(
                if auto {
                    tr!("world-camera-auto-key")
                } else {
                    tr!("world-panel-key")
                },
                tr!("world-panel-key-help"),
                Action::Key,
            );
            key.active = auto;
            out.push(key);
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
        let Some(mut room) = stage.actions else {
            return;
        };
        let phone = cx.view.form_factor == sue_platform::FormFactor::Mobile;
        let mut items = self.stage_items(arena, world, member, phone);
        if items.is_empty() {
            return;
        }
        let id = egui::Id::unique(("world-strip", world, layer));
        let density = stage.density;
        let mut picker = stage.picker;
        let camera_tool = layer == world && self.pose_controls.camera(world).is_some();
        let primary = if camera_tool {
            Action::Key
        } else {
            member.map_or(Action::Key, Action::KeyMember)
        };
        let frame = (phone && self.timeline_time_3d(arena).is_some()).then(|| {
            tr!(
                "world-strip-frame",
                frame = self.world_frame().saturating_add(1)
            )
        });
        let short = phone && stage.camera_menu.is_some() && picker.is_some();
        if let Some(title) = frame.as_ref().filter(|_| !short) {
            let text = ui.painter().layout_no_wrap(
                title.clone(),
                theme.text_font(ui::TextRole::BodyStrong),
                theme.text,
            );
            if let Some(rect) = phone_frame(
                &mut room,
                &mut picker,
                stage.column,
                text.size(),
                density.min_hit(),
                theme.space(Space::P4),
            ) {
                crate::launchers::note(ui.ctx(), rect);
                sue_wm::cover::cover(ui.ctx(), ui.layer_id(), rect);
                let painter = ui.painter().with_clip_rect(rect);
                painter.rect_filled(rect, theme.corner(Radius::Lg), theme.panel);
                painter.galley(rect.center() - text.size() / 2., text, theme.text);
            }
        }
        let more = tr!("world-more");
        let width = |title: &str| {
            ui::button("world-size", title)
                .size(ui.painter(), theme, density)
                .x
                .max(density.min_hit())
                + theme.space(Space::P4)
        };
        // A phone keeps the chosen transform, drawing and keying in reach.
        // Changing mode in More promotes that mode into the first slot.
        if layer == world
            && member.is_some()
            && room.width() - pad * 2. < theme.space(Space::P48) * 12.
        {
            let current = self.extras.world.mode;
            items.sort_by_key(|item| match item.action {
                Action::Arrange(mode) if mode == current => 0,
                Action::Draw(_) | Action::Poses(_) => 1,
                Action::Edit(id) if world::is_live_plane(arena, id) => 1,
                Action::KeyMember(_) => {
                    if phone {
                        2
                    } else {
                        3
                    }
                }
                Action::KeyFigure(_) => {
                    if phone {
                        3
                    } else {
                        2
                    }
                }
                _ => 4,
            });
            if room.width() - pad * 2. < theme.space(Space::P48) * 8. {
                for item in &mut items {
                    match item.action {
                        Action::Draw(_) => item.title = tr!("world-narrow-draw"),
                        Action::KeyFigure(_) => item.title = tr!("world-pose-key"),
                        Action::KeyMember(target) if !phone => {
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
        if camera_tool || phone && layer == world && member.is_none() {
            for item in &mut items {
                match item.action {
                    Action::Key => item.active = self.camera_time_3d(arena, world).is_some(),
                    Action::KeyMember(_) if !phone => item.title = tr!("world-key-member"),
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
        if short
            && let Some(pick) = &mut picker
            && let Some(key) = items.iter().position(|item| item.action == primary)
        {
            // A docked timeline leaves one row. Put the frame on the
            // key itself and give the rest of the row back to the picker.
            if let Some(label) = &frame {
                widths[key] = [&items[key].title, label]
                    .into_iter()
                    .map(|line| {
                        ui.painter()
                            .layout_no_wrap(
                                line.clone(),
                                theme.text_font(ui::TextRole::BodyStrong),
                                theme.text,
                            )
                            .size()
                            .x
                            .ceil()
                    })
                    .fold(density.min_hit(), f32::max)
                    + theme.space(Space::P8);
            }
            let gap = theme.space(Space::P4);
            let needed = widths[key] + density.min_hit() + 2. * pad;
            pick.max.x = (room.right() - needed - gap).max(pick.left() + density.min_hit());
            room.min.x = pick.right() + gap;
            items[..=key].rotate_right(1);
            widths[..=key].rotate_right(1);
        }
        let cap = room.width() - pad * 2.;
        let compact_more = short || width(&more) > cap;
        let mut more_size = if compact_more {
            density.min_hit()
        } else {
            width(&more)
        };
        if phone && let Some(index) = items.iter().position(|item| item.action == primary) {
            // Prefer Move, Draw, Key layer, More in portrait. Shorten
            // the insets before moving any of those actions off the bar.
            let needs_menu = index + 1 < items.len();
            let needed = |widths: &[f32], menu: f32| {
                if stage.column {
                    let rows = ((room.height() - 2. * pad) / height).floor() as usize;
                    index + 1 + usize::from(needs_menu) > rows
                        || widths[..=index].iter().any(|&w| w > cap)
                } else {
                    widths[..=index].iter().sum::<f32>() + if needs_menu { menu } else { 0. } > cap
                }
            };
            if needed(&widths, more_size) && !stage.column {
                for (item, w) in items.iter().zip(&mut widths).take(index + 1) {
                    *w = phone_width(ui, theme, &item.title, *w, density.min_hit());
                }
                more_size = phone_width(ui, theme, &more, more_size, density.min_hit());
            }
            if needed(&widths, more_size) {
                // Long cel names or a short side rail must not push
                // the intended key action behind an unrelated command.
                items[..=index].rotate_right(1);
                widths[..=index].rotate_right(1);
            }
        }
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
            && let Some(target) = picker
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
            let stacked = frame.as_ref().filter(|_| short && item.action == primary);
            let title = if stacked.is_some() { "" } else { &item.title };
            let button = if matches!(item.action, Action::Arrange(_)) || item.active {
                ui::toggle_button(id.with(i), title, item.active)
            } else {
                ui::button(id.with(i), title)
            };
            let response = button
                .enabled(item.enabled)
                .hint(&item.hint)
                .show_at(ui, at, theme);
            if let Some(frame) = stacked {
                let painter = ui.painter().with_clip_rect(at);
                painter.text(
                    at.center(),
                    egui::Align2::CENTER_BOTTOM,
                    &item.title,
                    theme.text_font(ui::TextRole::BodyStrong),
                    theme.text,
                );
                painter.text(
                    at.center(),
                    egui::Align2::CENTER_TOP,
                    frame,
                    theme.text_font(ui::TextRole::Caption),
                    theme.text,
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        response.enabled(),
                        item.active,
                        format!("{}, {frame}", item.title),
                    )
                });
            }
            if response.clicked() {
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
                        Action::KeyMember(_) if !phone => tr!("pose-rail-world-place"),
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
    fn phone_frame_leaves_the_picker_and_original_drawing_area_clear() {
        for width in [268., 320., 338., 390.] {
            let mut row = Rect::from_min_size(egui::pos2(8., 600.), vec2(width - 16., 48.));
            let original = row;
            let original_pick = Rect::from_center_size(
                egui::pos2(row.center().x, row.top() - 26.),
                vec2(192., 44.),
            );
            let mut picker = Some(original_pick);
            let frame = phone_frame(&mut row, &mut picker, false, vec2(82., 16.), 44., 4.).unwrap();
            let pick = picker.unwrap();
            assert_eq!(row, original);
            assert_eq!(frame.top(), original_pick.top());
            assert_eq!(pick.top(), original_pick.top());
            assert!(frame.left() >= row.left() && pick.right() <= row.right());
            assert!(frame.right() < pick.left() && pick.width() >= 88.);
            assert!(frame.bottom() < row.top() && pick.bottom() < row.top());
        }
    }

    #[test]
    fn phone_frame_fits_above_four_landscape_actions_and_beside_source_actions() {
        let mut rail = Rect::from_min_size(Pos2::ZERO, vec2(156., 220.));
        let frame = phone_frame(&mut rail, &mut None, true, vec2(65., 16.), 44., 4.).unwrap();
        assert!(rail.top() >= frame.bottom() && rail.height() >= 4. * 44. + 4.);
        let mut row = Rect::from_min_size(Pos2::ZERO, vec2(304., 48.));
        let frame = phone_frame(&mut row, &mut None, false, vec2(65., 16.), 44., 4.).unwrap();
        assert!(row.left() > frame.right() && row.width() >= 3. * 44. + 4.);
    }

    #[test]
    fn phone_layer_and_camera_keys_show_their_own_recording_state() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            paint.new_world(cx);
            let camera = paint.layer().unwrap();
            let page = paint.picture().unwrap();
            let (add, plane) = world::add_plane(&cx.world.arena, page, camera).unwrap();
            assert!(SuePaint::apply(cx, add));
            paint.focus_world(&cx.world.arena, camera, Some(plane));
            let timeline = crate::anim::setup::create_timeline(
                &cx.world.arena,
                page,
                24,
                60,
                &crate::anim::setup::Settings::named("Shot"),
            );
            assert!(SuePaint::apply(cx, timeline));
            paint.timeline_on = true;
            paint.doc_mut().unwrap().frame = 31;
            let verify = |paint: &SuePaint, arena: &sue_core::Arena, layer_on, camera_on| {
                let items = paint.stage_items(arena, camera, Some(plane), true);
                let layer = items
                    .iter()
                    .find(|i| i.action == Action::KeyMember(plane))
                    .unwrap();
                let shot = items.iter().find(|i| i.action == Action::Key).unwrap();
                assert_eq!(layer.active, layer_on);
                assert_eq!(shot.active, camera_on);
                assert_eq!(
                    layer.title,
                    if layer_on {
                        tr!("world-update-key")
                    } else {
                        tr!("world-key-member")
                    }
                );
                assert_eq!(
                    shot.title,
                    if camera_on {
                        tr!("world-camera-auto-key")
                    } else {
                        tr!("world-panel-key")
                    }
                );
            };
            verify(paint, &cx.world.arena, false, false);
            paint.world_action(cx, Action::KeyMember(plane));
            verify(paint, &cx.world.arena, true, false);
            paint.world_action(cx, Action::Key);
            verify(paint, &cx.world.arena, true, true);
            assert!(cx.undo(false).unwrap());
            verify(paint, &cx.world.arena, true, false);
            paint.timeline_on = false;
            verify(paint, &cx.world.arena, false, false);
        });
    }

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
            let items = paint.stage_items(&cx.world.arena, camera, Some(source), false);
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
            let items = paint.stage_items(&cx.world.arena, camera, Some(raster), false);
            assert!(items.iter().any(|item| item.action == Action::Draw(raster)));
            assert!(
                items
                    .iter()
                    .any(|item| item.action == Action::Cel(raster, CelAction::Animate))
            );
        });
    }
}

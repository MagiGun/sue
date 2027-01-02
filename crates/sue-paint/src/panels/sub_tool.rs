//! The Sub Tool palette (its group tabs, its list of sub tools with their
//! sample strokes, the "Add Sub Tool" row and the buttons under the list)
//! and the Tool Property palette's header.
//!
//! A sub tool is dragged to another place in its list, onto a group tab
//! to move it into that group, or onto the Tool palette to make it a tool
//! of its own; a tool dragged here from the Tool palette goes back into
//! the tool shown. Right-click a sub tool for everything else.

use egui::{Align2, Color32, Id, Pos2, Rect, RichText, Sense, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, Radius, Space, TextRole};
use sue_wm::{AppletContext, ItemState, MenuItem, ShellRequest, Theme};

use crate::commands::subtool;
use crate::dock::Palette;
use crate::panels::child;
use crate::panels::sub_tool_detail::NamingKind;
use crate::panels::tool::ToolDrag;
use crate::studio::SuePaint;
use crate::tools::SubTool;

mod sample;
pub(crate) use sample::StrokeSamples;

/// The height of Tool Property's sample stroke.
const STROKE_PREVIEW: f32 = 48.0;

/// The width of a sub tool's sample stroke in the Sub Tool list, where
/// the names leave that much.
const SAMPLE_WIDTH: f32 = 88.0;

/// Keep the saved name and shortcut of Frame Border Division while
/// showing the two cutters by their names in the Frame Border palette.
fn sub_tool_label(sub: &SubTool) -> String {
    if sub.tool == crate::tools::Tool::Frame && sub.name == "Frame Border Division" {
        tr!("frame-divide-border")
    } else {
        crate::localize(&sub.name)
    }
}

/// How tall the Sub Tool palette's list shows in `room`: all of it when
/// its `count` rows of `tall` points (and the Add Sub Tool row of `add`
/// points) fit, else as many whole rows as fit, so no row is cut through
/// and the scroll bar says there are more.
fn list_height(count: usize, tall: f32, add: f32, spacing: f32, room: f32) -> f32 {
    let pitch = tall + spacing;
    let whole = count as f32 * pitch + add;
    if whole <= room {
        return room;
    }
    ((room + spacing) / pitch).floor().max(1.0) * pitch - spacing
}

/// Where a sub tool dragged in the list would land: before sub tool
/// `index` of the entry shown (or after the last when it is the list's
/// length).
fn landing(rows: &[(usize, Rect)], pointer: Pos2) -> Option<usize> {
    let (first, last) = (rows.first()?, rows.last()?);
    if pointer.y > last.1.bottom() {
        return Some(last.0 + 1);
    }
    rows.iter()
        .find(|(_, rect)| pointer.y < rect.center().y)
        .map(|(index, _)| *index)
        .or(Some(first.0))
}

/// Tabs that want to be `wants` wide in a bar of `width`, from its top
/// left corner: side by side, and in a row below where one does not fit.
/// With them how many rows there are.
fn tab_rows(wants: &[f32], width: f32, tall: f32) -> (Vec<Rect>, usize) {
    let mut at = Pos2::ZERO;
    let tabs = wants.iter().map(|want| {
        let want = want.min(width);
        if at.x > 0.0 && at.x + want > width {
            at = pos2(0.0, at.y + tall);
        }
        let tab = Rect::from_min_size(at, vec2(want, tall));
        at.x = tab.right();
        tab
    });
    let tabs: Vec<Rect> = tabs.collect();
    let rows = tabs
        .last()
        .map_or(1, |tab| (tab.top() / tall).round() as usize + 1);
    (tabs, rows)
}

fn followed_sub_tool(slot: usize, group: usize) -> Id {
    Id::unique(("sue-paint-subs-followed", slot, group))
}

impl SuePaint {
    /// Follow even a result picked again after scrolling away by hand.
    pub(super) fn follow_found_sub_tool(&self, ctx: &egui::Context) {
        let entry = self.toolbox.current_entry();
        let id = followed_sub_tool(self.toolbox.current_slot(), entry.group_of(entry.picked()));
        ctx.data_mut(|data| data.remove::<usize>(id));
    }

    pub(crate) fn tool_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let tabs = [
            (
                tr!("tool-group"),
                Palette::SubTool.symbol(),
                self.panels.sub_tool,
                None,
            ),
            (
                tr!("tool-settings"),
                Palette::ToolProperty.symbol(),
                self.panels.tool_property,
                Some(Palette::ToolProperty),
            ),
            (
                tr!("brush-size"),
                Palette::BrushGrid.symbol(),
                true,
                Some(Palette::BrushGrid),
            ),
        ];
        let (body, tab) = self.torn_header(ui, rect, &tabs, self.tool_tab, theme);
        self.tool_tab = tab;
        if !self.panels.sub_tool && self.tool_tab == 0 && !self.dock.is_open(Palette::ToolProperty)
        {
            self.tool_tab = 1;
        } else if !self.panels.tool_property && self.tool_tab == 1 {
            self.tool_tab = 0;
        }
        self.tool_panel_body(ui, body, cx, theme);
    }

    /// The Sub Tool palette's tab showing (`tool_tab`), in `body`.
    pub(crate) fn tool_panel_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.tool_tab == 2 {
            let pad = theme.space(Space::P8);
            self.brush_size_grid(ui, body.shrink(pad), theme);
            return;
        }
        if self.tool_tab == 0 {
            self.sub_tool_list(ui, body, cx, theme);
            return;
        }
        self.tool_property_body(ui, body, cx, theme);
    }

    /// The Sub Tool palette: the group tabs of the tool out, the sub tools
    /// of the group shown, the "Add Sub Tool" row, and the buttons under
    /// the list.
    fn sub_tool_list(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let pad = theme.space(Space::P8);
        let half_pad = pad / 2.0;
        let density = Density::of(ui);
        let footer = density.icon_button() + pad;
        let area = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - footer));
        let mut inner = child(ui, area.shrink(pad), "tool-panel");
        let slot = self.toolbox.current_slot();
        let entry = self.toolbox.current_entry().clone();
        let picked = entry.picked();
        let shown_group = entry.group_of(picked);
        let pointer = inner.ctx().pointer_latest_pos();
        let released = inner.ctx().input(|input| input.pointer.any_released());
        let dragging = egui::DragAndDrop::payload::<ToolDrag>(inner.ctx()).map(|drag| *drag);
        // The group tabs: flat tabs on a bar, the shown group's in the
        // panel's fill. Those that do not fit go on in a row below.
        let mut chips: Vec<(usize, Rect)> = Vec::new();
        let mut menu_on_group = None;
        let groups = entry.groups();
        if !groups.is_empty() {
            let painter = inner.painter().clone();
            let names: Vec<String> = groups
                .iter()
                .map(|found| crate::localize(&found.name))
                .collect();
            let strong = theme.text_font(TextRole::BodyStrong);
            let wants: Vec<f32> = names
                .iter()
                .map(|name| {
                    painter
                        .layout_no_wrap(name.clone(), strong.clone(), theme.text)
                        .size()
                        .x
                        + pad * 2.0
                })
                .collect();
            let tall = density.row();
            let (tabs, lines) = tab_rows(&wants, inner.available_width(), tall);
            let (strip, _) = inner.allocate_exact_size(
                vec2(inner.available_width(), tall * lines as f32),
                Sense::hover(),
            );
            painter.rect_filled(strip, egui::CornerRadius::ZERO, theme.pill);
            painter.hline(
                strip.x_range(),
                sue_wm::ui::snap_line(strip.bottom() - sue_wm::ui::hairline_width()),
                theme.hairline(),
            );
            for (group, name) in names.iter().enumerate() {
                let tab = tabs[group].translate(strip.min.to_vec2());
                let width = tab.width();
                let chosen = group == shown_group;
                let response = inner.interact(
                    tab,
                    super::panel_id(&inner, Id::unique(("sue-paint-sub-group", slot, group))),
                    Sense::click(),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Tab, true, chosen, name)
                });
                let fill = if chosen {
                    theme.panel
                } else if response.hovered() {
                    theme.fill_hover()
                } else {
                    Color32::TRANSPARENT
                };
                painter.rect_filled(sue_wm::ui::snap_rect(tab), egui::CornerRadius::ZERO, fill);
                let (font, ink) = if chosen {
                    (strong.clone(), theme.text)
                } else {
                    (theme.text_font(TextRole::Body), theme.text_muted())
                };
                let mut job =
                    egui::text::LayoutJob::simple_singleline(name.clone(), font.clone(), ink);
                job.wrap = egui::text::TextWrapping::truncate_at_width(width - pad * 2.0);
                let galley = painter.layout_job(job);
                painter.galley(
                    pos2(
                        sue_wm::ui::snap(tab.left() + pad),
                        sue_wm::ui::cap_centered_top(tab.center().y, font.size),
                    ),
                    galley,
                    ink,
                );
                sue_wm::ui::focus_ring(&inner, &response, 0.0, theme);
                // The name in full on hover only where the tab cut it.
                let response = if wants[group] > width + 0.5 {
                    response.on_hover_text(name)
                } else {
                    response
                };
                chips.push((group, tab));
                if response.clicked() && !chosen {
                    let first = entry.group_range(group).start;
                    subtool::pick(&mut self.toolbox, slot, first);
                }
                let items = [MenuItem::Action {
                    label: tr!("rename-sub-tool-group"),
                    command: "rename".to_owned(),
                    shortcut: String::new(),
                    note: String::new(),
                }];
                if sue_wm::ui::context_menu(&inner, &response, &items, &|_| ItemState::on(), theme)
                    .is_some()
                {
                    menu_on_group = Some(group);
                }
            }
        }
        if let Some(group) = menu_on_group {
            self.open_naming(NamingKind::RenameGroup { slot, group });
        }
        inner.add_space(theme.space(Space::P4));
        // The sub tools of the group shown.
        let range = entry.group_range(shown_group);
        let names: Vec<String> = entry.subs()[range.clone()]
            .iter()
            .map(sub_tool_label)
            .collect();
        // Sample strokes when the entry is a painting tool's, whichever
        // sub tool is picked (Fill's Lasso fill is a Figure sub tool).
        let paints = entry.kind.paints();
        let line = density.row();
        let mut rows: Vec<(usize, Rect)> = Vec::new();
        let mut action: Option<(String, usize)> = None;
        let mut add_row = None;
        let keys = subtool::keys(cx.rice());
        let steps = super::tool::step_keys(
            &self.command_keys("tool.previous_sub", cx.rice()),
            &self.command_keys("tool.next_sub", cx.rice()),
            &tr!("previous-and-next-sub-tool"),
        );
        // Solid bars: the list says when it holds more than shows. (They
        // are the area's own style, so it is set before the area.)
        inner.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        // The list scrolls to the chosen sub tool when the choice changes
        // (a key, a click on the canvas's launcher, another tool), once,
        // so it can still be scrolled away by hand.
        let followed = followed_sub_tool(slot, shown_group);
        let follow = inner.ctx().data(|data| data.get_temp::<usize>(followed)) != Some(picked);
        // A row holds the sub tool's sample stroke at its left (a painting
        // tool's) and its name after it, left aligned.
        // Fit a fourth pen if it costs only a few points per row.
        // Keep the sample large on taller displays.
        let four = (inner.available_height() - 3.0 * inner.spacing().item_spacing.y) / 4.0;
        // A finger swiping the preset list scrolls it. Dragging to
        // reorder stays with the docked desktop palette.
        let on_sheet = self.on_touch_sheet(ui);
        let tall = if on_sheet {
            Density::Touch.row()
        } else {
            four.floor()
                .clamp(Density::Compact.row(), Density::Regular.row())
        };
        let height = list_height(
            names.len(),
            tall,
            line,
            inner.spacing().item_spacing.y,
            inner.available_height(),
        );
        // In a narrow palette the samples make room for the longest name,
        // in steps: a palette being resized does not draw them all anew
        // at every point.
        let strong = theme.text_font(TextRole::BodyStrong);
        let longest = names
            .iter()
            .map(|name| {
                let words = inner.painter();
                let words = words.layout_no_wrap(name.clone(), strong.clone(), theme.text);
                words.size().x
            })
            .fold(0.0_f32, f32::max);
        let scroll = inner.spacing().scroll.allocated_width();
        let room = inner.available_width() - scroll - half_pad * 2.0 - pad;
        let step = SAMPLE_WIDTH / 8.0;
        let sample_width =
            (((room - longest) / step).floor() * step).clamp(SAMPLE_WIDTH / 2.0, SAMPLE_WIDTH);
        egui::ScrollArea::vertical()
            .id_salt(("sue-paint-subs", slot, shown_group))
            .auto_shrink([false, false])
            .max_height(height)
            .min_scrolled_height(0.0)
            .show(&mut inner, |ui| {
                for (offset, name) in names.iter().enumerate() {
                    let index = range.start + offset;
                    let sub = &entry.subs()[index];
                    let chosen = index == picked;
                    let (row, response) = ui.allocate_exact_size(
                        vec2(ui.available_width(), tall),
                        if on_sheet {
                            Sense::click()
                        } else {
                            Sense::click_and_drag()
                        },
                    );
                    rows.push((index, row));
                    if chosen && follow {
                        ui.scroll_to_rect(row, None);
                        ui.ctx().data_mut(|data| data.insert_temp(followed, picked));
                    }
                    let command = subtool::command_name(sub.tool, &sub.name);
                    let key = subtool::key_text(&keys, &command);
                    // Its name for assistive technology; the tooltip adds
                    // the keys that step through the list.
                    let named = match &key {
                        Some(key) => format!("{name} ({key})"),
                        None => name.clone(),
                    };
                    let tooltip = if sub.tool == crate::tools::Tool::Frame
                        && sub.name == "Frame Border Division"
                    {
                        format!("{named}\n{}{steps}", tr!("frame-border-division"))
                    } else {
                        format!("{named}{steps}")
                    };
                    let response = response.on_hover_text(tooltip);
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::ListItem, true, chosen, &named)
                    });
                    let radius = 0.0;
                    let fill = if chosen {
                        theme.fill_selected()
                    } else if response.hovered() {
                        theme.fill_hover()
                    } else {
                        Color32::TRANSPARENT
                    };
                    ui.painter()
                        .rect_filled(sue_wm::ui::snap_rect(row), radius, fill);
                    let muted = if fill == Color32::TRANSPARENT {
                        theme.text_muted()
                    } else {
                        theme.text_muted_on(fill)
                    };
                    // The key that picks it, at the row's end.
                    let mut end = row.right() - half_pad;
                    if let Some(key) = &key {
                        let shown = ui.painter().text(
                            pos2(end, row.center().y),
                            Align2::RIGHT_CENTER,
                            key,
                            theme.text_font(TextRole::Caption),
                            muted,
                        );
                        end = shown.left() - half_pad;
                    }
                    let mut name_left = row.left() + half_pad;
                    if paints {
                        // Drawn at the display's own pixels, so the
                        // stroke is as sharp at 2.0 scale as at 1.0.
                        let scale = ui.ctx().pixels_per_point();
                        let points = vec2(sample_width, tall - half_pad - half_pad);
                        let size = [
                            ((points.x * scale).round() as u32).clamp(40, 1800),
                            ((points.y * scale).round() as u32).max(8),
                        ];
                        if let Some((texture, colored)) =
                            self.stroke_samples
                                .texture(cx, sub, size, scale, sample::Preview::List)
                        {
                            ui.painter().image(
                                texture,
                                sue_wm::ui::snap_rect(Rect::from_min_size(
                                    row.min + vec2(half_pad, half_pad),
                                    points,
                                )),
                                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                                if colored {
                                    crate::panels::run_button::UNTINTED
                                } else if chosen {
                                    theme.text
                                } else {
                                    muted
                                },
                            );
                        }
                        name_left += sample_width + pad;
                    }
                    let font = if chosen {
                        theme.text_font(TextRole::BodyStrong)
                    } else {
                        theme.text_font(TextRole::Body)
                    };
                    let mut job = egui::text::LayoutJob::simple_singleline(
                        name.clone(),
                        font.clone(),
                        theme.text,
                    );
                    job.wrap =
                        egui::text::TextWrapping::truncate_at_width((end - name_left).max(0.0));
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(
                        pos2(
                            sue_wm::ui::snap(name_left),
                            sue_wm::ui::cap_centered_top(row.center().y, font.size),
                        ),
                        galley,
                        theme.text,
                    );
                    sue_wm::ui::focus_ring(ui, &response, radius, theme);
                    if response.clicked() {
                        subtool::pick(&mut self.toolbox, slot, index);
                        // Tool Property is a palette of its own beside
                        // this one; a phone's sheet goes to its tab.
                        if on_sheet {
                            self.tool_tab = 1;
                        }
                    }
                    if response.drag_started() {
                        egui::DragAndDrop::set_payload(ui.ctx(), ToolDrag::Sub { slot, index });
                    }
                    if let Some(picked) = sue_wm::ui::context_menu(
                        ui,
                        &response,
                        &sub_tool_menu(),
                        &|command| ItemState {
                            enabled: command != "delete" || entry.subs().len() > 1,
                            checked: None,
                        },
                        theme,
                    ) {
                        action = Some((picked, index));
                    }
                }
                // Every list ends with a row that adds sub tools.
                let label = tr!("add-sub-tool");
                let row = sue_wm::ui::list_row(("sue-paint-add-sub-tool", slot), &label)
                    .icon(Icon::Plus)
                    .show(ui, theme);
                if row
                    .response
                    .on_hover_text(tr!("brush-share-formats"))
                    .clicked()
                {
                    add_row = Some(());
                }
            });
        if add_row.is_some() {
            cx.request(ShellRequest::PickFile(
                sue_wm::FilePick::open(
                    Some(sue_wm::AppletId::new(crate::ID).expect("a valid id")),
                    "brush-import",
                    &tr!("add-sub-tool-from-file"),
                )
                .extensions(&["suebrush", "sut", "abr", "gbr", "gih", "png"]),
            ));
        }
        // A drag over the list: where it would land.
        if let (Some(drag), Some(pointer)) = (dragging, pointer)
            && area.contains(pointer)
        {
            let over_chip = chips.iter().find(|(_, rect)| rect.contains(pointer));
            match (drag, over_chip) {
                (ToolDrag::Sub { slot: from, index }, Some((group, rect))) => {
                    ui.painter().rect_stroke(
                        *rect,
                        theme.radius(Radius::Md),
                        theme.focus_stroke(),
                        egui::StrokeKind::Outside,
                    );
                    if released {
                        egui::DragAndDrop::clear_payload(ui.ctx());
                        self.toolbox.move_sub(from, index, slot, *group, usize::MAX);
                    }
                }
                (ToolDrag::Sub { slot: from, index }, None) if from == slot => {
                    if let Some(at) = landing(&rows, pointer) {
                        let y = rows.iter().find(|(found, _)| *found == at).map_or_else(
                            || rows.last().map_or(area.top(), |(_, rect)| rect.bottom()),
                            |(_, rect)| rect.top(),
                        );
                        ui.painter()
                            .hline(area.shrink(pad).x_range(), y, theme.focus_stroke());
                        if released {
                            egui::DragAndDrop::clear_payload(ui.ctx());
                            let place = if at > index { at - 1 } else { at };
                            let place = place.saturating_sub(range.start);
                            self.toolbox.move_sub(slot, index, slot, shown_group, place);
                        }
                    }
                }
                (ToolDrag::Slot(from), _) if from != slot => {
                    ui.painter().rect_stroke(
                        area,
                        theme.radius(Radius::Md),
                        theme.focus_stroke(),
                        egui::StrokeKind::Inside,
                    );
                    if released {
                        egui::DragAndDrop::clear_payload(ui.ctx());
                        self.toolbox.demote_slot(from, slot);
                    }
                }
                _ => {}
            }
        }
        if let Some((what, index)) = action {
            self.sub_tool_action(&what, slot, index);
        }
        // The buttons under the list, at its trailing edge, where Clip
        // Studio Paint has them.
        let bar = Rect::from_min_max(pos2(body.left(), body.bottom() - footer), body.max)
            .shrink2(egui::Vec2::X * pad);
        self.sub_tool_buttons(ui, bar, slot, cx.rice(), theme);
    }

    /// The Sub Tool palette's reset, duplicate and delete buttons, right
    /// aligned in `bar`.
    fn sub_tool_buttons(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        slot: usize,
        rice: &sue_rice::RiceSchema,
        theme: &Theme,
    ) {
        let mut bar_ui = child(ui, bar, "sub-tool-buttons");
        bar_ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let picked = self.toolbox.current_entry().picked();
            for (what, icon, label, enabled) in [
                (
                    "delete",
                    Icon::Delete,
                    tr!("delete-sub-tool"),
                    self.toolbox.current_entry().subs().len() > 1,
                ),
                (
                    "duplicate",
                    Icon::Duplicate,
                    tr!("duplicate-sub-tool"),
                    true,
                ),
                (
                    "reset",
                    Icon::Reset,
                    tr!("reset-to-initial-settings"),
                    self.can_reset_current() && !self.toolbox.current().locked,
                ),
            ] {
                let keys = self.command_keys(&format!("sub_tool.{what}"), rice);
                if sue_wm::ui::icon_button(("sue-paint-sub-tool-button", what), icon, &label)
                    .shortcut(&keys)
                    .enabled(enabled)
                    .quiet()
                    .show(ui, theme)
                    .clicked()
                {
                    self.sub_tool_action(what, slot, picked);
                }
            }
        });
    }

    /// Does what the Sub Tool palette's menu or its buttons asked of sub
    /// tool `index` of tool palette entry `slot`.
    fn sub_tool_action(&mut self, what: &str, slot: usize, index: usize) {
        let Some(entry) = self.toolbox.slots().get(slot) else {
            return;
        };
        let kind = entry.kind;
        match what {
            "duplicate" => self.open_naming(NamingKind::Duplicate { slot, index }),
            "rename" => self.open_naming(NamingKind::RenameSub { slot, index }),
            "group" => self.open_naming(NamingKind::NewGroup { slot, index }),
            "delete" => {
                subtool::pick(&mut self.toolbox, slot, index);
                self.toolbox.delete_sub(kind, index);
            }
            "reset" => {
                subtool::pick(&mut self.toolbox, slot, index);
                self.reset_current_sub();
            }
            "tool" => {
                if let Some(at) = self.toolbox.promote_sub(slot, index, slot + 1) {
                    self.toolbox.pick_slot(at);
                }
            }
            "detail" => {
                subtool::pick(&mut self.toolbox, slot, index);
                self.show_palette(crate::dock::Palette::SubToolDetail);
            }
            "find" => self.find_tool_setting(),
            _ => {}
        }
    }

    /// Tool Property: the sub tool's name with its lock, reset and Sub
    /// Tool Detail buttons, a sample stroke for the painting tools, then
    /// its settings.
    fn tool_property_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let tool = self.toolbox.tool();
        let pad = theme.space(Space::P8);
        // Leave three rows in sight (the pen's Vector magnet, Brush
        // Size and Opacity). A short palette trims its sample before
        // it crowds the settings out. The full sample is always in
        // Sub Tool Detail.
        let density = Density::of(ui);
        let settings = density.row() * 3.0 + density.gap() * 2.0;
        let full = density.icon_button() + STROKE_PREVIEW + settings + pad * 4.0;
        let gap = if tool.paints() && body.height() < full {
            density.gap()
        } else {
            pad
        };
        let mut inner = child(ui, body.shrink2(vec2(pad, gap)), "tool-panel");
        inner.spacing_mut().item_spacing.y = gap;
        // A gradient layer edited from Tool Property, or an open
        // transform, is named in the title, since the rows below are the
        // layer's or the transform's, not the sub tool's.
        let transforming = self.transform_title();
        let sub_name = match (&transforming, self.edited_gradient_layer(&cx.world.arena)) {
            (Some(name), _) => name.clone(),
            (None, Some(layer)) => self
                .layer_info(&cx.world.arena)
                .filter(|info| info.id == layer)
                .map_or_else(|| tr!("gradient"), |info| info.name),
            (None, None) => sub_tool_label(self.toolbox.current()),
        };
        if self.on_touch_sheet(ui) && transforming.is_none() {
            self.touch_tool_header(&mut inner, &sub_name, cx, theme);
        } else {
            inner.horizontal(|ui| {
                let side = Density::of(ui).icon_button();
                let buttons = if transforming.is_none() {
                    3. * (side + ui.spacing().item_spacing.x)
                } else {
                    0.
                };
                let room = (ui.available_width() - buttons).max(1.);
                ui.add_sized(
                    vec2(room, side),
                    egui::Label::new(
                        RichText::new(&sub_name)
                            .font(theme.text_font(TextRole::BodyStrong))
                            .color(theme.text),
                    )
                    .truncate(),
                );
                if transforming.is_some() {
                    return;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let detail = tr!("open-sub-tool-detail");
                    let keys = self.command_keys("sub_tool.detail", cx.rice());
                    if sue_wm::ui::icon_button("sue-paint-open-detail", Icon::Wrench, &detail)
                        .shortcut(&keys)
                        .quiet()
                        .show(ui, theme)
                        .clicked()
                    {
                        self.show_palette(crate::dock::Palette::SubToolDetail);
                    }
                    self.sub_tool_header_buttons(ui, cx.rice(), theme);
                });
            });
        }
        if self.toolbox.current().locked && transforming.is_none() {
            inner.label(
                RichText::new(tr!("sub-tool-settings-locked"))
                    .size(theme.text_size(TextRole::Caption))
                    .color(theme.text_muted()),
            );
        }
        if tool.paints() && transforming.is_none() {
            let high = (inner.available_height() - gap - settings).min(STROKE_PREVIEW);
            if high >= density.row() {
                self.stroke_preview_at(&mut inner, cx, theme, high);
            }
        }
        // Keep search and the way out of a filter within reach even
        // when a long list of face or body controls is scrolled.
        let three = tool == crate::tools::Tool::Operation
            && transforming.is_none()
            && self.layer().is_some_and(|layer| {
                crate::three::is_3d(&cx.world.arena, layer)
                    && !crate::three::world::is_world(&cx.world.arena, layer)
            });
        let reset_scroll = three && self.extras.figure_controls.toolbar(&mut inner, theme);
        // A brush scrolled down to its tip settings should not open Fill
        // halfway through its reference options. Remember each sub tool
        // separately. Transform settings have their own scroll position.
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt((
                "sue-paint-props",
                tool.id(),
                &self.toolbox.current().name,
                transforming.is_some(),
            ))
            .min_scrolled_height(0.0);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let command = scroll
            .show(&mut inner, |ui| {
                // Keep scrolling the panel over a closed list until the
                // artist focuses it or deliberately holds the modifier.
                sue_wm::ui::input::dropdown_wheel_on_focus(ui, |ui| {
                    self.tool_properties(ui, tool, cx, theme)
                })
            })
            .inner;
        if three {
            self.extras.figure_controls.save_if_changed(cx);
        }
        if let Some(command) = command {
            self.run(command, cx);
        }
        if let Some(action) = self.extras.world.pending.take() {
            self.world_action(cx, action);
        }
        if let Some(command) = self.pending_command.take() {
            self.run(command, cx);
        }
        // Effect lines from Tool Property, drawn again as one step.
        if let Some((layer, lines)) = self.pending_effect.take() {
            self.redraw_effect(cx, layer, &lines);
        }
        // Picked vector lines from Tool Property: shown now, kept when let
        // go.
        let held = inner.ctx().input(|input| input.pointer.any_down());
        self.line_changes(held, cx);
        // The Gradient tool's sets, and a gradient layer from Tool
        // Property: shown now, kept when let go.
        self.gradient_frame(held, cx);
        // A 3D layer's view from Tool Property: shown now, kept when let go.
        if let Some((layer, view)) = self.pending_view3d.take() {
            self.preview_view3d(cx, layer, &view);
        }
        // A figure's pose from Tool Property: shown now, kept when let go.
        if let Some((layer, pose)) = self.pending_pose.take() {
            self.preview_pose(cx, layer, &pose, None);
        }
        if std::mem::take(&mut self.pose_release)
            && let Some((layer, base, before)) = self.pose_before.take()
        {
            self.finish_pose(cx, layer, &base, before, None);
        }
        if let Some((layer, body)) = self.pending_body.take()
            && let Some(edit) =
                crate::figure::set_body(&cx.world.arena, layer, &body, &tr!("body-shape"))
        {
            Self::apply(cx, edit);
        }
        if std::mem::take(&mut self.view3d_release)
            && let Some((layer, base, before)) = self.view3d_before.take()
        {
            self.finish_view3d(cx, layer, base, before);
        }
    }

    /// `sub` as its sample in the Sub Tool list is drawn, `size` pixels
    /// at `scale` pixels to the point.
    fn list_sample(sub: &SubTool, size: [u32; 2], scale: f32) -> SubTool {
        let mut sub = sub.clone();
        // Thin pens stay thin and big brushes fit the row.
        let cap = size[1] as f32 * 0.4;
        sub.tip.size = (sub.tip.size * 0.7 * scale).clamp(scale.min(cap), cap);
        // An eraser's sample is drawn as ink, so it shows.
        sub.tip.eraser = false;
        sub
    }

    /// A sample stroke of `sub` over nothing, `size` pixels:
    /// across the whole width when `across` (Tool Property's), else
    /// across most of it (the Sub Tool list's).
    fn render_stroke(
        sub: &SubTool,
        [width, height]: [u32; 2],
        across: bool,
        inks: Option<[[u8; 3]; 2]>,
    ) -> Option<Vec<u8>> {
        let colored = inks.is_some();
        let (start, reach) = if colored {
            let margin = (sub.tip.size * 0.5 + 1.0).min(width as f32 * 0.4);
            (margin, 1.0 - 2.0 * margin / width as f32)
        } else if across {
            (width as f32 * 0.06, 0.88)
        } else {
            (10.0, 0.62)
        };
        let mut raster =
            sue_core::RasterTile2D::new(width, height, sue_core::PixelFormat::Rgba8).ok()?;
        let (center, swing) = if colored || crate::decoration::fine(sub.tip.shape) {
            (0.50, 0.045)
        } else {
            (0.42, 0.20)
        };
        let points: Vec<[f32; 2]> = (0..=48)
            .map(|step| {
                let t = step as f32 / 48.0;
                [
                    start + t * (width as f32 * reach),
                    height as f32 * (center - swing * (t * std::f32::consts::TAU * 0.8).sin()),
                ]
            })
            .collect();
        let inks = inks.unwrap_or([[255; 3]; 2]).map(crate::color::unit);
        sample_stroke(sub, inks, &points, &mut raster)?;
        // Ordinary tips use white ink and the theme's tint. Image brushes
        // keep their source colors and split loads show both swatches.
        // Premultiply the sample for the texture.
        // The brush engine may leave color in pixels it cleared
        // again (a watercolor edge does, a tile at a time); sent as they
        // were, those lit up as a comb of bars beside the stroke.
        let bytes = raster.bytes()?;
        Some(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| {
                    if colored && a > 0 {
                        Color32::from_rgba_unmultiplied(r, g, b, a).to_array()
                    } else {
                        [a; 4]
                    }
                })
                .collect(),
        )
    }

    /// A sample stroke drawn with the current brush: [`STROKE_PREVIEW`]
    /// high and the palette's width, in `text` on `void`.
    pub(crate) fn stroke_preview(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.stroke_preview_at(ui, cx, theme, STROKE_PREVIEW);
    }

    fn stroke_preview_at(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        high: f32,
    ) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
        let rect = sue_wm::ui::snap_rect(rect);
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, theme.void);
        let scale = ui.ctx().pixels_per_point();
        let size = [
            ((rect.width() * scale).round() as u32).clamp(40, 1800),
            ((rect.height() * scale).round() as u32).max(8),
        ];
        let preview = if self.transparent {
            sample::Preview::Transparent
        } else {
            let alternate = if self.sub_active { self.main } else { self.sub };
            sample::Preview::Ink([self.drawing_color(), alternate])
        };
        if let Some((texture, colored)) =
            self.stroke_samples
                .texture(cx, self.toolbox.current(), size, scale, preview)
        {
            ui.painter().image(
                texture,
                rect,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                if colored {
                    crate::panels::run_button::UNTINTED
                } else {
                    theme.text
                },
            );
        }
    }
}

/// Paints a sample stroke of `sub` in `inks` along `points` onto `raster`
/// with the brush engine, exactly as the canvas paints the sub tool (its
/// whole built-in brush: spray, pictures, paper, mixing), pressed lightly
/// at its ends and fully in its middle. `None` for a sub tool that does
/// not paint.
fn sample_stroke(
    sub: &SubTool,
    inks: [[f32; 3]; 2],
    points: &[[f32; 2]],
    raster: &mut sue_core::RasterTile2D,
) -> Option<()> {
    let mut brush = crate::canvas::engine::brush_of(sub, false, false)?;
    // A sample is drawn as laid, not steadied or flicked.
    brush.preset.input = sue_model::brush::InputSettings::default();
    brush.preset.erase = sub.tip.eraser;
    let mut line = crate::vector::figure_engine_line(points, sub.tip, inks, false);
    let engine = line.engine.as_mut()?;
    engine.brush_hash = brush.hash();
    engine.brush = Some(std::sync::Arc::new(brush));
    engine.device = sue_brush::input::Device::Pen;
    let count = engine.pen.len().max(2) - 1;
    let velocity = sub.tip.size_by.velocity || sub.tip.opacity_by.velocity;
    let mut elapsed = 0.0;
    for (index, part) in engine.pen.iter_mut().enumerate() {
        let t = index as f32 / count as f32;
        part.pressure = Some((t * std::f32::consts::PI).sin().max(0.05));
        if velocity && index > 0 {
            // Sweep through the velocity curve, slow on the left and
            // fast on the right, using the same packets as a real pen.
            let [a, b] = line.samples[index - 1].at;
            let [x, y] = line.samples[index].at;
            elapsed += (x - a).hypot(y - b) / (150.0 + 1850.0 * t);
            part.time = elapsed;
        }
    }
    line.paint_into(raster, false, None);
    Some(())
}

/// The Sub Tool palette's right-click menu: Clip Studio Paint's items,
/// each a word the palette acts on.
fn sub_tool_menu() -> Vec<MenuItem> {
    let item = |label: String, command: &str| MenuItem::Action {
        label,
        command: command.to_owned(),
        shortcut: String::new(),
        note: String::new(),
    };
    vec![
        item(tr!("duplicate-sub-tool-menu"), "duplicate"),
        item(tr!("rename-sub-tool"), "rename"),
        item(tr!("delete-sub-tool"), "delete"),
        item(tr!("reset-to-initial-settings"), "reset"),
        MenuItem::Separator,
        item(tr!("new-group-from-here"), "group"),
        item(tr!("make-into-a-tool"), "tool"),
        MenuItem::Separator,
        item(tr!("sub-tool-detail-menu"), "detail"),
        item(tr!("find-brush-settings-and-sub-tools-menu"), "find"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Tool, Toolbox};

    #[test]
    fn group_tabs_that_do_not_fit_go_on_in_a_row_below() {
        let (tabs, rows) = tab_rows(&[60.0, 80.0, 50.0], 200.0, 24.0);
        assert_eq!(rows, 1);
        assert_eq!(
            tabs[2],
            Rect::from_min_size(pos2(140.0, 0.0), vec2(50.0, 24.0))
        );
        let (tabs, rows) = tab_rows(&[60.0, 80.0, 70.0, 300.0], 200.0, 24.0);
        assert_eq!(rows, 3);
        assert_eq!(tabs[2].min, pos2(0.0, 24.0));
        // One wider than the bar has a row of its own and is cut.
        assert_eq!(
            tabs[3],
            Rect::from_min_size(pos2(0.0, 48.0), vec2(200.0, 24.0))
        );
    }

    /// The columns of a `width` wide sample between the first and the
    /// last inked one that hold no ink at all: a stroke drawn in one go
    /// has none.
    fn empty_columns(pixels: &[u8], width: usize) -> Vec<usize> {
        let inked: Vec<bool> = (0..width)
            .map(|x| pixels.chunks(width * 4).any(|row| row[x * 4 + 3] > 0))
            .collect();
        let first = inked.iter().position(|ink| *ink).unwrap_or(0);
        let last = inked.iter().rposition(|ink| *ink).unwrap_or(0);
        (first..=last).filter(|x| !inked[*x]).collect()
    }

    /// The first and the last column of a `width` wide sample with ink.
    fn span(pixels: &[u8], width: usize) -> (usize, usize) {
        let inked = |x: usize| pixels.chunks(width * 4).any(|row| row[x * 4 + 3] > 0);
        (
            (0..width).find(|x| inked(*x)).unwrap_or(0),
            (0..width).rfind(|x| inked(*x)).unwrap_or(0),
        )
    }

    /// The Sub Tool list's sample of every built-in sub tool that lays
    /// a line (pens, pencils, paint brushes, erasers and the airbrushes
    /// that do not spray drops) is one stroke from end to end at every
    /// size a row has: no column inside it is empty, and nothing shows
    /// beside it. The watercolor brushes came out as a comb of bars:
    /// the color the engine left in pixels it had cleared again.
    #[test]
    fn every_line_sample_in_the_list_is_one_stroke() {
        let toolbox = Toolbox::default();
        let mut failures = Vec::new();
        for tool in [
            Tool::Pen,
            Tool::Pencil,
            Tool::Brush,
            Tool::Airbrush,
            Tool::Decoration,
            Tool::Eraser,
        ] {
            for sub in toolbox.subs(tool) {
                // Sprays and dots are dots by nature.
                let dots = tool == Tool::Decoration
                    || [
                        "Spray",
                        "Droplet",
                        "Tone scraping",
                        "Running color",
                        "Pointillism",
                    ]
                    .iter()
                    .any(|name| sub.name.contains(name));
                for (size, scale) in [
                    ([120_u32, 20_u32], 1.0_f32),
                    ([137, 22], 1.0),
                    ([164, 24], 1.0),
                    ([205, 28], 1.25),
                    ([274, 44], 2.0),
                    ([40, 8], 1.0),
                ] {
                    let sample = SuePaint::list_sample(sub, size, scale);
                    let pixels =
                        SuePaint::render_stroke(&sample, size, false, None).expect("a sample");
                    // Nothing shows where the stroke is not: no color
                    // without cover.
                    assert!(
                        pixels.chunks(4).all(|pixel| pixel[..3] == [pixel[3]; 3]),
                        "{} at {size:?}: white by its cover alone",
                        sub.name
                    );
                    if dots {
                        continue;
                    }
                    // A grainy pencil's faint ends may skip a pixel of
                    // paper; its body may not.
                    let all = empty_columns(&pixels, size[0] as usize);
                    let (first, last) = span(&pixels, size[0] as usize);
                    let ends = (last - first) / 8;
                    let empty: Vec<usize> = all
                        .into_iter()
                        .filter(|x| *x > first + ends && *x < last - ends)
                        .collect();
                    if !empty.is_empty() {
                        failures.push(format!(
                            "{} at {size:?}: {} empty columns",
                            sub.name,
                            empty.len()
                        ));
                        if let Ok(dir) = std::env::var("SUE_SUB_FAILURES") {
                            let name = format!("{}-{}x{}.png", sub.name, size[0], size[1]);
                            let png = sue_io::encode_png_rgba(size[0], size[1], &pixels).unwrap();
                            std::fs::write(std::path::Path::new(&dir).join(name), png).unwrap();
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// Every built-in brush sub tool's sample stroke paints, with the
    /// brush engine and the sub tool's whole built-in brush: a sub tool
    /// whose brush has paint behaviours (spray, pictures, paper) shows
    /// them, so two such sub tools of one tip size show apart.
    #[test]
    fn every_brush_sample_paints_with_its_own_brush() {
        let toolbox = Toolbox::default();
        let mut seen = std::collections::HashSet::new();
        for tool in [
            Tool::Pen,
            Tool::Pencil,
            Tool::Brush,
            Tool::Airbrush,
            Tool::Decoration,
            Tool::Eraser,
        ] {
            for sub in toolbox.subs(tool) {
                let mut sub = sub.clone();
                sub.tip.eraser = false;
                let pixels =
                    SuePaint::render_stroke(&sub, [160, 40], false, None).expect("a sample");
                let inked = pixels.chunks(4).filter(|pixel| pixel[3] > 0).count();
                assert!(inked > 40, "{}: the sample shows ({inked})", sub.name);
                seen.insert(pixels);
            }
        }
        assert!(seen.len() > 40, "the samples differ: {}", seen.len());
    }

    /// Writes every brush sub tool's sample (as the Sub Tool list tints
    /// it on a dark and a light theme, and the current brush's preview)
    /// to the PNG `SUE_SUB_SAMPLES` names, for a person to look at.
    #[test]
    #[ignore = "writes the Sub Tool samples for a person to look at"]
    fn sub_tool_samples_sheet() {
        let Ok(path) = std::env::var("SUE_SUB_SAMPLES") else {
            return;
        };
        let toolbox = Toolbox::default();
        let cell = [240_u32, 34_u32];
        let width = cell[0] * 2;
        let mut rows: Vec<Vec<u8>> = Vec::new();
        for tool in [
            Tool::Pen,
            Tool::Pencil,
            Tool::Brush,
            Tool::Airbrush,
            Tool::Decoration,
            Tool::Eraser,
        ] {
            for sub in toolbox.subs(tool) {
                let mut sample = sub.clone();
                sample.tip.size = (sample.tip.size * 0.7).clamp(1.0, cell[1] as f32 * 0.4);
                sample.tip.eraser = false;
                let white = SuePaint::render_stroke(&sample, cell, false, None).unwrap();
                for y in 0..cell[1] as usize {
                    let mut row = Vec::with_capacity(width as usize * 4);
                    for (ground, ink) in [
                        ([24_u8, 24, 26], [230_u8, 230, 230]),
                        ([246, 244, 238], [40, 40, 44]),
                    ] {
                        for x in 0..cell[0] as usize {
                            let a = if y < cell[1] as usize {
                                f32::from(white[(y * cell[0] as usize + x) * 4 + 3]) / 255.0
                            } else {
                                0.0
                            };
                            for c in 0..3 {
                                let v = f32::from(ink[c]) * a + f32::from(ground[c]) * (1.0 - a);
                                row.push(v.round() as u8);
                            }
                            row.push(255);
                        }
                    }
                    rows.push(row);
                }
            }
        }
        let bytes: Vec<u8> = rows.concat();
        let png = sue_io::encode_png_rgba(width, rows.len() as u32, &bytes).unwrap();
        std::fs::write(path, png).unwrap();
    }
}

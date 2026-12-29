//! The content beside the launcher rail. The cover is also a project
//! that opens through the studio's normal template mechanism.

mod home;

use super::*;
use crate::ui::{Radius, button, focus_ring, search_field};
use crate::{AppletId, AppletRole, FileTemplate, StartSample};
use egui::{Color32, Sense, StrokeKind, WidgetInfo};

struct Studio {
    applet: AppletId,
    current: Option<String>,
    sample: Option<StartSample>,
    templates: Vec<FileTemplate>,
}

impl Studio {
    fn main(io: &ShellIo<'_>) -> Option<Self> {
        let applet = io.applets.with_role(AppletRole::Studio).next()?.id.clone();
        let paint = io.applets.get(&applet)?;
        let current = paint
            .focus()
            .and_then(|id| io.world.arena.get_by_id(id).ok())
            .map(|entity| entity.name().to_owned());
        let _lang = sue_lang::scope(&crate::applet_language(&io.world.rice, &applet));
        let templates = paint
            .templates()
            .into_iter()
            .filter(|item| item.canvas.is_some())
            .collect();
        Some(Self {
            applet,
            current,
            sample: paint.start_sample(),
            templates,
        })
    }

    fn open(&self, io: &mut ShellIo<'_>, key: &str) {
        io.requests.push(ShellRequest::Create {
            applet: self.applet.clone(),
            key: key.to_owned(),
        });
    }
}

pub(super) fn line(ui: &Ui, rect: Rect, text: &str, role: TextRole, ink: Color32, theme: &Theme) {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), theme.text_font(role), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(0.));
    let label = ui.painter().layout_job(job);
    let at = pos2(
        rect.left().round(),
        cap_centered_top(rect.center().y, theme.text_size(role)),
    );
    ui.painter().galley(at, label, ink);
}

/// The illustration is full height and anchored on the right. Crop the
/// sky and foreground by equal amounts, keeping the boat in the frame.
fn backdrop(
    ui: &Ui,
    area: Rect,
    texture: Option<(egui::TextureId, [u32; 2])>,
    fade_from: Option<f32>,
    theme: &Theme,
) {
    let ground = theme.surface(1);
    let corners = theme.corner(Radius::Lg);
    let painter = ui.painter();
    painter.rect_filled(area, corners, ground);
    let Some((id, [w, h])) = texture else { return };
    let aspect = w as f32 / (h as f32).max(1.);
    // The desktop title sits on a solid margin. The touch caption is
    // on the image itself, so let the scene reach both edges in landscape.
    let width = if Density::of(ui) == Density::Touch {
        area.width()
    } else {
        area.width().min(area.height() * aspect * 1.41)
    };
    let image = Rect::from_min_max(pos2(area.right() - width, area.top()), area.max);
    let ratio = width / (area.height() * aspect).max(1.);
    let span = vec2(ratio.min(1.), (1. / ratio).min(1.));
    let origin = pos2(0.68 * (1. - span.x), 0.52 * (1. - span.y));
    egui::Image::new((id, image.size()))
        .uv(Rect::from_min_size(origin, span))
        .corner_radius(corners)
        .paint_at(ui, image);
    if let Some(edge) = fade_from {
        let mut fade = egui::Mesh::default();
        // Keep the theme's solid ground under the title, then fade it
        // out before the light on the sail.
        let left = edge.max(image.left());
        let right = left + (image.right() - left) * 0.32;
        for (x, paint) in [
            (image.left(), ground),
            (left, ground),
            (right, Color32::TRANSPARENT),
        ] {
            fade.colored_vertex(pos2(x, image.top()), paint);
            fade.colored_vertex(pos2(x, image.bottom()), paint);
        }
        fade.indices.extend([0, 1, 2, 1, 2, 3, 2, 3, 4, 3, 4, 5]);
        painter.add(fade);
    }
}

impl Shell {
    /// Never start a second drawing on a round trip through START.
    pub(super) fn first_drawing(io: &mut ShellIo<'_>) -> bool {
        if let Some(studio) = Studio::main(io)
            && studio.current.is_none()
            && let Some(choice) = studio.templates.iter().find(|item| item.touch_default)
        {
            studio.open(io, &choice.key);
            return true;
        }
        false
    }

    /// Template keys and hit rectangles on the last visible launch page.
    #[must_use]
    pub fn start_templates(&self) -> &[(String, Rect)] {
        &self.hub.quick
    }

    /// The list/grid view switch on the last frame, when visible.
    #[must_use]
    pub fn start_view_button(&self) -> Option<Rect> {
        self.hub.view_rect
    }

    /// The recent-project filter when it is visible.
    #[must_use]
    pub fn start_search(&self) -> Option<Rect> {
        self.hub.search_rect
    }

    fn start_cover(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        studio: &Studio,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) {
        let Some(sample) = &studio.sample else { return };
        if self.hub.cover.is_none() {
            self.hub.cover = (sample.preview)();
        }
        let texture = self.hub.cover.as_ref().and_then(|cover| {
            io.textures
                .texture(
                    texture_key(sample.key),
                    1,
                    cover.size,
                    4,
                    &cover.pixels,
                    false,
                )
                .map(|id| (id, cover.size))
        });
        if Density::of(ui) == Density::Touch {
            backdrop(ui, area, texture, None, theme);
            self.touch_sample(ui, area, studio, io, theme);
            return;
        }
        let narrow = area.width() < 440.;
        let mut image = area;
        if narrow {
            image.max.y -= 54.;
        }
        let action = tr!("start-open-example");
        let density = Density::of(ui);
        let button = button("open-start-sample", &action);
        let button = if narrow || density == Density::Touch {
            button
        } else {
            button.icon(Icon::Picture)
        };
        let mut size = button.size(ui.painter(), theme, density);
        size.y = Density::Touch.control_height();
        size.x = size.x.max(size.y * 3.);
        let open = if narrow {
            backdrop(ui, image, texture, None, theme);
            let row = Rect::from_min_max(pos2(area.left(), image.bottom() + 7.), area.max);
            let width = size.x.min(area.width());
            let x = if row.width() > width * 2. {
                let label = Rect::from_min_max(
                    row.min,
                    pos2(row.right() - width - theme.space(Space::P8), row.bottom()),
                );
                line(ui, label, &sample.title, TextRole::Title, theme.text, theme);
                row.right() - width
            } else {
                row.left()
            };
            Rect::from_min_max(pos2(x, row.top()), row.max)
        } else {
            let x = area.left()
                + theme.space(if area.width() > 660. {
                    Space::P32
                } else {
                    Space::P16
                });
            let mid = area.center().y;
            let (role, ems) = if area.width() > 620. {
                (TextRole::Display, 10.)
            } else {
                (TextRole::Heading, 9.)
            };
            let width = theme.text_size(role) * ems;
            size.x = size.x.min(width);
            backdrop(ui, image, texture, Some(x + width), theme);
            let label = |offset, role| {
                let height = theme.line_height(role);
                Rect::from_min_size(pos2(x, mid + offset - height / 2.), vec2(width, height))
            };
            if area.height() >= 155. {
                line(
                    ui,
                    label(-46., TextRole::BodyStrong),
                    &tr!("start-sample-caption"),
                    TextRole::BodyStrong,
                    theme.text_muted_on(theme.surface(1)),
                    theme,
                );
            }
            line(
                ui,
                label(if area.height() >= 155. { -14. } else { -22. }, role),
                &sample.title,
                role,
                theme.text,
                theme,
            );
            Rect::from_min_size(
                pos2(x, mid + if area.height() >= 155. { 21. } else { 2. }),
                size,
            )
        };
        let response = button.show_at(ui, open, theme);
        self.hub.quick.push((sample.key.into(), open));
        if response.clicked() {
            studio.open(io, sample.key);
        }
    }

    /// Recent work and the quick canvas choices share the same column.
    /// With work to resume, it comes first. With an empty history, the
    /// canvas choices follow the example immediately.
    #[allow(clippy::too_many_arguments, reason = "a page and its actions")]
    pub(super) fn start_page(
        &mut self,
        ui: &mut Ui,
        plan: &Plan,
        recents: &[Recent],
        io: &mut ShellIo<'_>,
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        walk: &mut Vec<egui::Response>,
    ) {
        let projects = Density::of(ui) == Density::Touch;
        let studio = Studio::main(io);
        let top = ui.cursor().top();
        let w = plan.width;
        if w < 24. {
            return;
        }
        let rows = recents.len().div_ceil(plan.columns);
        let narrow = w < 440.;
        let short = plan.scroll.height() < 430.;
        let recent = !recents.is_empty()
            || !self.hub.search.is_empty()
            || self.hub.library.favorites
            || self.hub.library.tags
            || io.work.favorite_paths().next().is_some();
        let space = if narrow || short { 14. } else { 26. };
        let pad = if narrow || short { 12. } else { 28. };
        let mut y = top + pad;
        let hit = if projects {
            52.
        } else {
            Density::Touch.control_height()
        };
        let row = |at, h| Rect::from_min_size(pos2(plan.left, at), vec2(w, h));
        if plan.icons_only {
            Self::wordmark(ui, row(y, 34.), theme, io);
            y += 46.;
        }
        if projects {
            if let Some(name) = studio.as_ref().and_then(|studio| studio.current.as_deref())
                && !self.hub.library.favorites
                && self.hub.search.is_empty()
                && !self.hub.library.tags
            {
                let resume = row(y, 76.);
                home::resume(ui, resume, name, theme, acts);
                y = resume.bottom() + 12.;
            }
        } else if let Some(studio) = &studio {
            if let Some(name) = &studio.current {
                let strip = row(y, hit);
                let label = tr!("start-return");
                let back_button = button("start-return", &label)
                    .icon(Icon::ToolPen)
                    .hint(name);
                let shift = if w >= 360. {
                    back_button
                        .size(ui.painter(), theme, Density::of(ui))
                        .x
                        .min(w / 2.)
                } else {
                    w
                };
                let back = Rect::from_min_size(strip.min, vec2(shift, strip.height()));
                let reply = back_button.show_at(ui, back, theme);
                if reply.clicked() {
                    acts.push(HubRow::Button(StartButton::Draw));
                }
                if w >= 360. {
                    let title = Rect::from_min_max(pos2(back.right() + 14., y), strip.max);
                    line(ui, title, name, TextRole::Title, theme.text, theme);
                }
                y = strip.bottom() + theme.space(Space::P12);
            }
            if studio.sample.is_some() && !recent {
                let height = if narrow {
                    (w * 0.45).clamp(96., 180.) + 54.
                } else if short {
                    124.
                } else {
                    (w * 0.25).clamp(170., 285.)
                };
                self.start_cover(ui, row(y, height), studio, io, theme);
                y += height + space;
            }
            if !recent {
                y = self.start_canvases(ui, row(y, 0.), studio, io, theme) + space;
            }
        }
        let head_h = if projects {
            50.
        } else {
            Density::of(ui).control_height().max(36.)
        };
        let mut head = row(y, head_h);
        if recent {
            let stacked = w < 620.;
            let right = head.right();
            if stacked {
                head.max.x -= head_h * 2. + 8.;
                y += head_h + 6.;
            } else {
                head.max.x -= w.min(820.) * 0.5;
            }
            let mut field = if stacked {
                row(y, head_h)
            } else {
                Rect::from_min_max(pos2(head.right() + 8., y), pos2(right, y + head_h))
            };
            let icons_x = if stacked {
                right - head_h * 2.
            } else {
                field.left()
            };
            let star = Rect::from_min_size(pos2(icons_x, head.top()), Vec2::splat(head_h));
            let tag = star.translate(Vec2::X * star.width());
            if !stacked {
                field.min.x = tag.right() + 8.;
            }
            let lib = &mut self.hub.library;
            let show = if lib.favorites {
                tr!("start-recents")
            } else {
                tr!("hub-favorites")
            };
            if crate::ui::icon_button("starred-projects", Icon::Star, &show)
                .selected(lib.favorites)
                .show_at(ui, star, theme)
                .clicked()
            {
                lib.favorites = !lib.favorites;
                lib.extra = 0;
                ui.ctx().request_repaint();
            }
            lib.favorite_rect = Some(star);
            if crate::ui::icon_button("start-tags", Icon::Tag, &tr!("start-label-filter"))
                .selected(lib.tags)
                .show_at(ui, tag, theme)
                .clicked()
            {
                lib.tags = !lib.tags;
                if !lib.tags {
                    lib.label = None;
                }
                lib.extra = 0;
                ui.ctx().request_repaint();
            }
            lib.tags_rect = Some(tag);
            let toggle = Rect::from_min_size(
                pos2(field.right() - head_h, field.top()),
                Vec2::splat(head_h),
            );
            let (icon, label) = if plan.list {
                (Icon::ViewGrid, tr!("start-as-grid"))
            } else {
                (Icon::ViewList, tr!("start-as-list"))
            };
            if crate::ui::icon_button("start-view", icon, &label)
                .show_at(ui, toggle, theme)
                .clicked()
            {
                self.hub.list = Some(!plan.list);
                ui.ctx().request_repaint();
            }
            self.hub.view_rect = Some(toggle);
            field.max.x = (toggle.left() - 6.).max(field.left());
            let hint = if self.hub.library.favorites {
                tr!("start-find-starred")
            } else if field.width() < 215. {
                tr!("start-find-short")
            } else {
                tr!("start-find-labels")
            };
            let mut editor =
                ui.new_child(UiBuilder::new().max_rect(field).id_salt("start-find-area"));
            let find = search_field("start-find", &mut self.hub.search)
                .hint(&hint)
                .show_at(&mut editor, field, theme);
            self.hub.search_rect = Some(field);
            if find.changed() {
                self.hub.library.extra = 0;
                ui.ctx().request_repaint();
            }
            if ui.is_enabled()
                && self.window().is_none()
                && !self.palette_open()
                && !self.sue_menu_open()
                && self.recovery.is_none()
                && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F))
            {
                find.request_focus();
                find.scroll_to_me(None);
            }
            if find.lost_focus()
                && ui.input(|i| i.key_pressed(Key::Enter))
                && let Some(item) = recents.iter().find(|item| !item.gone)
            {
                acts.push(item.acts(false).0);
            }
            if find.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                self.hub.search.clear();
            }
        }
        let heading = if self.hub.library.favorites {
            tr!("hub-favorites")
        } else if head.width() < 158. {
            tr!("start-recent-short")
        } else {
            tr!("start-recents")
        };
        line(ui, head, &heading, TextRole::Heading, theme.text, theme);
        y += head_h + 12.;
        if self.hub.library.tags {
            self.hub
                .library
                .label_strip(ui, row(y, head_h), io.work, theme);
            y += head_h + 10.;
        }
        let grid_top = y;
        let gutter = if plan.list { 6. } else { GAP };
        if recents.is_empty() {
            if recent {
                let empty = if self.hub.library.favorites
                    && self.hub.search.is_empty()
                    && self.hub.library.label.is_none()
                {
                    tr!("start-star-empty")
                } else {
                    tr!("start-no-result")
                };
                line(
                    ui,
                    row(y, 40.),
                    &empty,
                    TextRole::Body,
                    theme.text_muted(),
                    theme,
                );
                y += 62.;
            } else if projects {
                let icon = Rect::from_center_size(
                    pos2(plan.left + w / 2., y + 52.),
                    Vec2::splat(Density::Touch.control_height() + Density::Touch.icon()),
                );
                crate::icons::paint(ui.painter(), icon, Icon::Projects, theme.text_muted());
                let hint = tr!("start-first-hint");
                let text = ui.painter().layout(
                    hint,
                    theme.text_font(TextRole::Title),
                    theme.text_muted(),
                    w,
                );
                let at = pos2(plan.left + (w - text.size().x) / 2., icon.bottom() + 16.);
                let top = at.y + text.size().y + 26.;
                ui.painter().galley(at, text, theme.text_muted());
                let width = w.min(218.);
                let file = Rect::from_min_size(
                    pos2(plan.left + (w - width) / 2., top),
                    vec2(width, hit + theme.space(Space::P4)),
                );
                if home::open_file(ui, file, theme).clicked() {
                    acts.push(HubRow::Button(StartButton::Open));
                }
                y = file.bottom() + 16.;
            } else {
                let room = !narrow && w >= 510.;
                let inset = theme.space(if room { Space::P16 } else { Space::P8 });
                let strip = row(y, hit + inset * 2.);
                let paper = theme.surface(1);
                let corners = theme.corner(Radius::Lg);
                ui.painter().rect_filled(strip, corners, paper);
                ui.painter()
                    .rect_stroke(strip, corners, theme.hairline(), StrokeKind::Inside);
                let content = strip.shrink(inset);
                let caption = tr!("start-browse");
                let browse = button("start-browse", &caption).icon(Icon::FileOpen);
                let mut open = content;
                if room {
                    let width = browse
                        .size(ui.painter(), theme, Density::of(ui))
                        .x
                        .max(hit * 3.)
                        .min(content.width() * 0.5);
                    open.min.x = content.right() - width;
                    let side = Density::Touch.icon();
                    let icon = Rect::from_center_size(
                        content.left_center() + Vec2::X * (side / 2.),
                        Vec2::splat(side),
                    );
                    crate::icons::paint(ui.painter(), icon, Icon::FileOpen, theme.text_muted());
                    let text = Rect::from_min_max(
                        pos2(icon.right() + theme.space(Space::P24), content.top()),
                        pos2(open.left() - inset, content.bottom()),
                    );
                    let offset = Vec2::Y * (text.height() / 4.);
                    line(
                        ui,
                        text.translate(-offset),
                        &tr!("start-drop-title"),
                        TextRole::Title,
                        theme.text,
                        theme,
                    );
                    line(
                        ui,
                        text.translate(offset),
                        &tr!("start-first-hint"),
                        TextRole::Body,
                        theme.text_muted(),
                        theme,
                    );
                }
                if browse.show_at(ui, open, theme).clicked() {
                    acts.push(HubRow::Button(StartButton::Open));
                }
                y = strip.bottom();
            }
        }
        for (index, item) in recents.iter().enumerate() {
            let (r, c) = (index / plan.columns, index % plan.columns);
            let at = pos2(
                plan.left + c as f32 * (plan.card.x + GAP),
                grid_top + r as f32 * (plan.card.y + gutter),
            );
            let rect = Rect::from_min_size(at, plan.card);
            let mut cell = ui.new_child(UiBuilder::new().max_rect(rect));
            self.start_card(&mut cell, item, io, theme, acts, walk);
        }
        if rows > 0 {
            y = grid_top + rows as f32 * (plan.card.y + gutter) - gutter;
        }
        if self.hub.library.remaining > 0 {
            let rect = row(y + theme.space(Space::P12), hit);
            let count = self.hub.library.remaining.min(RECENT);
            let label = tr!("start-show-more", count = count);
            if button("show-more-projects", &label)
                .show_at(ui, rect, theme)
                .clicked()
            {
                self.hub.library.extra = self.hub.library.extra.saturating_add(RECENT);
                ui.ctx().request_repaint();
            }
            self.hub.library.more_rect = Some(rect);
            y = rect.bottom();
        }
        if projects {
            ui.set_min_height(y - top + pad.max(self.toasts.covered()));
            return;
        }
        if recent && let Some(studio) = &studio {
            y = self.start_canvases(ui, row(y + space, 0.), studio, io, theme);
            if studio.sample.is_some() {
                let height = if narrow {
                    (w * 0.45).clamp(96., 180.) + 54.
                } else {
                    (w * 0.18).clamp(132., 192.)
                };
                self.start_cover(ui, row(y + space, height), studio, io, theme);
                y += height + space;
            }
        }
        let pref = row(y + space, hit);
        let _ = self.start_preference(ui, pref, io, theme);
        ui.set_min_height(pref.bottom() - top + pad.max(self.toasts.covered()));
    }

    fn start_preference(
        &mut self,
        ui: &Ui,
        rect: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) -> egui::Response {
        let checked = !crate::opens_in_workspace(&io.world.rice);
        let label = tr!("start-startup");
        let target = Rect::from_min_size(rect.min, vec2(rect.width().min(242.), rect.height()));
        let check = crate::ui::checkbox("show-start", &label, checked)
            .show_at(ui, target, theme)
            .on_hover_text(tr!("start-startup-help"));
        if check.clicked() {
            let value = if checked { "workspace" } else { "start" };
            let txn = sue_rice::SetRiceValue::new(
                crate::OPEN_AT_LAUNCH_KEY,
                sue_rice::RiceValue::Text(value.into()),
            );
            io.typing.flush(io.history);
            if let Err(error) = io.apply_sue(crate::RiceEdit(txn)) {
                self.notify(tr!("start-save-failed", error = error), true);
            }
            self.touch();
        }
        check
    }

    fn start_canvases(
        &mut self,
        ui: &mut Ui,
        head: Rect,
        studio: &Studio,
        io: &mut ShellIo<'_>,
        theme: &Theme,
    ) -> f32 {
        let choices = &studio.templates;
        if choices.is_empty() {
            return head.top();
        }
        let width = head.width();
        // Size each row for the actual translated dimensions. A third
        // narrow card can otherwise hide half the height on a phone.
        let pad = theme.card_padding();
        let inset = theme.space(Space::P8);
        let mobile = Density::of(ui) == Density::Touch;
        let caption_role = if mobile {
            TextRole::Body
        } else {
            TextRole::Caption
        };
        let name_role = if mobile {
            TextRole::Title
        } else {
            TextRole::BodyStrong
        };
        let caption = theme.text_font(caption_role);
        let title_font = theme.text_font(name_role);
        let mut text_width = 0_f32;
        let sizes: Vec<_> = choices
            .iter()
            .map(|choice| {
                let [w, h] = choice.canvas?;
                let detail = tr!(
                    "start-canvas-size",
                    width = w.to_string(),
                    height = h.to_string()
                );
                let measure = |label: String, font| {
                    ui.painter()
                        .layout_no_wrap(label, font, theme.text)
                        .size()
                        .x
                };
                text_width = text_width
                    .max(measure(detail.clone(), caption.clone()))
                    .max(measure(choice.label.clone(), title_font.clone()).min(208.));
                Some((w, h, detail))
            })
            .collect();
        let min_card = text_width.ceil() + pad + inset;
        // Leave room for an identifiable glyph. Two comfortable columns
        // read better on phones than three text-only presets.
        let card_width = if mobile {
            min_card.max(169.0_f32.min((width - 12.) * 0.5))
        } else {
            min_card
        };
        let (columns, rows, cell) = preset_grid(width, card_width, choices.len());
        let glyph_size = if mobile {
            (cell - min_card - pad).clamp(24., 32.)
        } else {
            Density::Touch.icon()
        };
        let icon = (mobile || cell >= 157.) && cell >= min_card + pad + glyph_size;
        let height = if mobile {
            if cell < 164. { 76. } else { 86. }
        } else if width < 440. {
            56.
        } else {
            68.
        };
        let mut top = head.top();
        let mut radius = theme.radius(Radius::Lg);
        if mobile {
            radius *= 2.;
        } else {
            let title =
                Rect::from_min_size(head.min, vec2(width, theme.line_height(TextRole::Heading)));
            line(
                ui,
                title,
                &tr!("start-quick-canvas"),
                TextRole::Heading,
                theme.text,
                theme,
            );
            top = title.bottom() + theme.space(Space::P12);
        }
        for (i, (choice, size)) in choices.iter().zip(sizes).enumerate() {
            let Some((w, h, detail)) = size else {
                continue;
            };
            let origin = pos2(
                head.left() + (i % columns) as f32 * (cell + 10.),
                top + (i / columns) as f32 * (height + 10.),
            );
            let area = Rect::from_min_size(origin, vec2(cell, height));
            let response = ui.interact(
                area,
                ui.make_persistent_id(("start-canvas", &choice.key)),
                Sense::click(),
            );
            let name = &choice.label;
            response.widget_info(|| {
                WidgetInfo::labeled(
                    egui::Role::Button,
                    ui.is_enabled(),
                    format!("{name}, {detail}"),
                )
            });
            self.hub.quick.push((choice.key.clone(), area));
            if ui.is_rect_visible(area) {
                let hover = response.hovered();
                let panel = if response.is_pointer_button_down_on() {
                    theme.active
                } else if hover {
                    theme.hover
                } else {
                    theme.surface(1)
                };
                let painter = ui.painter();
                painter.rect_filled(area, radius, panel);
                if hover {
                    painter.rect_stroke(area, radius, theme.hairline(), StrokeKind::Inside);
                }
                let key = theme.text_muted_on(panel);
                let col = if mobile
                    && icon
                    && let Some(symbol) = choice.icon
                {
                    let glyph = Rect::from_center_size(
                        area.left_center() + Vec2::X * (pad + glyph_size / 2.),
                        Vec2::splat(glyph_size),
                    );
                    crate::icons::paint(painter, glyph, symbol, theme.text);
                    glyph.right() + pad
                } else if icon {
                    let ratio = w.max(1) as f32 / h.max(1) as f32;
                    let side = Density::Touch.icon();
                    let glyph = vec2(
                        side * ratio.clamp(0.4, 1.),
                        side * ratio.recip().clamp(0.4, 1.),
                    );
                    let paper = Rect::from_center_size(
                        area.left_center() + Vec2::X * (pad + side / 2.),
                        glyph,
                    );
                    let corners = theme.corner(Radius::Xs);
                    painter.rect_filled(paper, corners, theme.surface(2));
                    painter.rect_stroke(
                        paper,
                        corners,
                        egui::Stroke::new(theme.icon_stroke(side), key),
                        StrokeKind::Inside,
                    );
                    area.left() + pad * 2. + side
                } else {
                    area.left() + pad
                };
                let line_height = theme.line_height(name_role) + theme.space(Space::P2);
                let text = |top| {
                    Rect::from_min_size(
                        pos2(col, top),
                        vec2((area.right() - col - inset).max(0.), line_height),
                    )
                };
                line(
                    ui,
                    text(area.center().y - line_height),
                    name,
                    name_role,
                    theme.text,
                    theme,
                );
                line(ui, text(area.center().y), &detail, caption_role, key, theme);
                focus_ring(ui, &response, radius, theme);
            }
            if response.clicked() {
                studio.open(io, &choice.key);
            }
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
            response.on_hover_text(format!("{name}\n{detail}"));
        }
        top + rows as f32 * (height + 10.) - 10.
    }
}

fn preset_grid(width: f32, min_card: f32, count: usize) -> (usize, usize, f32) {
    let stride = (min_card + 10.).max(if width < 440. { 116. } else { 164. });
    let columns = (((width + 10.) / stride).floor() as usize).clamp(1, count);
    // Prefer two even rows to leaving one preset on its own.
    let rows = count.div_ceil(columns);
    let columns = count.div_ceil(rows);
    let cell = (width - (columns - 1) as f32 * 10.) / columns as f32;
    (columns, rows, cell)
}

#[cfg(test)]
#[test]
fn start_preset_grid_reserves_room_for_the_canvas_dimensions() {
    for width in [258., 300., 341., 395., 425., 480., 632., 960.] {
        for label in [112., 126., 158., 204.] {
            let (cols, rows, cell) = preset_grid(width, label, 8);
            assert!(cell >= label && rows * cols >= 8);
            assert!(((cell + 10.) * cols as f32 - 10. - width).abs() < 0.01);
        }
    }
    assert_eq!(preset_grid(341., 122., 8).0, 2);
    assert_eq!(preset_grid(138., 186., 8).0, 1);
}

/// Full-width rows give small screens room to show multiple file names
/// without cropping thumbnails. Removal has a separate hit rectangle.
pub(super) struct ProjectRow {
    pub(super) main: egui::Response,
    pub(super) menu: egui::Response,
    pub(super) remove: egui::Response,
    pub(super) action: Option<Rect>,
}

pub(super) fn project_row(
    ui: &mut Ui,
    item: &Recent,
    thumb: Thumbnail,
    detail: &str,
    remove_label: &str,
    theme: &Theme,
) -> ProjectRow {
    let rect = ui.max_rect();
    let touch = Density::of(ui) == Density::Touch;
    let stacked = touch && rect.width() < 312.;
    let side = if touch {
        50.
    } else {
        Density::Touch.icon_button()
    };
    let button = Rect::from_center_size(
        rect.right_center() - Vec2::X * (side / 2. + theme.space(Space::P4))
            + Vec2::Y * if stacked { 27. } else { 0. },
        Vec2::splat(side),
    );
    let action = (item.kept.is_none() && (touch || rect.width() >= 205.)).then(|| {
        if stacked {
            button.translate(-Vec2::Y * 54.)
        } else {
            button.translate(-Vec2::X * side)
        }
    });
    let body = Rect::from_min_max(
        rect.min,
        pos2(action.unwrap_or(button).left(), rect.bottom()),
    );
    let id = ui.make_persistent_id(("start-list-item", &item.path));
    let main = ui.interact(
        body,
        id,
        if item.gone {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    main.widget_info(|| WidgetInfo::labeled(egui::Role::Button, !item.gone, &item.title));
    let main = main.on_hover_text(sue_platform::shown_path(&item.path));
    let menu = if item.gone {
        ui.interact(body, id.with("gone-menu"), Sense::click())
    } else {
        main.clone()
    };
    let fill = if !item.gone && main.hovered() {
        theme.hover
    } else {
        theme.surface(1)
    };
    let radius = theme.radius(Radius::Lg);
    ui.painter().rect_filled(rect, radius, fill);
    let muted = theme.text_muted_on(fill);
    let key = if item.gone { muted } else { theme.text };
    let content = rect.shrink(theme.space(Space::P8));
    let show = !touch || rect.width() >= 254.;
    let preview_side = if touch {
        content.height().min(64.)
    } else {
        content.height()
    };
    let preview = Rect::from_center_size(
        content.left_center() + Vec2::X * preview_side / 2.,
        Vec2::splat(preview_side),
    );
    if show {
        ui.painter()
            .rect_filled(preview, theme.corner(Radius::Md), theme.surface(0));
        if let Thumbnail::Picture(id, [w, h]) = thumb
            && w > 0
            && h > 0
        {
            let size = vec2(w as f32, h as f32);
            let fitted = size * (preview.width() / size.x.max(size.y)).min(1.);
            egui::Image::new((id, fitted))
                .paint_at(ui, Rect::from_center_size(preview.center(), fitted));
        } else {
            crate::icons::paint(
                ui.painter(),
                preview.shrink(theme.card_padding()),
                item.icon,
                muted,
            );
        }
    }
    let left = if show {
        preview.right() + theme.card_padding()
    } else {
        content.left() + 4.
    };
    let width = (body.right() - left - theme.space(Space::P4)).max(0.);
    let height = theme.line_height(TextRole::Title);
    let title = Rect::from_min_size(pos2(left, rect.center().y - height), vec2(width, height));
    line(ui, title, &item.title, TextRole::Title, key, theme);
    let info = title.translate(Vec2::Y * height);
    if width >= 480.
        && item.kept.is_none()
        && let Some(dir) = item.path.parent()
    {
        let detail_width = (width * 0.45).min(theme.text_size(TextRole::Caption) * 18.);
        let detail_area = Rect::from_min_size(info.min, vec2(detail_width, info.height()));
        let path_area = Rect::from_min_max(pos2(detail_area.right(), info.top()), info.max);
        line(ui, detail_area, detail, TextRole::Caption, muted, theme);
        line(
            ui,
            path_area,
            &sue_platform::shown_path(dir),
            TextRole::Caption,
            muted,
            theme,
        );
    } else {
        line(
            ui,
            info,
            detail,
            if touch {
                TextRole::Body
            } else {
                TextRole::Caption
            },
            muted,
            theme,
        );
    }
    focus_ring(ui, &main, radius, theme);
    let remove = crate::ui::icon_button(("forget", &item.path), Icon::Close, remove_label)
        .quiet()
        .show_at(ui, button, theme);
    ProjectRow {
        main,
        menu,
        remove,
        action,
    }
}

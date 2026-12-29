//! Pinned navigation inside the safe page. Keep the action routing shared
//! with the desktop launcher and with the studio's keyboard shortcuts.

use super::*;
use crate::fonts::{Weight, weight_family};
use crate::ui::{MIN_TEXT_SIZE, Radius, focus_ring, focus_visible};
use egui::{Response, Sense, WidgetInfo};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Tab {
    #[default]
    Home,
    Projects,
    More,
}

impl Tab {
    fn label(self) -> String {
        match self {
            Self::Home => tr!("hub-home"),
            Self::Projects => tr!("hub-projects"),
            Self::More => tr!("hub-upkeep"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Destination {
    Page(Tab),
    Action(StartButton),
}

struct Item {
    to: Destination,
    label: String,
    hint: String,
    icon: Icon,
}

impl Item {
    fn tab(tab: Tab, icon: Icon) -> Self {
        let label = tab.label();
        Self {
            to: Destination::Page(tab),
            hint: label.clone(),
            label,
            icon,
        }
    }

    fn command(cmd: &Side) -> Self {
        Self {
            to: Destination::Action(cmd.what),
            label: cmd.label.clone(),
            hint: cmd.hint.clone(),
            icon: if cmd.what == StartButton::Draw {
                Icon::Draw
            } else {
                cmd.icon
            },
        }
    }

    fn show(&self, ui: &mut Ui, hit: Rect, tab: Tab, theme: &Theme) -> Response {
        let response = ui.interact(
            hit,
            ui.make_persistent_id(("start-nav", self.to)),
            Sense::click(),
        );
        let selected = self.to == Destination::Page(tab);
        let draw = self.to == Destination::Action(StartButton::Draw);
        response.widget_info(|| match self.to {
            Destination::Page(_) => {
                WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &self.label)
            }
            Destination::Action(_) => {
                WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &self.label)
            }
        });
        let pressed = response.is_pointer_button_down_on();
        let p = ui.painter();
        let compact = hit.height() < 62.;
        // Leave a clear gap inside the keyboard ring, including on Draw
        // and on the current page's mark. Keep the entire hit box live.
        let inset = theme.space(Space::P4);
        let role = if hit.width() >= 78. {
            TextRole::Title
        } else {
            TextRole::BodyStrong
        };
        let size = if compact { 23. } else { 26. };
        let ink = if selected
            || draw
            || response.hovered()
            || (response.has_focus() && focus_visible(ui.ctx()))
        {
            theme.text
        } else {
            theme.text_muted_on(theme.panel)
        };
        let mut font = theme.text_font(role);
        if selected || draw {
            font.family = weight_family(Weight::SemiBold);
        }
        // Reserve the whole pen disc and a gap beside the label.
        let glyph = if compact && draw { 34. } else { size };
        let room = if compact {
            hit.width() - glyph - 20.
        } else {
            hit.width() - inset * 2.
        };
        let mut label = p.layout_no_wrap(self.label.clone(), font.clone(), ink);
        if label.size().x > room && room > 0. {
            font.size = (font.size * room / label.size().x)
                .floor()
                .max(MIN_TEXT_SIZE);
            label = p.layout_no_wrap(self.label.clone(), font.clone(), ink);
        }
        let show = label.size().x <= room;
        let inline = compact && show;
        let center = hit.center();
        let mid = if inline {
            center - Vec2::X * (label.size().x + 6.) / 2.
        } else if show {
            center - Vec2::Y * if draw { 12. } else { 10. }
        } else {
            center
        };
        let icon = Rect::from_center_size(mid, Vec2::splat(size));
        let radius = theme.radius(Radius::Lg) * 2.;
        if draw {
            let fill = if pressed { theme.silver() } else { theme.text };
            // The pen is a permanent action in either orientation. Reserve
            // the tab shape and the top marker for the current page.
            let disc = if compact {
                glyph * 0.5
            } else {
                (hit.width() * 0.5 - inset).clamp(0., 19.)
            };
            let face = Rect::from_center_size(mid, Vec2::splat(disc + disc));
            p.rect_filled(face, disc, fill);
        } else {
            if selected && !pressed {
                let size = hit.shrink(inset).size();
                let face = Rect::from_center_size(center, vec2(size.x.min(110.), size.y));
                p.rect_filled(face, radius, theme.fill_selected());
            }
            if pressed || (response.hovered() && !selected) {
                p.rect_filled(
                    hit.shrink(inset),
                    radius,
                    if pressed {
                        theme.fill_pressed()
                    } else {
                        theme.fill_hover()
                    },
                );
            }
            // The page mark stays visible as keyboard focus moves.
            if selected {
                let width = (hit.width() * 0.56).min(theme.space(Space::P48));
                let height = theme.space(Space::P4);
                let mark = Rect::from_center_size(
                    pos2(center.x, hit.top() + inset + height * 0.5),
                    vec2(width, height),
                );
                p.rect_filled(mark, theme.corner(Radius::Xs), ink);
            }
        }
        let style = if selected {
            crate::icons::IconStyle::Solid
        } else {
            crate::icons::IconStyle::Line
        };
        let icon_ink = if draw { theme.surface(0) } else { ink };
        crate::icons::paint_styled(p, icon, self.icon, style, icon_ink);
        if show {
            let center = if inline {
                pos2(mid.x + glyph * 0.5 + 6. + label.size().x * 0.5, center.y)
            } else {
                pos2(center.x, center.y + 17.)
            };
            let at = pos2(
                (center.x - label.size().x / 2.).round(),
                cap_centered_top(center.y, font.size),
            );
            p.galley(at, label, ink);
        }
        focus_ring(ui, &response, radius, theme);
        response.on_hover_text(&self.hint)
    }
}

impl Shell {
    pub(super) fn touch_plan(area: Rect, choice: Option<bool>) -> Plan {
        let height: f32 = if area.height() < 400. && area.width() >= 520. {
            56.
        } else {
            76.
        };
        let top = snap(area.bottom() - height.min(area.height().max(0.)));
        let bar = Rect::from_min_max(pos2(area.left(), top), area.max);
        let scroll = Rect::from_min_max(area.min, pos2(area.right(), top));
        let margin = match area.width() {
            n if n < 300. => 10.,
            n if n < 600. => 16.,
            _ => 24.,
        };
        let width = (area.width() - margin * 2.).clamp(0., COLUMN).floor();
        let left = snap(area.center().x - width / 2.);
        let list = choice.unwrap_or(width < 496. || scroll.height() < 380.);
        let (columns, card) = if list {
            let height = if width < 312. {
                Density::Touch.row() * 2. + Space::P24.pt()
            } else {
                Density::Touch.row() + Space::P32.pt() + Space::P4.pt()
            };
            (1, vec2(width, height))
        } else {
            let (columns, card) = grid(width);
            (columns, ThumbnailCard::size_for(card, true))
        };
        Plan {
            left,
            width,
            columns,
            card,
            list,
            scroll,
            bar,
            icons_only: false,
        }
    }

    pub(in crate::shell) fn start_notice_room(&self, page: Rect) -> Rect {
        if self.hub_open() && self.form_factor() != FormFactor::Desktop {
            Self::touch_plan(page, self.hub.list).scroll
        } else {
            page
        }
    }

    pub(super) fn start_navigation(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        make: &[Side],
        theme: &Theme,
        acts: &mut Vec<HubRow>,
        side: &mut Vec<(StartButton, Response)>,
    ) -> Vec<Response> {
        let p = ui.painter();
        p.rect_filled(bar, theme.corner(Radius::Sm), theme.surface(1));
        p.hline(bar.x_range(), bar.top() + 0.5, theme.hairline());
        let mut entries = Vec::with_capacity(5);
        if bar.width() >= 200. {
            entries.push(Item::tab(Tab::Home, Icon::Home));
        }
        entries.push(Item::tab(Tab::Projects, Icon::Projects));
        for cmd in make {
            if cmd.what == StartButton::Draw
                || (cmd.what == StartButton::Open && bar.width() >= 268.)
            {
                entries.push(Item::command(cmd));
            }
        }
        entries.push(Item::tab(Tab::More, Icon::More));
        let width = (bar.width() - 8.).clamp(0., 800.);
        let cell = width / entries.len() as f32;
        let mut nav = Vec::new();
        let mut next = self.hub.tab;
        for (index, item) in entries.iter().enumerate() {
            let x = bar.center().x - width / 2. + (index as f32 + 0.5) * cell;
            let hit = Rect::from_center_size(
                pos2(x, bar.center().y),
                vec2((cell - 2.).max(0.), (bar.height() - 2.).max(0.)),
            );
            let response = item.show(ui, hit, self.hub.tab, theme);
            match item.to {
                Destination::Action(what) => {
                    if response.clicked() {
                        acts.push(HubRow::Button(what));
                    }
                    side.push((what, response.clone()));
                }
                Destination::Page(tab) => {
                    if response.clicked() {
                        response.request_focus();
                        next = tab;
                    }
                }
            }
            nav.push(response);
        }
        if next != self.hub.tab {
            self.hub.tab = next;
            ui.ctx().request_repaint();
        }
        nav
    }

    pub(in crate::shell) fn start_touch_header(
        &mut self,
        ui: &mut Ui,
        space: Rect,
        io: &mut ShellIo<'_>,
        theme: &Theme,
        now: sue_platform::time::Instant,
    ) {
        if self.form_factor() == FormFactor::Desktop || space.width() < 50. {
            return;
        }
        let mut header = ui.new_child(UiBuilder::new().max_rect(space).id_salt("start-header"));
        header.set_clip_rect(space.intersect(ui.clip_rect()));
        if self.hub.library.editing() || self.sue_menu_open() {
            header.disable();
        }
        let tab = self.hub.tab;
        let mut title = space.shrink2(Vec2::X * theme.space(Space::P4));
        if tab != Tab::Home && self.page_rect().width() < 200. {
            let back = Rect::from_min_size(
                space.min,
                vec2(
                    Density::Touch.icon_button() + theme.space(Space::P4) + theme.space(Space::P2),
                    space.height(),
                ),
            );
            let response = crate::ui::icon_button("back-home", Icon::Home, &tr!("hub-home"))
                .quiet()
                .show_at(&header, back, theme);
            if response.clicked() {
                self.hub.tab = Tab::Home;
                ui.ctx().request_repaint();
            }
            title.min.x = back.right() + 4.;
        }
        if tab != Tab::More
            && title.width() >= 120.
            && io
                .applets
                .with_role(crate::AppletRole::Window)
                .next()
                .is_some()
        {
            let rect = Rect::from_min_max(pos2(space.right() - 56., space.top()), space.max);
            let response =
                crate::ui::icon_button("start-settings", Icon::Settings, &tr!("settings"))
                    .quiet()
                    .show_at(&header, rect, theme);
            self.hub.buttons.push((StartButton::Settings, rect));
            if response.clicked() {
                self.start_press(StartButton::Settings, io, now);
            }
            title.max.x = rect.left() - 4.;
        }
        let label = if tab == Tab::Home {
            format!("{} {}", tr!("start-title-sue"), tr!("start-title-start"))
        } else {
            tab.label()
        };
        let role = if title.width() < 118. {
            TextRole::Title
        } else {
            TextRole::Heading
        };
        welcome::line(&header, title, &label, role, theme.text, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::button::testkit::{Bench, key, rects, ring_around};
    use crate::ui::{FOCUS_RING_WIDTH, contrast};
    use egui::Color32;

    #[test]
    fn the_page_mark_and_draw_face_stay_clear_of_keyboard_focus() {
        for (to, icon, label) in [
            (Destination::Page(Tab::Projects), Icon::Projects, "Projects"),
            (Destination::Action(StartButton::Draw), Icon::Draw, "Draw"),
        ] {
            let item = Item {
                to,
                icon,
                label: label.into(),
                hint: label.into(),
            };
            let mut bench = Bench::new();
            let light = Theme {
                panel: Color32::from_gray(244),
                void: Color32::WHITE,
                text: Color32::from_gray(30),
                border_active: Color32::from_gray(60),
                ..bench.theme.clone()
            };
            for theme in [bench.theme.clone(), light] {
                // Five buttons on two phones, a tablet and a short landscape bar.
                for (width, height) in [(320., 76.), (398., 76.), (768., 76.), (520., 56.)] {
                    let hit = Rect::from_min_size(
                        pos2(20., 20.),
                        vec2((width - 8.) / 5. - 2., height - 2.),
                    );
                    let show = |ui: &mut Ui, _: &Theme| item.show(ui, hit, Tab::Projects, &theme);
                    let (first, _) = bench.frame(Density::Touch, Vec::new(), show);
                    if !first.has_focus() {
                        let _ = bench.frame(Density::Touch, vec![key(Key::Tab)], show);
                    }
                    let (_, output) = bench.frame(Density::Touch, Vec::new(), show);
                    assert!(ring_around(&output, hit), "{label} at {width}");
                    assert!(contrast(theme.focus(), theme.panel) >= 3.);
                    let inside = hit.shrink(FOCUS_RING_WIDTH + 1.);
                    if to == Destination::Action(StartButton::Draw) {
                        let face = rects(&output)
                            .into_iter()
                            .find_map(|(rect, fill, _)| {
                                (fill == theme.text && rect.height() >= 32.).then_some(rect)
                            })
                            .expect("Draw has its own light or dark disc");
                        assert!((face.width() - face.height()).abs() < 0.1);
                        if height >= 62. {
                            // Match the browser safe-area scan at the default scale.
                            let y = hit.bottom() + 1. - 54. / 0.9;
                            assert!(face.contains(pos2(hit.center().x, y)));
                        } else {
                            assert!(output.shapes.iter().any(|shape| {
                                matches!(&shape.shape, egui::Shape::Text(text)
                                    if text.galley.text() == label && text.pos.x > face.right())
                            }));
                        }
                    } else {
                        assert!(rects(&output).iter().any(|(r, fill, _)| {
                            *fill == theme.fill_selected() && inside.contains_rect(*r)
                        }));
                    }
                    assert!(
                        rects(&output).iter().any(|(area, fill, _)| {
                            *fill == theme.text && inside.contains_rect(*area)
                        }),
                        "{label} touches its focus ring at {width}"
                    );
                    assert!(output.shapes.iter().any(|clipped| {
                        matches!(&clipped.shape, egui::Shape::Text(text)
                            if text.galley.text() == label
                                && inside.contains_rect(Rect::from_min_size(text.pos, text.galley.size())))
                    }), "{label} is missing or clipped at {width}");
                }
            }
        }
    }
}

//! A window into a timing sheet. Only visible rows and columns get
//! widgets. Searching a column starts at the exposure held across the
//! top edge, so even a very long hold has a name when scrolled.

use super::{EntityId, anim};
use egui::{Align2, Button, CornerRadius, Rect, RichText, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_core::Arena;
use sue_model::{Sequence, picture};
use sue_wm::{
    Theme,
    icons::{self, Icon},
    ui::{Density, ScrollView, Space, TextRole},
};

#[derive(Default)]
pub(super) struct Choice {
    pub(super) close: bool,
    pub(super) seek: Option<u32>,
    pub(super) change: Option<(usize, u32, Option<Option<EntityId>>)>,
}

fn visible(offset: f32, extent: f32, step: f32, count: usize) -> std::ops::Range<usize> {
    let start = (offset / step).floor() as usize;
    let end = ((offset + extent.max(0.0)) / step).ceil() as usize;
    start.min(count)..end.min(count)
}

pub(super) struct Grid<'a> {
    pub(super) arena: &'a Arena,
    pub(super) picture: EntityId,
    pub(super) sequence: &'a Sequence,
    pub(super) length: u32,
    pub(super) now: u32,
}

impl Grid<'_> {
    pub(super) fn show(&self, ui: &mut Ui, theme: &Theme) -> Choice {
        let mut choice = Choice::default();
        let header = Density::of(ui).control_height();
        let gap = theme.space(Space::P2);
        let half_gap = gap * 0.5;
        let selected = theme.fill_selected();
        let selected_muted = theme.text_muted_on(selected);
        let inset = theme.space(Space::P12);
        let row = header + gap;
        let first = theme.space(Space::P8) * 8.;
        let width = ui.available_width();
        let tracks = anim::folders(self.sequence);
        let fit = ((width - first - 2. * gap) / 100.)
            .floor()
            .max(1.)
            .min(tracks.len().max(1) as f32);
        let col = ((width - first - 2. * gap) / fit).clamp(96., 340.);
        let height = (ui.available_height() - header - theme.space(Space::P8)).max(row * 2.);
        let scroll = ScrollView::both(("cel_sheet", self.picture))
            .max_height(height)
            .auto_shrink(false, false)
            .fades(false);
        scroll.show(ui, theme, |ui| {
            let o = ui.max_rect().min;
            ui.set_min_size(vec2(
                first + tracks.len() as f32 * col,
                row * (self.length + 1) as f32,
            ));
            let clip = ui.clip_rect();
            let corner = clip.min.max(o);
            let anchor = egui::Id::unique(("sheet-seek", self.picture));
            let recenter = ui.data_mut(|data| {
                let asked = data.get_temp::<bool>(anchor).unwrap_or(true);
                data.insert_temp(anchor, false);
                asked
            });
            if recenter {
                let middle = o.y + (self.now as f32 + 1.5) * row;
                let target = Rect::from_center_size(
                    pos2(clip.center().x, middle),
                    vec2(theme.hairline().width, row),
                );
                ui.scroll_to_rect(target, Some(egui::Align::Center));
            }
            let cells = Rect::from_min_max(corner + vec2(first, row), clip.max);
            if !cells.is_positive() {
                return;
            }
            let range = visible(corner.y - o.y, cells.height(), row, self.length as usize);
            let cols = visible(corner.x - o.x, cells.width(), col, tracks.len());
            let rows = range.start as u32..range.end as u32;
            let body = theme.text_font(TextRole::Body);
            let caption = theme.text_font(TextRole::Caption);
            let y = |f: u32| o.y + (f + 1) as f32 * row;
            let mut numbers = ui.new_child(UiBuilder::new().id_salt("frame").max_rect(clip));
            numbers.set_clip_rect(Rect::from_min_max(
                pos2(corner.x, cells.top()),
                pos2(cells.left(), clip.bottom()),
            ));
            let full = Rect::from_min_max(corner, pos2(clip.right(), cells.top()));
            ui.painter()
                .rect_filled(full, CornerRadius::ZERO, theme.surface(3));
            ui.painter().text(
                pos2(corner.x + first * 0.5, full.center().y),
                Align2::CENTER_CENTER,
                tr!("frame"),
                caption.clone(),
                theme.text_muted(),
            );
            for f in rows.clone() {
                let band =
                    Rect::from_min_size(pos2(corner.x, y(f)), vec2(clip.right() - corner.x, row));
                let here = f == self.now;
                let painter = ui
                    .painter()
                    .with_clip_rect(Rect::from_min_max(pos2(corner.x, cells.top()), clip.max));
                if here || f % 2 == 0 {
                    painter.rect_filled(
                        band,
                        CornerRadius::ZERO,
                        if here { selected } else { theme.surface(2) },
                    );
                }
                if here {
                    painter.rect_filled(
                        Rect::from_min_size(band.min, vec2(gap + half_gap, row)),
                        CornerRadius::ZERO,
                        theme.border_active,
                    );
                }
                let rect = Rect::from_min_size(band.min, vec2(first, row)).shrink(half_gap);
                let value = RichText::new((f + 1).to_string())
                    .font(if here { body.clone() } else { caption.clone() })
                    .color(if here { theme.text } else { theme.text_muted() });
                let mut cell = numbers.new_child(UiBuilder::new().id_salt(f).max_rect(rect));
                if cell
                    .place(rect, Button::new(value).frame(false).min_size(rect.size()))
                    .clicked()
                {
                    choice.seek = Some(f);
                }
            }
            ui.painter()
                .vline(cells.left(), corner.y..=clip.bottom(), theme.hairline());
            let mut heads = ui.new_child(UiBuilder::new().id_salt("folders").max_rect(full));
            heads.set_clip_rect(Rect::from_min_max(
                pos2(cells.left(), corner.y),
                pos2(clip.right(), cells.top()),
            ));
            for i in cols {
                let track = tracks[i];
                let t = &self.sequence.tracks[track];
                let editable = anim::editing::range::editable(self.arena, t);
                let x = o.x + first + col * i as f32;
                let mut label = anim::track_name(self.arena, t);
                if !editable {
                    label = tr!("sheet-read-only", name = label);
                }
                let title = Rect::from_min_size(pos2(x, corner.y), vec2(col, row)).shrink(gap);
                heads
                    .place(
                        title,
                        egui::Label::new(RichText::new(&label).strong().font(caption.clone()))
                            .truncate(),
                    )
                    .on_hover_text(label);
                let mut keys = anim::visible_keys(t, self.sequence.rate, rows.clone()).peekable();
                let mut held = None;
                let mut mark = None;
                let mut planned = None;
                for f in rows.clone() {
                    let mut key = false;
                    while let Some((at, id, missing)) = keys.next_if(|&(at, _, _)| at <= f) {
                        key = at == f;
                        let drawing = id.and_then(|id| self.arena.get_by_id(id).ok());
                        mark = drawing.and_then(anim::cels::drawing::Role::of);
                        held = drawing.map(|e| e.name());
                        planned = missing;
                    }
                    let muted = if f == self.now {
                        selected_muted
                    } else {
                        theme.text_muted()
                    };
                    let text = match (key, held, planned) {
                        (true, Some(name), _) => RichText::new(match name {
                            "x" | "|" => format!("'{name}"),
                            _ => name.to_owned(),
                        })
                        .strong(),
                        (false, Some(name), _) => RichText::new(format!("|  {name}")).color(muted),
                        (_, None, Some(name)) => RichText::new(format!("?  {name}")).color(muted),
                        (true, None, None) => RichText::new(tr!("blank-cel")).color(muted),
                        _ => RichText::new(""),
                    };
                    let rect = Rect::from_min_size(pos2(x, y(f)), vec2(col, row))
                        .shrink2(vec2(gap, half_gap));
                    let mut cell =
                        ui.new_child(UiBuilder::new().id_salt((track, f)).max_rect(rect));
                    cell.set_clip_rect(cells);
                    if !editable {
                        cell.disable();
                    }
                    let response = cell.place(
                        rect,
                        Button::new("").min_size(rect.size()).frame(key).truncate(),
                    );
                    let role = match mark {
                        Some(anim::cels::drawing::Role::Key) => Some(tr!("cel-mark-key")),
                        Some(anim::cels::drawing::Role::Breakdown) => {
                            Some(tr!("cel-mark-breakdown"))
                        }
                        Some(anim::cels::drawing::Role::Between) => Some(tr!("sheet-between")),
                        None => None,
                    };
                    let painter = cell.painter();
                    let pad = (gap * 10.).min(rect.width() * 0.24);
                    let galley = egui::WidgetText::from(text).into_galley(
                        &cell,
                        Some(egui::TextWrapMode::Truncate),
                        rect.width() - pad * 2.,
                        body.clone(),
                    );
                    let pos = rect.center() - galley.size() * 0.5;
                    painter.galley(pos, galley, theme.text);
                    if editable {
                        let center = pos2(rect.right() - inset, rect.center().y);
                        icons::paint(
                            painter,
                            Rect::from_center_size(center, Vec2::splat(inset)),
                            Icon::ChevronDown,
                            if response.hovered() {
                                theme.text
                            } else {
                                muted
                            },
                        );
                    }
                    if key && let Some(mark) = mark {
                        use anim::cels::drawing::Role;
                        let center = pos2(rect.left() + inset, rect.center().y);
                        let tone = theme.border_active;
                        if let Some(role) = role.as_ref() {
                            let label =
                                painter.layout_no_wrap(role.to_owned(), caption.clone(), muted);
                            let left = rect.left() + pad;
                            if left + label.size().x + gap * 3. < pos.x {
                                painter.galley(
                                    pos2(left, center.y - label.size().y * 0.5),
                                    label,
                                    muted,
                                );
                            }
                        }
                        let r = theme.space(Space::P4);
                        let poly = |points: Vec<egui::Pos2>| {
                            painter.add(egui::Shape::convex_polygon(
                                points,
                                tone,
                                egui::Stroke::NONE,
                            ));
                        };
                        match mark {
                            Role::Key => poly(vec![
                                center - Vec2::Y * r,
                                center + Vec2::X * r,
                                center + Vec2::Y * r,
                                center - Vec2::X * r,
                            ]),
                            Role::Breakdown => poly(vec![
                                center - Vec2::Y * r,
                                center + vec2(r, r),
                                center + vec2(-r, r),
                            ]),
                            Role::Between => {
                                let inscribed = r * std::f32::consts::FRAC_1_SQRT_2;
                                painter.circle_filled(center, inscribed, tone);
                            }
                        }
                    }
                    if editable {
                        egui::Popup::menu(&response).show(|ui| {
                            let menu = (col - gap * 2.).clamp(166., 234.);
                            ui.set_width(menu);
                            ui.label(
                                RichText::new(format!(
                                    "{}   /   {}",
                                    f + 1,
                                    anim::track_name(self.arena, t)
                                ))
                                .font(caption.clone()),
                            );
                            if let Some(role) = role.as_ref() {
                                ui.label(
                                    RichText::new(role)
                                        .font(caption.clone())
                                        .color(theme.text_muted()),
                                );
                            }
                            for (name, value) in
                                [(tr!("hold-previous"), None), (tr!("blank-cel"), Some(None))]
                            {
                                if ui
                                    .add_sized([menu, header], Button::new(name).frame(false))
                                    .clicked()
                                {
                                    choice.change = Some((track, f, value));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            let folder = anim::track_folder(t);
                            let options = match folder {
                                Some(id) => {
                                    super::super::bar::cel_choices(self.arena, self.picture, id)
                                }
                                None => picture::layers(self.arena, self.picture)
                                    .into_iter()
                                    .filter_map(|id| {
                                        Some((id, self.arena.get_by_id(id).ok()?.name()))
                                    })
                                    .collect(),
                            };
                            ScrollView::vertical(("choices", track, f))
                                .max_height(228.)
                                .auto_shrink(false, true)
                                .show_rows(ui, theme, header, options.len(), |ui, visible| {
                                    for &(id, name) in &options[visible] {
                                        if ui
                                            .add_sized(
                                                [menu - 10., header],
                                                Button::new(name).truncate().frame(false),
                                            )
                                            .on_hover_text(name)
                                            .clicked()
                                        {
                                            choice.change = Some((track, f, Some(Some(id))));
                                            ui.close();
                                        }
                                    }
                                });
                        });
                    }
                    let tip = if let Some(name) = held.or(planned) {
                        role.map_or_else(|| name.to_owned(), |s| format!("{name}  /  {s}"))
                    } else {
                        tr!("blank-cel")
                    };
                    let tip = format!(
                        "{}   /   {}   /   {tip}",
                        anim::track_name(self.arena, t),
                        f + 1
                    );
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, editable, &tip)
                    });
                    response.on_hover_text(tip);
                }
            }
        });
        self.footer(ui, theme, &mut choice);
        choice
    }

    fn footer(&self, ui: &mut Ui, theme: &Theme, choice: &mut Choice) {
        let mut index = f64::from(self.now + 1);
        let height = Density::of(ui).control_height();
        let last = self.length.saturating_sub(1);
        let mut reveal = false;
        ui.horizontal(|ui| {
            if sue_wm::ui::number_field(("sheet-frame", self.picture), &mut index)
                .range(1.0..=f64::from(self.length))
                .step(1.)
                .speed(0.2)
                .decimals(0)
                .width(80.)
                .label(&tr!("frame"))
                .show(ui, theme)
                .changed()
            {
                choice.seek = Some((index.round() as u32).saturating_sub(1).min(last));
                reveal = true;
            }
            if ui.available_width() > 230. {
                ui.label(format!("/ {}", sue_lang::number(f64::from(self.length), 0)));
            }
            reveal |= ui
                .add_sized([height, height], Button::new(tr!("sheet-find-frame")))
                .clicked();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                choice.close = ui
                    .add_sized([height, height], Button::new(tr!("close")))
                    .clicked();
            });
        });
        if choice.change.is_none()
            && ui.memory(|m| m.focused().is_none())
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let to = ui.input(|i| {
                use egui::Key;
                if i.key_pressed(Key::ArrowUp) {
                    Some(self.now.saturating_sub(1))
                } else if i.key_pressed(Key::ArrowDown) {
                    Some((self.now + 1).min(last))
                } else if i.key_pressed(Key::Home) {
                    Some(0)
                } else if i.key_pressed(Key::End) {
                    Some(last)
                } else {
                    None
                }
            });
            if to.is_some() {
                choice.seek = to;
                reveal = true;
            }
        }
        if reveal {
            ui.data_mut(|data| {
                data.insert_temp(egui::Id::unique(("sheet-seek", self.picture)), true)
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::visible;
    #[test]
    fn timing_sheet_counts_partial_edges_without_allocating_hidden_rows() {
        assert_eq!(visible(0., 100., 30., 100_000), 0..4);
        assert_eq!(visible(120., 60., 30., 100_000), 4..6);
        assert_eq!(visible(121., 60., 30., 100_000), 4..7);
        assert_eq!(visible(2_999_980., 100., 30., 100_000), 99_999..100_000);
        assert_eq!(visible(1024., 320., 140., 5), 5..5);
    }
}

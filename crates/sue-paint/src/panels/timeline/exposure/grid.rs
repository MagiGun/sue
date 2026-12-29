//! A window into a timing sheet. Only visible rows and columns get
//! widgets. Searching a column starts at the exposure held across the
//! top edge, so even a very long hold has a name when scrolled.

use super::selection::Body;
use super::{Cell, Command, EntityId, State, anim};
use egui::{Align2, Button, CornerRadius, Rect, RichText, Ui, UiBuilder, Vec2, pos2, vec2};
use sue_core::Arena;
use sue_model::{Sequence, picture};
use sue_wm::{
    Theme,
    icons::{self, Icon},
    ui::{Density, FOCUS_RING_WIDTH, ScrollView, Space, TextRole},
};

#[derive(Default)]
pub(super) struct Choice {
    pub(super) close: bool,
    pub(super) picked: bool,
    pub(super) copy: bool,
    pub(super) command: Option<Command>,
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
    pub(super) tracks: &'a [usize],
    pub(super) paste: bool,
}

impl Grid<'_> {
    pub(super) fn editable(&self, track: usize) -> bool {
        self.arena
            .get_by_id(self.picture)
            .is_ok_and(|p| !picture::is_locked(p))
            && anim::editing::range::editable(self.arena, &self.sequence.tracks[track])
    }

    pub(super) fn show(&self, ui: &mut Ui, theme: &Theme, state: &mut State) -> Choice {
        let mut choice = Choice::default();
        self.controls(ui, theme, state, &mut choice);
        let header = Density::of(ui).control_height();
        let gap = theme.space(Space::P2);
        let half_gap = gap * 0.5;
        let selected = theme.fill_selected();
        let selected_muted = theme.text_muted_on(selected);
        let inset = theme.space(Space::P12);
        let row = header + gap;
        let first = theme.space(Space::P8) * 8.;
        let width = ui.available_width();
        let tracks = self.tracks;
        let columns = tracks.len() + state.cues.count();
        let fit = ((width - first - 2. * gap) / 100.)
            .floor()
            .max(1.)
            .min(columns.max(1) as f32);
        let col = ((width - first - 2. * gap) / fit).clamp(96., 340.);
        // Keep the footer in the viewport, including on a short phone.
        let available = ui
            .available_height()
            .min(ui.clip_rect().bottom() - ui.cursor().top());
        state.cues.follow(state.cursor.row);
        // Give a compact, tall sheet one flat readout. Never steal room
        // from the cel entry, footer or a short landscape viewport.
        let preview_height =
            header.max(theme.line_height(TextRole::Body) * 2. + theme.space(Space::P8));
        let reading =
            if width >= header * 5. && width < 580. && available >= header * 8. + preview_height {
                state.cues.reading()
            } else {
                None
            };
        let reserve = if reading.is_some() {
            preview_height + ui.spacing().item_spacing.y
        } else {
            0.
        };
        let height = (available - header - reserve - ui.spacing().item_spacing.y).max(row * 2.);
        let scroll = ScrollView::both(("cel_sheet", self.picture))
            .max_height(height)
            .min_scrolled_height(0.)
            .auto_shrink(false, false)
            .fades(false);
        scroll.show(ui, theme, |ui| {
            let o = ui.max_rect().min;
            // The column headings take the same height as a frame.
            let rows = self.length + 1;
            ui.set_min_size(vec2(first + columns as f32 * col, row * rows as f32));
            let clip = ui.clip_rect();
            let corner = clip.min.max(o);
            let cells = Rect::from_min_max(corner + vec2(first, row), clip.max);
            if !cells.is_positive() {
                return;
            }
            let area = Body {
                viewport: cells,
                origin: o + vec2(first, row),
                step: vec2(col, row),
                count: tracks.len(),
                length: self.length,
            };
            let reveal = std::mem::take(&mut state.reveal);
            if let Some(at) = state
                .cues
                .jump
                .take()
                .map(|(col, row)| Cell {
                    col: tracks.len() + col,
                    row,
                })
                .or_else(|| reveal.then_some(state.cursor))
            {
                let mut target = Rect::from_min_size(
                    area.origin + vec2(at.col as f32 * col, at.row as f32 * row),
                    area.step,
                );
                // Include the frozen number strip and header in the request.
                target.min -= vec2(first, row);
                ui.scroll_to_rect_animation(target, None, egui::style::ScrollAnimation::none());
            }
            area.drag(ui, state);
            let range = visible(corner.y - o.y, cells.height(), row, self.length as usize);
            let cols = visible(corner.x - o.x, cells.width(), col, columns);
            let rows = range.start as u32..range.end as u32;
            let body = theme.text_font(TextRole::Body);
            let caption = theme.text_font(TextRole::Caption);
            let (shift, touching) = ui.input(|i| (i.modifiers.shift, i.any_touches()));
            let touch = Density::of(ui) == Density::Touch || touching;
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
                if f % 2 == 0 {
                    painter.rect_filled(band, CornerRadius::ZERO, theme.surface(2));
                }
                let picked = state.rows().contains(&f);
                if picked {
                    painter.rect_filled(
                        Rect::from_min_size(band.min, vec2(first, row)),
                        CornerRadius::ZERO,
                        selected,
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
                    .color(if here {
                        theme.text
                    } else if picked {
                        selected_muted
                    } else {
                        theme.text_muted()
                    });
                let mut cell = numbers.new_child(UiBuilder::new().id_salt(f).max_rect(rect));
                if cell
                    .place(rect, Button::new(value).frame(false).min_size(rect.size()))
                    .clicked()
                {
                    state.pick(
                        Cell {
                            col: state.cursor.col,
                            row: f,
                        },
                        shift,
                    );
                    choice.picked = true;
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
                let x = o.x + first + col * i as f32;
                let title = Rect::from_min_size(pos2(x, corner.y), vec2(col, row)).shrink(gap);
                let Some(&track) = tracks.get(i) else {
                    // Cue columns share the scroll and frame scale. Drawing
                    // selections and clipboard operations stop at the last cel.
                    let index = i - tracks.len();
                    let label = if col < 160. {
                        state.cues.caption(index)
                    } else {
                        state.cues.title(index).to_owned()
                    };
                    let head = Button::new(
                        RichText::new(label.lines().next().unwrap_or_default())
                            .strong()
                            .font(caption.clone()),
                    )
                    .min_size(title.size())
                    .truncate();
                    if heads
                        .place(title, head)
                        .on_hover_text(state.cues.title(index))
                        .clicked()
                    {
                        state.cues.open(index, state.cursor.row, true);
                    }
                    for f in rows.clone() {
                        let rect = Rect::from_min_size(pos2(x, y(f)), vec2(col, row))
                            .shrink2(vec2(gap, half_gap));
                        let mut cell = ui.new_child(
                            UiBuilder::new()
                                .id_salt(("sheet-cue", index, f))
                                .max_rect(rect),
                        );
                        cell.set_clip_rect(cells);
                        let text = state.cues.preview(index, f);
                        let button = Button::new(
                            text.as_deref()
                                .and_then(|s| s.lines().next())
                                .unwrap_or_default(),
                        )
                        .frame(text.is_some())
                        .min_size(rect.size())
                        .truncate();
                        // A long held line can cover the entire visible sheet.
                        // Resolve the source text only for a reader or a hover.
                        let tip = || {
                            state
                                .cues
                                .tip(index, f, text.as_deref().unwrap_or_default())
                        };
                        let response = cell.place(rect, button);
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, tip())
                        });
                        if response
                            .on_hover_ui(|ui| {
                                ui.add(egui::Label::new(tip()).wrap());
                            })
                            .clicked()
                        {
                            state.cues.open(index, f, false);
                        }
                    }
                    continue;
                };
                let t = &self.sequence.tracks[track];
                let editable = self.editable(track);
                let mut label = anim::track_name(self.arena, t);
                if !editable {
                    label = tr!("sheet-read-only", name = label);
                }
                if state.columns().contains(&i) {
                    heads
                        .painter()
                        .rect_filled(title, CornerRadius::ZERO, selected);
                }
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
                    let at = Cell { col: i, row: f };
                    let picked = state.columns().contains(&i) && state.rows().contains(&f);
                    let muted = if picked {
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
                    let response = cell.place(
                        rect,
                        Button::new("")
                            .min_size(rect.size())
                            .frame(key && !picked)
                            .truncate()
                            .sense(if touch {
                                egui::Sense::click()
                            } else {
                                egui::Sense::click_and_drag()
                            }),
                    );
                    if picked {
                        let band = Rect::from_min_size(pos2(x, y(f)), vec2(col, row));
                        cell.painter()
                            .rect_filled(band, CornerRadius::ZERO, selected);
                        if state.cursor == at {
                            cell.painter().rect_stroke(
                                band.shrink(half_gap),
                                CornerRadius::ZERO,
                                egui::Stroke::new(FOCUS_RING_WIDTH, theme.border_active),
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                    let menu = editable
                        && !shift
                        && !state.extend
                        && (response.secondary_clicked()
                            || response.double_clicked()
                            || (response.clicked()
                                && response
                                    .interact_pointer_pos()
                                    .is_none_or(|p| p.x >= rect.right() - header)));
                    if response.clicked()
                        || response.secondary_clicked()
                        || response.drag_started_by(egui::PointerButton::Primary)
                    {
                        if !(menu && picked) {
                            state.pick(at, shift);
                            choice.picked = true;
                        }
                        if response.drag_started_by(egui::PointerButton::Primary) {
                            state.dragging = true;
                            area.drag(ui, state);
                        }
                    }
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
                    painter.galley(pos, galley, if editable { theme.text } else { muted });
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
                        egui::Popup::menu(&response)
                            .open_memory(menu.then_some(egui::SetOpenCommand::Toggle))
                            .show(|ui| {
                                let menu = (col - gap * 2.).clamp(166., 234.);
                                ui.set_width(menu);
                                let title = if state.anchor != state.cursor {
                                    state.summary()
                                } else {
                                    format!("{}   /   {}", f + 1, anim::track_name(self.arena, t))
                                };
                                ui.label(RichText::new(title).font(caption.clone()));
                                if tracks[state.columns()]
                                    .iter()
                                    .any(|&index| !self.editable(index))
                                {
                                    ui.label(tr!("timeline-locked-rows"));
                                    return;
                                }
                                if state.anchor == state.cursor
                                    && let Some(role) = role.as_ref()
                                {
                                    ui.label(
                                        RichText::new(role)
                                            .font(caption.clone())
                                            .color(theme.text_muted()),
                                    );
                                }
                                for (name, value, show) in [
                                    (
                                        tr!("sheet-fill"),
                                        Command::FillDown,
                                        state.anchor.row != state.cursor.row,
                                    ),
                                    (tr!("hold-previous"), Command::Hold, true),
                                    (tr!("blank-cel"), Command::Blank, true),
                                ] {
                                    if show
                                        && ui
                                            .add_sized(
                                                [menu, header],
                                                Button::new(name).frame(false),
                                            )
                                            .clicked()
                                    {
                                        choice.command = Some(value);
                                        ui.close();
                                    }
                                }
                                if state.anchor.col != state.cursor.col {
                                    return;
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
                                                choice.command = Some(Command::Assign(id));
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
                        egui::WidgetInfo::selected(egui::Role::Button, true, picked, &tip)
                    });
                    response.on_hover_text(tip);
                }
            }
            if state.anchor != state.cursor && !tracks.is_empty() {
                let columns = state.columns();
                let rows = state.rows();
                let edge = Rect::from_min_max(
                    pos2(
                        area.origin.x + *columns.start() as f32 * col,
                        y(*rows.start()),
                    ),
                    pos2(
                        area.origin.x + (*columns.end() + 1) as f32 * col,
                        y(*rows.end() + 1),
                    ),
                );
                ui.painter().with_clip_rect(cells).rect_stroke(
                    edge,
                    CornerRadius::ZERO,
                    egui::Stroke::new(theme.hairline().width, theme.border_active),
                    egui::StrokeKind::Inside,
                );
            }
        });
        if let Some((index, frame)) = reading {
            state.cues.strip(ui, theme, index, frame, preview_height);
        }
        self.footer(ui, theme, state, &mut choice);
        choice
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

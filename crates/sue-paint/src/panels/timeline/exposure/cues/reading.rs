//! Read through a continuation without manufacturing a second editable cue.
//! The drawing cursor, pending cel name and timeline stay where the artist left them.
use super::{Camera, Dialogue, Panel, column};
use egui::{Button, Rect, Ui, vec2};
use sue_wm::{
    Theme,
    icons::Icon,
    ui::{self as wm, Density, Space, TextRole},
};

impl Panel {
    /// Look in just this column. From inside a hold, Previous lands on
    /// the source. At an instruction it goes strictly before that start.
    pub(super) fn neighbors(&self, index: usize, frame: u32) -> [Option<u32>; 2] {
        let Some(starts) = self.starts.get(index) else {
            return [None, None];
        };
        let before = starts.partition_point(|&f| f < frame);
        let after = starts.partition_point(|&f| f <= frame);
        [
            before.checked_sub(1).map(|i| starts[i]),
            starts.get(after).copied(),
        ]
    }

    pub(super) fn origin(&self, index: usize, frame: u32) -> Option<u32> {
        let starts = self.starts.get(index)?;
        let (kind, track) = column(&self.data, index);
        self.data.cell(kind, track, frame)?;
        let end = starts.partition_point(|&f| f <= frame);
        end.checked_sub(1).map(|i| starts[i])
    }

    pub(in crate::panels::timeline::exposure) fn follow(&mut self, frame: u32) {
        if self.drawing != Some(frame) {
            self.drawing = Some(frame);
            if let Some((_, row)) = &mut self.focus {
                *row = frame
            } else {
                self.suggestion = self.suggest(frame);
            }
        }
    }

    pub(super) fn suggest(&self, row: u32) -> Option<(usize, u32)> {
        let mut upcoming = None;
        let mut previous = None;
        for (i, starts) in self.starts.iter().enumerate() {
            if starts.is_empty() {
                continue;
            }
            if self.origin(i, row).is_some() {
                return Some((i, row));
            }
            let [before, after] = self.neighbors(i, row);
            if let Some(to) = after
                && upcoming.is_none_or(|(_, f)| to < f)
            {
                upcoming = Some((i, to))
            }
            if let Some(to) = before
                && previous.is_none_or(|(_, f)| to > f)
            {
                previous = Some((i, to))
            }
        }
        upcoming.or(previous)
    }

    pub(in crate::panels::timeline::exposure) fn reopen(&mut self, frame: u32) {
        self.follow(frame);
        let index = self.focus.or(self.suggestion).map_or(0, |(index, _)| index);
        self.open(index, frame, false);
    }

    /// A blank drawing row can still offer an upcoming dialogue line.
    /// The preview always prints its own frame number. Tapping the middle
    /// opens that row, while Cues is still available to create a new row.
    pub(in crate::panels::timeline::exposure) fn reading(&self) -> Option<(usize, u32)> {
        let Some((index, frame)) = self.focus else {
            return self.suggestion;
        };
        if self.origin(index, frame).is_some() {
            return Some((index, frame));
        }
        let [before, after] = self.neighbors(index, frame);
        Some((index, after.or(before)?))
    }

    pub(in crate::panels::timeline::exposure) fn tip(
        &self,
        index: usize,
        frame: u32,
        text: &str,
    ) -> String {
        let mut tip = format!("{} / {} / {text}", self.title(index), frame + 1);
        if let Some(start) = self.origin(index, frame)
            && start != frame
            && let Some(source) = self.preview(index, start)
        {
            tip.push('\n');
            tip.push_str(&tr!("sheet-cue-source", frame = start + 1));
            tip.push('\n');
            tip.push_str(&source);
        }
        tip
    }

    /// A camera hold may carry its own tuple. Keep the original direction
    /// but identify the local values, including discontinuous field positions.
    pub(super) fn summary(&self, index: usize, frame: u32) -> Option<String> {
        let start = self.origin(index, frame)?;
        let (kind, track) = column(&self.data, index);
        if kind == Camera && frame != start {
            let current = self.data.cell(kind, track, frame)?;
            if current.len() > 1 {
                let mut text = self.data.cell(kind, track, start)?.first()?.clone();
                let labels = [
                    tr!("sheet-cue-x"),
                    tr!("sheet-cue-y"),
                    tr!("sheet-cue-zoom"),
                    tr!("angle"),
                    tr!("center-x"),
                    tr!("center-y"),
                ];
                for (label, value) in labels.into_iter().zip(&current[1..]) {
                    if !value.is_empty() {
                        text.push_str("  ");
                        text.push_str(&label);
                        text.push(' ');
                        text.push_str(value);
                    }
                }
                return Some(text);
            }
        }
        self.preview(index, start)
    }

    /// Compact readout outside the scrolling cells. Clamp only the
    /// painted excerpt, never the editor contents or source strings.
    pub(in crate::panels::timeline::exposure) fn strip(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        index: usize,
        frame: u32,
        height: f32,
    ) {
        let Some(text) = self.summary(index, frame) else {
            return;
        };
        let (kind, track) = column(&self.data, index);
        let excerpt: String = text
            .chars()
            .take(320)
            .map(|c| {
                if matches!(c, '\n' | '\r' | '\t') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let label = match kind {
            Dialogue => tr!(
                "sheet-cue-read-dialogue",
                column = track + 1,
                frame = frame + 1,
                text = excerpt
            ),
            Camera => tr!(
                "sheet-cue-read-camera",
                column = track + 1,
                frame = frame + 1,
                text = excerpt
            ),
        };
        let side = Density::of(ui).icon_button();
        let gap = theme.space(Space::P4);
        let (row, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
        let prev = Rect::from_min_size(row.min, vec2(side, height));
        let next = prev.translate(egui::Vec2::X * (row.width() - side));
        let center = row.shrink2(egui::Vec2::X * (side + gap));
        if let Some(to) = arrows(
            ui,
            theme,
            "sheet-cue-read",
            [prev, next],
            self.neighbors(index, frame),
            true,
        ) {
            self.focus = Some((index, to));
            self.jump = self.focus;
            ui.ctx().request_repaint();
        }
        let mut job = egui::text::LayoutJob::simple(
            label,
            theme.text_font(TextRole::Body),
            theme.text,
            (center.width() - theme.space(Space::P16)).max(1.),
        );
        job.wrap.max_rows = 2;
        job.wrap.overflow_character = Some('\u{2026}');
        let label = ui.painter().layout_job(job);
        let button = Button::new("").frame(false).min_size(center.size());
        let current = self.preview(index, frame).unwrap_or_default();
        let tip = self.tip(index, frame, &current);
        let response = ui.place(center, button);
        let origin = center.center() - label.size() * 0.5;
        ui.painter()
            .with_clip_rect(center)
            .galley(origin, label, theme.text);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
        if response.on_hover_text(tip).clicked() {
            self.open(index, frame, false);
        }
    }
}

pub(super) fn arrows(
    ui: &Ui,
    theme: &Theme,
    id: &'static str,
    boxes: [Rect; 2],
    targets: [Option<u32>; 2],
    ready: bool,
) -> Option<u32> {
    let mut go = None;
    for (i, (icon, title)) in [
        (Icon::ChevronLeft, tr!("sheet-cue-previous")),
        (Icon::ChevronRight, tr!("sheet-cue-next")),
    ]
    .into_iter()
    .enumerate()
    {
        let response = wm::icon_button((id, i), icon, &title)
            .enabled(ready && targets[i].is_some())
            .show_at(ui, boxes[i], theme);
        let tip = if ready {
            title
        } else {
            tr!("sheet-cue-finish-first")
        };
        if wm::tooltip(response, &wm::Tip::new(&tip), theme).clicked() {
            go = targets[i];
        }
    }
    go
}

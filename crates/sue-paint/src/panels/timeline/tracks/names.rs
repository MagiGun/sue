//! Keep a usable frame strip beside the track names on a phone. The
//! same rectangles place the row's controls, text and pointer targets.

use egui::{Align2, Color32, FontId, Painter, Rect, Vec2, pos2, vec2};
use sue_wm::Theme;
use sue_wm::ui::{Density, TextRole};

use super::{Kind, Row, icon};

pub(super) fn width(available: f32, density: Density, touch: bool) -> f32 {
    let usual = density.row() * 7.0;
    if !touch {
        return usual;
    }
    // Aim for just under half. Leave room for the eye, a fold button
    // and a name, but always give the frames at least half the sheet.
    let room = available.max(0.0);
    let wanted = (room * 0.45).round().max(density.row() * 3.25);
    usual.min(wanted).min((room / 2.0).floor())
}

pub(super) struct Header {
    pub eye: Rect,
    pub fold: Rect,
    /// The thumbnail and name hit region start here.
    pub start: f32,
    symbol: Option<Rect>,
    lock: Option<Rect>,
    label: Rect,
    narrow: bool,
}

impl Header {
    pub fn new(
        rect: Rect,
        density: Density,
        pad: f32,
        track: Row,
        folders: bool,
        foldable: bool,
        locked: bool,
    ) -> Self {
        let row = density.row();
        let side = density.icon();
        let narrow = rect.width() + 0.5 < row * 7.0;
        let mid = rect.top() + row / 2.0;
        let square = |x, size| Rect::from_center_size(pos2(x, mid), Vec2::splat(size));
        let eye = square(
            rect.left() + if narrow { row / 2.0 } else { pad + side / 2.0 },
            row,
        );
        let fold_size = if narrow { row } else { side };
        let audio = track.kind == Kind::Audio;
        let slot = if folders && !(narrow && audio) {
            fold_size
        } else {
            0.0
        };
        let indent = if narrow {
            // Even deeply nested tracks must keep a separate name target.
            let minimum = Density::Touch.row() + pad + if locked { side.min(14.) } else { 0. };
            let spare = (rect.right() - eye.right() - slot - minimum).max(0.0);
            (track.depth as f32 * pad).min(spare)
        } else {
            track.depth as f32 * side
        };
        let fold = square(eye.right() + indent + slot / 2.0, fold_size);
        let mut start = eye.right() + indent + slot;
        let gap = if narrow { pad / 2.0 } else { pad };
        let mut left = start;
        let symbol = if narrow && audio {
            // Audio tracks have no eye. Use that space for their type.
            start = rect.left();
            Some(square(eye.center().x, side))
        } else if narrow && folders && !foldable {
            // The symbol also selects its row when there is no fold action.
            start = fold.left();
            Some(square(fold.center().x, side))
        } else if !narrow || rect.right() - start >= row * 3.0 {
            left += side + gap;
            Some(square(start + side / 2.0, side))
        } else {
            None
        };
        let mut right = rect.right() - if narrow || locked { gap } else { pad / 4.0 };
        let lock = locked.then(|| {
            let size = if narrow { side.min(14.0) } else { side };
            let lock = square(right - size / 2.0, size);
            right = lock.left() - gap;
            lock
        });
        Self {
            eye,
            fold,
            start,
            symbol,
            lock,
            label: Rect::from_min_size(pos2(left, rect.top()), vec2((right - left).max(0.), row)),
            narrow,
        }
    }

    /// Keep the current cel or transform visible under the track name
    /// on a tall touch row. A compact dock still gets a single line.
    /// Return the complete title for accessibility and the tooltip.
    pub fn paint(
        &self,
        painter: &Painter,
        theme: &Theme,
        kind: Kind,
        name: String,
        detail: Option<String>,
        chosen: bool,
    ) -> String {
        if let Some(rect) = self.symbol {
            let symbol = match kind {
                Kind::Camera => "film",
                Kind::Cels => "animation-folder",
                Kind::Layer => "layers",
                Kind::Audio => "audio",
            };
            sue_wm::icons::paint(painter, rect, icon(symbol), theme.text_muted());
        }
        let ink = if self.lock.is_some() {
            theme.danger()
        } else if chosen {
            theme.text
        } else {
            theme.text_muted()
        };
        let title = theme.text_font(TextRole::Body);
        let line = self.label;
        let full = if self.narrow
            && line.height() + 0.5 >= Density::Touch.row()
            && let Some(status) = &detail
        {
            let mut top = line;
            top.max.y = line.center().y;
            let mut bottom = line;
            bottom.min.y = line.center().y;
            text(painter, top, &name, title, ink);
            let caption = theme.text_font(TextRole::Caption);
            text(painter, bottom, status, caption, theme.text_muted());
            format!("{name} : {status}")
        } else {
            let full = match detail {
                Some(status) => format!("{name} : {status}"),
                None => name,
            };
            if self.narrow {
                text(painter, line, &full, title, ink);
            } else {
                painter.with_clip_rect(line).text(
                    line.left_center(),
                    Align2::LEFT_CENTER,
                    &full,
                    title,
                    ink,
                );
            }
            full
        };
        if let Some(rect) = self.lock {
            sue_wm::icons::paint(painter, rect, icon("lock"), theme.text_muted());
        }
        full
    }
}

fn text(painter: &Painter, rect: Rect, label: &str, font: FontId, ink: Color32) {
    if !rect.is_positive() {
        return;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), font, ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let at = Align2::LEFT_CENTER.anchor_size(rect.left_center(), galley.size());
    painter.with_clip_rect(rect).galley(at.min, galley, ink);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(kind: Kind, depth: usize) -> Row {
        Row {
            track: 0,
            kind,
            top: 0.,
            height: 44.,
            depth,
            band: 0.,
            notes: 0.,
        }
    }

    #[test]
    fn phones_keep_frames_beside_the_names_and_wide_layouts_stay_put() {
        for available in [320. - 32., 320., 390. - 32., 390., 752., 844., 1024.] {
            let names = width(available, Density::Touch, true);
            assert!(names >= 3. * 44.);
            assert!(available - names >= available / 2.);
            if available >= 752. {
                assert_eq!(names, 308.);
            }
        }
        // Touch docks keep compact metrics. A portrait dock can be much
        // narrower than the tablet itself.
        assert_eq!(width(1024. - 520., Density::Compact, true), 168.);
        assert!(width(768. - 520., Density::Compact, true) <= 124.);
        assert_eq!(width(248., Density::Compact, false), 168.);
    }

    #[test]
    fn deep_folded_and_locked_rows_keep_separate_targets() {
        for (area, density) in [
            (288., Density::Touch),
            (358., Density::Touch),
            (248., Density::Compact),
        ] {
            let span = width(area, density, true);
            let rect = Rect::from_min_size(pos2(14., 62.), vec2(span, 148.));
            for depth in [0, 1, 20] {
                let row = track(Kind::Cels, depth);
                let header = Header::new(rect, density, 8., row, true, true, true);
                assert_eq!(header.eye.left(), rect.left());
                assert_eq!(header.eye.width(), density.row());
                assert_eq!(header.fold.width(), density.row());
                assert!(header.eye.right() <= header.fold.left());
                assert!(header.fold.right() <= header.start);
                assert!(rect.right() - header.start >= 44.);
                assert!(header.label.width() >= 30.);
                assert!(header.label.right() < header.lock.unwrap().left());
            }
        }
    }

    #[test]
    fn wide_tracks_keep_their_icons_and_audio_uses_the_spare_eye_slot_on_phones() {
        let area = Rect::from_min_size(pos2(0., 0.), vec2(168., 24.));
        let layer = Header::new(
            area,
            Density::Compact,
            8.,
            track(Kind::Layer, 0),
            false,
            false,
            false,
        );
        assert_eq!(layer.eye.center().x, 16.);
        assert_eq!(layer.symbol.unwrap().left(), 28.);
        assert_eq!(layer.label.left(), 52.);
        let phone = Rect::from_min_size(pos2(16., 0.), vec2(144., 44.));
        let audio = Header::new(
            phone,
            Density::Touch,
            8.,
            track(Kind::Audio, 0),
            true,
            false,
            false,
        );
        assert_eq!(audio.start, phone.left());
        assert_eq!(audio.symbol.unwrap().center(), audio.eye.center());
        assert_eq!(audio.label.left(), audio.eye.right());
    }
}

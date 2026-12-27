//! Where the Timeline palette looks: zoom, pan and scroll, and its
//! scrollbars.

use egui::{CornerRadius, Rect, Sense, Ui, pos2};
use sue_wm::Theme;
use sue_wm::ui::Space;

/// Where the Timeline palette looks, as Clip Studio Paint's: how wide a
/// frame is, the frame at the left edge (fractional while it pans) and
/// how far the tracks are scrolled down. Over the frames the wheel zooms
/// around the pointer, Shift and the wheel pan sideways, Alt and the wheel
/// scroll the tracks, and Space and a drag or the middle button pan; the
/// scrollbars along the bottom and right edges scroll it too.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TimelineView {
    /// Points per frame once people zoomed; `None` fits the frames.
    pub step: Option<f32>,
    /// The frame at the left edge.
    pub first: f32,
    /// How far the tracks are scrolled down, in points.
    pub down: f32,
    /// The frame and horizontal layout last checked for visibility.
    seen: Option<Playhead>,
    /// Points per frame the frames were last drawn at while they fit, so
    /// the zoom buttons start from what people see.
    pub fitted: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Playhead {
    frame: u32,
    width: f32,
    step: f32,
}

impl TimelineView {
    /// An explicit Go to Frame also reveals the frame when a pan hid it
    /// and the requested number is still the current one.
    pub(crate) fn reveal_current(&mut self) {
        self.seen = None;
    }

    /// The narrowest a frame gets.
    pub const MIN_STEP: f32 = 4.0;
    /// The widest a frame gets.
    pub const MAX_STEP: f32 = 60.0;
    /// How many frames before the first the view may show at most (and
    /// never more than a third of what shows), as Clip Studio Paint's
    /// ruler goes on left of frame 1 (numbered 0, -1 and on, shaded):
    /// room to drag the playback range's first handle to the very start.
    pub const BEFORE: f32 = 10.0;

    /// Points per frame: the zoom people chose, or `length` frames fitting
    /// `width`.
    #[must_use]
    pub fn step(&self, width: f32, length: u32) -> f32 {
        self.step
            .unwrap_or_else(|| ((width - 8.0) / length.max(1) as f32).clamp(10.0, 26.0))
    }

    /// Zooms from `step` by `factor`, keeping the frame `at` points right of
    /// the frames' left edge under the pointer. Returns the new step.
    pub fn zoom_at(&mut self, step: f32, at: f32, factor: f32) -> f32 {
        let anchor = self.first + at / step;
        let zoomed = (step * factor).clamp(Self::MIN_STEP, Self::MAX_STEP);
        self.step = Some(zoomed);
        self.first = anchor - at / zoomed;
        zoomed
    }

    /// Moves the frames `points` to the right (earlier frames come in).
    pub fn pan(&mut self, points: f32, step: f32) {
        self.first -= points / step.max(f32::EPSILON);
    }

    /// Moves the tracks `points` down (the ones above come in).
    pub fn scroll(&mut self, points: f32) {
        self.down -= points;
    }

    /// The wheel over the frames, as Clip Studio Paint takes it: `delta`
    /// zooms around `at` (points from the frames' left edge), with Shift
    /// it pans and with Alt it scrolls the tracks. Returns the step.
    pub fn wheel(&mut self, step: f32, at: f32, delta: egui::Vec2, shift: bool, alt: bool) -> f32 {
        if alt && delta.y != 0.0 {
            self.scroll(delta.y);
            step
        } else if shift {
            self.pan(delta.x + delta.y, step);
            step
        } else if delta.y + delta.x != 0.0 {
            let zoomed = self.zoom_at(step, at, ((delta.y + delta.x) * 0.004).exp());
            // The wheel explicitly focuses the frame under the pointer.
            // Preserve that anchor unless the frame or pane changed too.
            if let Some(seen) = &mut self.seen {
                seen.step = zoomed;
            }
            zoomed
        } else {
            step
        }
    }

    /// Keeps the view on the timeline (and the few frames before it) and
    /// its tracks. Check the playhead after a step, resize or toolbar
    /// zoom, leaving deliberate pans alone on a stable view. `width` and
    /// `visible` are the frames' width and the tracks' height, `content`
    /// the height of every track. Returns how many frames show.
    pub fn settle(
        &mut self,
        frame: u32,
        length: u32,
        width: f32,
        step: f32,
        content: f32,
        visible: f32,
    ) -> u32 {
        let shown = ((width / step).ceil() as u32).max(1);
        let most = length.saturating_sub(shown.saturating_sub(1)) as f32;
        // Never so far left that the frames leave most of the width.
        let before = Self::BEFORE.min((shown as f32 / 3.0).floor().max(1.0));
        self.first = self.first.clamp(-before, most);
        let current = Playhead { frame, width, step };
        if self.seen.replace(current) != Some(current) {
            // A partial last frame, a fractional pan or the lead-in before
            // frame one can put the bar outside the actual visible span.
            let x = (frame as f32 - self.first) * step;
            if x < 0.0 || x + step > width {
                let start = frame.saturating_sub(shown.saturating_sub(4));
                self.first = (start as f32).min(most);
            }
        }
        self.down = self.down.clamp(0.0, (content - visible).max(0.0));
        shown
    }
}

/// The number can be wider than its frame. Slide only its tab inward at
/// the right edge. A frame deliberately panned away has no floating tab.
pub(super) fn playhead_tab(ruler: Rect, x: f32, width: f32) -> Option<Rect> {
    if !(ruler.left()..ruler.right()).contains(&x) {
        return None;
    }
    let width = width.min(ruler.width());
    let left = x.min(ruler.right() - width);
    Some(Rect::from_min_max(
        pos2(left, ruler.center().y),
        pos2(left + width, ruler.bottom()),
    ))
}

/// The Timeline's scrollbars, as Clip Studio Paint's: along the bottom of
/// `rows` (the frames under the ruler) when not every frame shows, and
/// along its right edge when not every track does. `frames` is the
/// timeline's length and how many frames show; `heights` every track's
/// height and how much of it shows.
pub(super) fn timeline_scrollbars(
    ui: &Ui,
    view: &mut TimelineView,
    rows: Rect,
    (length, shown): (u32, u32),
    (content, visible): (f32, f32),
    theme: &Theme,
) {
    const THICK: f32 = sue_wm::ui::SCROLL_BAR_WIDTH;
    // The least length of a thumb: an icon button's side.
    let least = sue_wm::ui::Density::Compact.icon_button();
    let tall = content > visible + 0.5;
    let painter = ui.painter().with_clip_rect(rows);
    let bar = |track: Rect, thumb: Rect, id: &str| {
        let response = ui.interact(track, ui.scope_id().with(id), Sense::drag());
        painter.rect_filled(track, CornerRadius::ZERO, theme.surface(0));
        let lit = response.hovered() || response.dragged();
        // A square thumb, a step of the spacing scale inside its track.
        painter.rect_filled(
            sue_wm::ui::snap_rect(thumb.shrink(theme.space(Space::P2))),
            CornerRadius::ZERO,
            if lit { theme.text } else { theme.text_muted() },
        );
        response.drag_delta()
    };
    let corner = if tall { THICK } else { 0.0 };
    if length > shown {
        // Frames: the thumb shows the share of frames on screen.
        let span = length.saturating_sub(shown.saturating_sub(1)).max(1) as f32;
        let lane = Rect::from_min_max(
            pos2(rows.left(), rows.bottom() - THICK),
            pos2(rows.right() - corner, rows.bottom()),
        );
        let share = shown as f32 / length as f32;
        let (start, size, room) = thumb(lane.width(), share, view.first.max(0.0), span, least);
        let knob = Rect::from_x_y_ranges(
            (lane.left() + start)..=(lane.left() + start + size),
            lane.top()..=(lane.top() + THICK),
        );
        let dragged = bar(lane, knob, "timeline-hbar").x;
        if dragged != 0.0 {
            view.first = (view.first.max(0.0) + dragged * span / room).clamp(0.0, span);
        }
    }
    if tall {
        // Tracks: the thumb shows the share of their height on screen.
        let span = (content - visible).max(1.0);
        let lane = Rect::from_min_max(
            pos2(rows.right() - THICK, rows.top()),
            pos2(rows.right(), rows.bottom() - THICK),
        );
        let (start, size, room) = thumb(lane.height(), visible / content, view.down, span, least);
        let knob = Rect::from_x_y_ranges(
            lane.left()..=(lane.left() + THICK),
            (lane.top() + start)..=(lane.top() + start + size),
        );
        let dragged = bar(lane, knob, "timeline-vbar").y;
        view.down = (view.down + dragged * span / room).clamp(0.0, span);
    }
}

/// Where a scrollbar thumb sits on a lane `length` long when it stands for
/// `share` of the content and the view is `offset` into a scroll range of
/// `span`, the thumb never shorter than `least`. Answers the thumb's
/// distance from the lane's start, its length, and how far it can travel.
fn thumb(length: f32, share: f32, offset: f32, span: f32, least: f32) -> (f32, f32, f32) {
    let size = (length * share).clamp(least, length.max(least));
    let travel = (length - size).max(1.0);
    (travel * offset / span, size, travel)
}

#[cfg(test)]
mod tests {
    use super::{TimelineView, playhead_tab};
    use egui::{Rect, pos2, vec2};

    #[test]
    fn rotation_and_split_resize_follow_the_same_frame_once() {
        let mut view = TimelineView::default();
        // Frame space in the landscape and portrait phone sheets.
        view.settle(39, 120, 444., 10., 400., 200.);
        assert_eq!(view.first, 0.);
        view.settle(39, 120, 145., 10., 400., 200.);
        assert!((0.0..=135.).contains(&((39. - view.first) * 10.)));
        view.pan(-400., 10.);
        let panned = view.first;
        assert!(panned > 39.);
        // The user can inspect other frames. A height change alone is
        // unrelated to the horizontal pan.
        view.settle(39, 120, 145., 10., 400., 180.);
        assert_eq!(view.first, panned);
        view.settle(39, 120, 504., 10., 400., 180.);
        assert!((0.0..=494.).contains(&((39. - view.first) * 10.)));
    }

    #[test]
    fn a_partial_frame_counts_even_if_the_number_of_columns_is_unchanged() {
        let mut view = TimelineView::default();
        view.settle(19, 120, 300., 10., 400., 200.);
        view.pan(97.5, 10.);
        let shown = view.settle(19, 120, 300., 10., 400., 200.);
        assert_eq!(view.first, -9.75);
        // Its right edge is at 297.5. Both widths round up to 30 frames.
        assert_eq!(view.settle(19, 120, 294., 10., 400., 200.), shown);
        assert!((0.0..=284.).contains(&((19. - view.first) * 10.)));
    }

    #[test]
    fn toolbar_zoom_follows_the_playhead_but_wheel_zoom_keeps_the_pointer_anchor() {
        let mut view = TimelineView::default();
        view.settle(25, 120, 300., 10., 400., 200.);
        let step = view.zoom_at(10., 0., 2.);
        view.settle(25, 120, 300., step, 400., 200.);
        assert!((0.0..=280.).contains(&((25. - view.first) * step)));

        let mut view = TimelineView::default();
        view.settle(0, 120, 300., 10., 400., 200.);
        let step = view.wheel(10., 60., vec2(0., 60.), false, false);
        view.settle(0, 120, 300., step, 400., 200.);
        assert!((view.first + 60. / step - 6.).abs() < 1e-3);
        view.settle(1, 120, 300., step, 400., 200.);
        assert!(view.first <= 1., "stepping resumes following");
    }

    #[test]
    fn number_tab_fits_at_the_right_edge_and_never_fakes_a_visible_frame() {
        let ruler = Rect::from_min_size(pos2(100., 20.), vec2(145., 66.));
        let tab = playhead_tab(ruler, 238., 44.).unwrap();
        assert_eq!(tab.right(), ruler.right());
        assert_eq!(tab.width(), 44.);
        assert_eq!(tab.top(), ruler.center().y);
        assert_eq!(playhead_tab(ruler, 124., 44.).unwrap().left(), 124.);
        assert!(playhead_tab(ruler, 99., 44.).is_none());
        assert!(playhead_tab(ruler, 245., 44.).is_none());
    }

    #[test]
    fn the_wheel_zooms_the_timeline_around_the_pointer() {
        let mut view = TimelineView {
            first: 10.0,
            ..TimelineView::default()
        };
        // 20 points a frame, the pointer 100 points in: frame 15 is there.
        let step = view.wheel(20.0, 100.0, vec2(0.0, 50.0), false, false);
        assert!(step > 20.0, "the wheel up zooms in: {step}");
        assert!(
            (view.first + 100.0 / step - 15.0).abs() < 1e-3,
            "frame 15 stays under the pointer"
        );
        let back = view.wheel(step, 100.0, vec2(0.0, -50.0), false, false);
        assert!((back - 20.0).abs() < 1e-3, "and out again: {back}");
        assert!((view.first - 10.0).abs() < 1e-3);
        // Never past its narrowest or widest.
        for _ in 0..40 {
            view.wheel(view.step.unwrap(), 0.0, vec2(0.0, 200.0), false, false);
        }
        assert_eq!(view.step, Some(TimelineView::MAX_STEP));
        for _ in 0..40 {
            view.wheel(view.step.unwrap(), 0.0, vec2(0.0, -200.0), false, false);
        }
        assert_eq!(view.step, Some(TimelineView::MIN_STEP));
    }

    #[test]
    fn shift_pans_alt_scrolls_and_drags_pan() {
        let mut view = TimelineView {
            first: 10.0,
            ..TimelineView::default()
        };
        // Shift and the wheel: egui hands it on as a sideways scroll.
        let step = view.wheel(20.0, 50.0, vec2(-40.0, 0.0), true, false);
        assert_eq!(step, 20.0, "no zoom");
        assert_eq!(view.first, 12.0, "two frames later");
        assert_eq!(view.step, None);
        // Alt and the wheel scroll the tracks.
        view.wheel(20.0, 50.0, vec2(0.0, -30.0), false, true);
        assert_eq!(view.down, 30.0);
        assert_eq!(view.first, 12.0);
        // A drag (Space or the middle button) moves the frames with it.
        view.pan(60.0, 20.0);
        view.scroll(10.0);
        assert_eq!((view.first, view.down), (9.0, 20.0));
    }

    #[test]
    fn the_view_stays_on_the_timeline_and_follows_the_frame() {
        let mut view = TimelineView::default();
        // 120 frames, 10 points each, 300 points wide: 30 show.
        let shown = view.settle(0, 120, 300.0, 10.0, 400.0, 200.0);
        assert_eq!(shown, 30);
        assert_eq!(view.first, 0.0);
        // Panned far to the left: no further than ten frames before the
        // first (a third of the 30 that show), as the ruler goes on left
        // of frame 1.
        view.pan(5000.0, 10.0);
        view.settle(0, 120, 300.0, 10.0, 400.0, 200.0);
        assert_eq!(view.first, -TimelineView::BEFORE);
        view.pan(-5000.0, 10.0);
        view.scroll(-5000.0);
        view.settle(0, 120, 300.0, 10.0, 400.0, 200.0);
        assert_eq!(view.first, 91.0, "no further than the last frames");
        assert_eq!(view.down, 200.0, "no further than the last track");
        // The frame moving out of view brings the view to it once.
        view.settle(40, 120, 300.0, 10.0, 400.0, 200.0);
        assert_eq!(view.first, 14.0);
        // Panning away from a frame that stays put keeps the pan.
        view.pan(-200.0, 10.0);
        view.settle(40, 120, 300.0, 10.0, 400.0, 200.0);
        assert_eq!(view.first, 34.0);
        // Everything fits: nothing to scroll.
        let mut view = TimelineView::default();
        view.scroll(-50.0);
        view.pan(30.0, 24.0);
        view.settle(0, 12, 300.0, 24.0, 100.0, 200.0);
        assert_eq!((view.first, view.down), (-1.25, 0.0), "only the pan");
        assert_eq!(view.step(300.0, 12), 24.333_334);
    }
}

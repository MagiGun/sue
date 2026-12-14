//! A pie: up to eight items in a ring around a point, each a round target
//! with its icon and its name under it, every one the same short way from
//! the middle. It is opened at the pointer by a key held down (or a
//! command), and an item is picked by its direction:
//!
//! - while the key is held, the item the pointer points toward from the
//!   middle lights up, however far out the pointer is, so a flick toward
//!   an item and letting go of the key runs it ([`pie_pick`]); the caller
//!   watches the key and asks [`pie_pick`] where it was let go;
//! - letting go in the middle (the dead zone) closes the pie;
//! - a press (mouse, pen or finger) on an item's part of the ring runs
//!   it, a press anywhere else closes;
//! - the keys 1 to 8 run the item of that number, Esc closes.
//!
//! The pie covers the whole window while it is open, so a press meant for
//! it never reaches what is under it. It has no motion: it is there on
//! the frame it opens and gone on the frame it closes. Where the pointer
//! is too near an edge for the whole ring, the ring moves in
//! ([`pie_center`]).

use egui::{Color32, Context, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2};

use super::{Radius, TextRole};
use crate::Theme;
use crate::icons::{self, Icon};

/// How far each item's middle is from the pie's middle, in points.
pub const PIE_RADIUS: f32 = 72.0;

/// How wide each item's round target is.
pub const PIE_TARGET: f32 = 40.0;

/// How far from the middle the pointer goes before it points at an item:
/// nearer than this, nothing is picked.
pub const PIE_DEAD: f32 = 24.0;

/// The most items a pie holds.
pub const PIE_ITEMS: usize = 8;

/// How wide an item's name may be under it before it is cut.
const NAME_WIDTH: f32 = 96.0;

/// How far a press may be from the middle and still be on an item's part
/// of the ring: past the targets' outer edge and their names.
pub const PIE_REACH: f32 = PIE_RADIUS + PIE_TARGET / 2.0 + 24.0;

/// How far a name's plate lies from its target's edge.
const NAME_GAP: f32 = 4.0;

/// How far the pie reaches from its middle across (the widest name beside
/// a side item) and up and down (a name over the top item or under the
/// bottom one): what [`pie_center`] keeps on screen.
const EXTENT: Vec2 = Vec2::new(
    PIE_RADIUS + PIE_TARGET / 2.0 + NAME_GAP + NAME_WIDTH + 8.0 + 2.0,
    PIE_REACH,
);

/// What an item shows in its target.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PieFace {
    /// An icon of Sue's set.
    Icon(Icon),
    /// A color swatch, such as a drawing color.
    Swatch(Color32),
    /// Nothing but its name's first letter.
    Letter,
}

/// One item of a pie.
#[derive(Clone, Debug, PartialEq)]
pub struct PieItem {
    /// What its target shows.
    pub face: PieFace,
    /// Its name, under its target.
    pub name: String,
    /// It can be picked.
    pub enabled: bool,
    /// It is on now (the tool out, the color in use).
    pub on: bool,
}

/// What happened to a pie this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PieResponse {
    /// The item lit up: the one the pointer points toward.
    pub hovered: Option<usize>,
    /// The item picked by a press or its number key: the caller runs it
    /// and closes the pie.
    pub picked: Option<usize>,
    /// Esc, or a press away from every item: the caller closes the pie.
    pub closed: bool,
}

/// Where a pie opened at `pointer` has its middle so the whole ring and
/// its names lie inside `screen`: the pointer itself where there is room,
/// moved in from an edge it is too near, the middle of `screen` where the
/// screen is smaller than the pie.
#[must_use]
pub fn pie_center(pointer: Pos2, screen: Rect) -> Pos2 {
    let along = |at: f32, low: f32, high: f32, extent: f32| {
        if high - low < extent * 2.0 {
            (low + high) / 2.0
        } else {
            at.clamp(low + extent, high - extent)
        }
    };
    pos2(
        along(pointer.x, screen.left(), screen.right(), EXTENT.x),
        along(pointer.y, screen.top(), screen.bottom(), EXTENT.y),
    )
}

/// The direction of item `index` of `count` from the middle, in radians
/// clockwise from straight up: the first item at the top, the others
/// round the ring evenly.
#[must_use]
pub fn pie_angle(index: usize, count: usize) -> f32 {
    std::f32::consts::TAU * index as f32 / count.max(1) as f32
}

/// Where the middle of item `index` of `count` is in a pie whose middle
/// is `center`.
#[must_use]
pub fn pie_item_center(center: Pos2, index: usize, count: usize) -> Pos2 {
    let angle = pie_angle(index, count);
    center + vec2(angle.sin(), -angle.cos()) * PIE_RADIUS
}

/// The item of `count` the pointer at `pointer` points toward from the
/// pie's middle `center`, however far out it is: each item owns the
/// slice of the ring around its direction. `None` in the dead zone
/// ([`PIE_DEAD`]) and for an empty pie.
#[must_use]
pub fn pie_pick(center: Pos2, pointer: Pos2, count: usize) -> Option<usize> {
    let away = pointer - center;
    if count == 0 || away.length() < PIE_DEAD {
        return None;
    }
    let angle = away.x.atan2(-away.y).rem_euclid(std::f32::consts::TAU);
    let slice = std::f32::consts::TAU / count as f32;
    Some(((angle + slice / 2.0) / slice).floor() as usize % count)
}

/// [`pie_pick`] for a press: only on the ring (out to [`PIE_REACH`]); a
/// press farther out picks nothing.
#[must_use]
pub fn pie_press(center: Pos2, pointer: Pos2, count: usize) -> Option<usize> {
    if (pointer - center).length() > PIE_REACH {
        return None;
    }
    pie_pick(center, pointer, count)
}

/// Where the plate of item `index` of `count`'s name goes, `size` large:
/// outward from its target, so no name lies over another item or name.
/// Beside the target for the items off to a side, over it for the top
/// item and under it for the bottom one.
#[must_use]
pub fn pie_name_rect(center: Pos2, index: usize, count: usize, size: Vec2) -> Rect {
    let middle = pie_item_center(center, index, count);
    let angle = pie_angle(index, count);
    let (across, down) = (angle.sin(), -angle.cos());
    let off = PIE_TARGET / 2.0 + NAME_GAP;
    if across.abs() > 0.3 {
        let x = if across > 0.0 {
            middle.x + off
        } else {
            middle.x - off - size.x
        };
        Rect::from_min_size(pos2(x, middle.y - size.y / 2.0), size)
    } else {
        let y = if down > 0.0 {
            middle.y + off
        } else {
            middle.y - off - size.y
        };
        Rect::from_min_size(pos2(middle.x - size.x / 2.0, y), size)
    }
}

/// The number keys that pick the items, 1 to 8.
const NUMBER_KEYS: [Key; PIE_ITEMS] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
];

/// Shows the pie `items` (the first [`PIE_ITEMS`]) around `center` over
/// everything. `held`: the key that opened it is still down, so the item
/// the pointer points toward lights up at any distance; otherwise only
/// on the ring. The caller keeps whether it is open, runs what was
/// picked and closes it.
pub fn pie(
    ctx: &Context,
    salt: impl std::hash::Hash + std::fmt::Debug,
    center: Pos2,
    items: &[PieItem],
    held: bool,
    theme: &Theme,
) -> PieResponse {
    let items = &items[..items.len().min(PIE_ITEMS)];
    let count = items.len();
    let id = Id::unique(("sue-wm-pie", salt));
    let screen = ctx.content_rect();
    let mut answer = PieResponse::default();
    // Its keys first, so nothing under it takes them.
    ctx.input_mut(|input| {
        if input.consume_key(Modifiers::NONE, Key::Escape) {
            answer.closed = true;
        }
        for (index, key) in NUMBER_KEYS.iter().enumerate().take(count) {
            if input.consume_key(Modifiers::NONE, *key) && items[index].enabled {
                answer.picked = Some(index);
            }
        }
    });
    let (pointer, pressed) = ctx.input(|input| {
        let pressed = input.events.iter().find_map(|event| match event {
            egui::Event::PointerButton {
                pos, pressed: true, ..
            } => Some(*pos),
            _ => None,
        });
        (input.pointer.latest_pos(), pressed)
    });
    answer.hovered = pointer
        .and_then(|at| {
            if held {
                pie_pick(center, at, count)
            } else {
                pie_press(center, at, count)
            }
        })
        .filter(|index| items[*index].enabled);
    if let Some(at) = pressed
        && answer.picked.is_none()
    {
        match pie_press(center, at, count).filter(|index| items[*index].enabled) {
            Some(index) => answer.picked = Some(index),
            None => answer.closed = true,
        }
    }
    egui::Area::new(id)
        .order(egui::Order::Tooltip)
        .fade_in(false)
        .fixed_pos(screen.min)
        .constrain(false)
        .interactable(true)
        .show(ctx, |ui| {
            // The whole window, so a press meant for the pie never lands
            // on what lies under it.
            let _ = ui.interact(screen, id.with("cover"), Sense::click_and_drag());
            ui.set_min_size(screen.size());
            paint(ui, id, center, items, answer.hovered, theme);
        });
    answer
}

/// Draws the pie: the dead zone's ring, then each item's target with its
/// face, and its name under it on a plate so it reads over any picture.
fn paint(
    ui: &egui::Ui,
    id: Id,
    center: Pos2,
    items: &[PieItem],
    hovered: Option<usize>,
    theme: &Theme,
) {
    let painter = ui.painter();
    let count = items.len();
    let plate = theme.surface(3);
    let edge = Stroke::new(theme.hairline().width, theme.border_strong_on(plate));
    painter.circle(center, PIE_DEAD, plate, edge);
    painter.circle_filled(center, 2.0, theme.text_muted());
    let caption = theme.text_font(TextRole::Caption);
    for (index, item) in items.iter().enumerate() {
        let middle = pie_item_center(center, index, count);
        let lit = hovered == Some(index);
        let fill = if lit { theme.fill_selected() } else { plate };
        let stroke = if lit || item.on {
            theme.selected_stroke()
        } else {
            edge
        };
        painter.circle(middle, PIE_TARGET / 2.0, fill, stroke);
        let ink = if item.enabled {
            theme.text
        } else {
            theme.text_disabled(fill)
        };
        let face = Rect::from_center_size(middle, Vec2::splat(20.0));
        match item.face {
            PieFace::Icon(icon) => icons::paint(painter, face, icon, ink),
            PieFace::Swatch(color) => {
                painter.rect(
                    face,
                    theme.radius(Radius::Xs),
                    color,
                    edge,
                    egui::StrokeKind::Inside,
                );
            }
            PieFace::Letter => {
                let letter: String = item.name.chars().take(1).collect();
                painter.text(
                    middle,
                    egui::Align2::CENTER_CENTER,
                    letter,
                    theme.text_font(TextRole::BodyStrong),
                    ink,
                );
            }
        }
        // The name outward of the target, cut to its room.
        let mut job = egui::text::LayoutJob::simple_singleline(
            item.name.clone(),
            caption.clone(),
            if item.enabled {
                theme.text
            } else {
                theme.text_disabled(plate)
            },
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(NAME_WIDTH);
        let galley = painter.layout_job(job);
        let name = pie_name_rect(center, index, count, galley.size() + vec2(8.0, 2.0));
        painter.rect_filled(name, theme.radius(Radius::Xs), plate);
        painter.galley(name.center() - galley.size() / 2.0, galley, theme.text);
        let response = ui.interact(
            Rect::from_center_size(middle, Vec2::splat(PIE_TARGET)),
            id.with(("pie-item", index)),
            Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, item.enabled, item.on, &item.name)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDDLE: Pos2 = Pos2::new(500.0, 400.0);

    #[test]
    fn the_pointer_picks_the_item_it_points_toward() {
        // Eight items: the first at the top, then clockwise.
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(0.0, -80.0), 8), Some(0));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, -80.0), 8), Some(1));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, 0.0), 8), Some(2));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(0.0, 80.0), 8), Some(4));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(-80.0, 0.0), 8), Some(6));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(-80.0, -80.0), 8), Some(7));
        // A slice reaches half way to its neighbours: 22 degrees off the
        // top is still the top item, 23 the next.
        let off = |degrees: f32| {
            let angle = degrees.to_radians();
            MIDDLE + vec2(angle.sin(), -angle.cos()) * 100.0
        };
        assert_eq!(pie_pick(MIDDLE, off(22.0), 8), Some(0));
        assert_eq!(pie_pick(MIDDLE, off(23.0), 8), Some(1));
        assert_eq!(pie_pick(MIDDLE, off(-22.0), 8), Some(0));
        assert_eq!(pie_pick(MIDDLE, off(-23.0), 8), Some(7));
        // Far out still picks (a flick), and fewer items share the ring.
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(900.0, 10.0), 8), Some(2));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, 0.0), 4), Some(1));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, 10.0), 3), Some(1));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(-80.0, 10.0), 3), Some(2));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, 0.0), 1), Some(0));
        assert_eq!(pie_pick(MIDDLE, MIDDLE + vec2(80.0, 0.0), 0), None);
        // Each item's middle points at itself.
        for count in 1..=PIE_ITEMS {
            for index in 0..count {
                let at = pie_item_center(MIDDLE, index, count);
                assert!(((at - MIDDLE).length() - PIE_RADIUS).abs() < 0.01);
                assert_eq!(pie_pick(MIDDLE, at, count), Some(index));
            }
        }
    }

    #[test]
    fn the_middle_picks_nothing_and_a_press_far_out_neither() {
        assert_eq!(pie_pick(MIDDLE, MIDDLE, 8), None);
        assert_eq!(
            pie_pick(MIDDLE, MIDDLE + vec2(PIE_DEAD - 1.0, 0.0), 8),
            None
        );
        assert_eq!(
            pie_pick(MIDDLE, MIDDLE + vec2(0.0, -(PIE_DEAD - 1.0)), 8),
            None
        );
        assert_eq!(
            pie_pick(MIDDLE, MIDDLE + vec2(PIE_DEAD + 1.0, 0.0), 8),
            Some(2)
        );
        // A press picks on the ring only.
        assert_eq!(
            pie_press(MIDDLE, MIDDLE + vec2(PIE_RADIUS, 0.0), 8),
            Some(2)
        );
        assert_eq!(
            pie_press(MIDDLE, MIDDLE + vec2(PIE_REACH - 1.0, 0.0), 8),
            Some(2)
        );
        assert_eq!(
            pie_press(MIDDLE, MIDDLE + vec2(PIE_REACH + 1.0, 0.0), 8),
            None
        );
        assert_eq!(pie_press(MIDDLE, MIDDLE + vec2(5.0, 5.0), 8), None);
    }

    #[test]
    fn the_pie_stays_on_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        let whole = |center: Pos2| {
            screen.contains_rect(Rect::from_center_size(center, EXTENT * 2.0).shrink(0.5))
        };
        // Room all round: at the pointer.
        assert_eq!(pie_center(pos2(640.0, 400.0), screen), pos2(640.0, 400.0));
        // Near each edge and corner: moved in just enough.
        for pointer in [
            pos2(0.0, 0.0),
            pos2(5.0, 400.0),
            pos2(1279.0, 400.0),
            pos2(640.0, 2.0),
            pos2(640.0, 799.0),
            pos2(1279.0, 799.0),
            pos2(-50.0, 900.0),
        ] {
            let center = pie_center(pointer, screen);
            assert!(whole(center), "{pointer:?} -> {center:?}");
        }
        let near = pie_center(pos2(10.0, 400.0), screen);
        assert_eq!(near, pos2(EXTENT.x, 400.0));
        // Every item and its widest name lies inside the extent kept on
        // screen, and no name lies over another name or another target.
        let center = pie_center(pos2(0.0, 0.0), screen);
        let widest = vec2(NAME_WIDTH + 8.0, 18.0);
        for count in 1..=PIE_ITEMS {
            let names: Vec<Rect> = (0..count)
                .map(|index| pie_name_rect(center, index, count, widest))
                .collect();
            for (index, name) in names.iter().enumerate() {
                assert!(screen.contains_rect(*name), "{count} {index}: {name:?}");
                for (other, rect) in names.iter().enumerate().filter(|(at, _)| *at != index) {
                    assert!(!name.intersects(*rect), "{count}: {index} over {other}");
                }
                for other in 0..count {
                    let target = pie_item_center(center, other, count);
                    let near = Rect::from_center_size(target, Vec2::splat(PIE_TARGET));
                    assert!(
                        !name.intersects(near),
                        "{count}: {index} over target {other}"
                    );
                }
            }
        }
        // A window smaller than the pie: its middle.
        let small = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 150.0));
        assert_eq!(pie_center(pos2(10.0, 10.0), small), pos2(100.0, 75.0));
    }
}

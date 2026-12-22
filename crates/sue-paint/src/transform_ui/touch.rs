//! Transform settings in the phone sheet. The sheet owns scrolling and
//! the docked bar owns Reset, Cancel and Apply.

use egui::{Align, Layout, Ui, vec2};
use sue_wm::Theme;
use sue_wm::ui::{self, Density, Space, TextRole, Tip};

use super::{
    Lattice, Pivot, TransformPrefs, TransformSession, caption, compact, interpolation_label,
};
use crate::transform::Interpolation;

pub(super) fn details(
    ui: &mut Ui,
    theme: &Theme,
    session: &mut TransformSession,
    prefs: &mut TransformPrefs,
) {
    // Five full rows, including the dial, fit a 320-point landscape
    // screen. Keep the same 44-point targets at either spacing.
    let tight = ui.ctx().content_rect().height() < 600.;
    let row = theme.space(if tight { Space::P4 } else { Space::P8 });
    ui.spacing_mut().item_spacing = vec2(theme.space(Space::P8), row);
    if session.mesh.is_some() {
        mesh(ui, theme, session, prefs);
    } else {
        mode(ui, theme, session);
        if !session.free {
            dimensions(ui, theme, session, prefs.keep_aspect);
            position(ui, theme, session);
        }
        if !session.mode.frees_corners() {
            pivot(ui, theme, session, prefs);
        }
        if !session.free {
            angle(ui, theme, session);
        }
    }
    if session.mesh.is_none() && !session.free {
        ui.columns(2, |cols| {
            let label = tr!("keep-aspect-ratio");
            let lock = ui::switch("touch-transform-aspect", &label, prefs.keep_aspect)
                .show(&mut cols[0], theme);
            if lock.clicked() {
                prefs.keep_aspect = !prefs.keep_aspect;
            }
            ui::tooltip(
                lock,
                &Tip::new(&label).help(&tr!("tp-keep-aspect-hint")),
                theme,
            );
            original(&mut cols[1], theme, prefs);
        });
    } else {
        original(ui, theme, prefs);
    }
    if session.mesh.is_none() {
        if session.vector_width().is_some() {
            compact::line_width(ui, theme, session);
        } else {
            interpolation(ui, theme, prefs);
        }
    }
}

fn original(ui: &mut Ui, theme: &Theme, prefs: &mut TransformPrefs) {
    if ui::switch(
        "touch-transform-original",
        &tr!("keep-original-image"),
        prefs.keep_original,
    )
    .show(ui, theme)
    .clicked()
    {
        prefs.keep_original = !prefs.keep_original;
    }
}

fn mode(ui: &mut Ui, theme: &Theme, session: &mut TransformSession) {
    let width = ui.available_width();
    let icons = 4. * Density::of(ui).icon_button();
    let remaining = width - icons - 4. * ui.spacing().item_spacing.x;
    if remaining >= 164. {
        ui.horizontal(|ui| {
            compact::choose_mode(ui, theme, session, Some(remaining));
            compact::orientation(ui, theme, session);
        });
    } else {
        compact::choose_mode(ui, theme, session, Some(width));
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = ((width - icons) / 3.).floor().max(0.);
            compact::orientation(ui, theme, session);
        });
    }
}

fn caption_width(ui: &Ui, theme: &Theme, label: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            label.to_owned(),
            theme.text_font(TextRole::Caption),
            theme.text_muted(),
        )
        .size()
        .x
        .ceil()
}

/// Use the same caption column for each related row. Once that leaves
/// too little room for the digits and the unit, put the label above.
fn named<R>(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    column: f32,
    minimum: f32,
    field: impl FnOnce(&mut Ui) -> R,
) -> R {
    if ui.available_width() < column + ui.spacing().item_spacing.x + minimum {
        caption(ui, label, theme);
        return field(ui);
    }
    ui.horizontal(|ui| {
        let size = vec2(column, Density::of(ui).control_height());
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(size);
            caption(ui, label, theme);
        });
        field(ui)
    })
    .inner
}

#[derive(Clone, Copy)]
enum Pair {
    Scale,
    Position,
    Grid,
}

impl Pair {
    /// Dragging a field should move by a useful amount per point even
    /// though a typed position can reach a hundred thousand pixels.
    fn edit(self, ui: &mut Ui, theme: &Theme, values: &mut [f64; 2]) -> Option<usize> {
        let (id, labels, suffix, range, places, speed) = match self {
            Self::Scale => (
                "scale",
                [tr!("width-2"), tr!("height-2")],
                " %",
                -2000.0..=2000.0,
                1,
                0.5,
            ),
            Self::Position => (
                "position",
                [tr!("position-x"), tr!("position-y")],
                " px",
                -100_000.0..=100_000.0,
                0,
                1.0,
            ),
            Self::Grid => (
                "grid",
                [tr!("mesh-points-across"), tr!("mesh-points-down")],
                "",
                2.0..=Lattice::MOST as f64,
                0,
                0.05,
            ),
        };
        let mut changed = None;
        // Keep the fields side by side even when just one translated
        // label is long enough to move both labels above their values.
        let column = labels
            .iter()
            .map(|name| caption_width(ui, theme, name))
            .fold(64., f32::max);
        ui.columns(2, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                let label = &labels[i];
                let field = named(col, theme, label, column, 108., |ui| {
                    ui::number_field(("touch-transform", id, i), &mut values[i])
                        .label(label)
                        .range(range.clone())
                        .decimals(places)
                        .speed(speed)
                        .suffix(suffix)
                        .width(ui.available_width())
                        .show(ui, theme)
                });
                if field.changed() {
                    changed = Some(i);
                }
            }
        });
        changed
    }
}

fn dimensions(ui: &mut Ui, theme: &Theme, session: &mut TransformSession, locked: bool) {
    let mut percent = session.scale.map(|n| f64::from(n) * 100.);
    if let Some(axis) = Pair::Scale.edit(ui, theme, &mut percent) {
        session.scale = resized(session.scale, axis, percent[axis], locked);
    }
}

/// Preserve a prior stretch and any flips. Bound the common multiplier
/// so a narrow image cannot send the other field outside its range.
fn resized(mut scale: [f32; 2], axis: usize, percent: f64, locked: bool) -> [f32; 2] {
    let next = (percent / 100.) as f32;
    if !locked || scale[axis] == 0. {
        if locked && scale[1 - axis] == 0. {
            scale[1 - axis] = next;
        }
        scale[axis] = next;
        return scale;
    }
    // Keep one tenth of a percent at zero. This keeps the ratio
    // recoverable when a drag passes through zero and flips the box.
    let next = if next == 0. {
        0.001_f32.copysign(scale[axis])
    } else {
        next
    };
    let limit = 20. / scale[0].abs().max(scale[1].abs());
    let factor = (next / scale[axis]).clamp(-limit, limit);
    scale.map(|value| value * factor)
}

fn position(ui: &mut Ui, theme: &Theme, session: &mut TransformSession) {
    let mut center = session.center.map(f64::from);
    if Pair::Position.edit(ui, theme, &mut center).is_some() {
        let next = center.map(|value| value as f32);
        if session.pivot == Pivot::Free {
            for (i, coordinate) in next.iter().enumerate() {
                session.pivot_at[i] += coordinate - session.center[i];
            }
        }
        session.center = next;
    }
}

fn pivot(ui: &mut Ui, theme: &Theme, session: &mut TransformSession, prefs: &mut TransformPrefs) {
    let label = tr!("center-of-rotation");
    let names = Pivot::LIST.map(Pivot::label);
    let mut choice = Pivot::LIST
        .iter()
        .position(|p| *p == session.pivot)
        .unwrap_or(4);
    let column = caption_width(ui, theme, &label).max(112.);
    let response = named(ui, theme, &label, column, 164., |ui| {
        ui::dropdown("touch-transform-pivot", &mut choice, &names)
            .label(&label)
            .width(ui.available_width())
            .show(ui, theme)
    });
    if response.changed() {
        let point = session.pivot_point();
        session.pivot = Pivot::LIST[choice];
        if session.pivot == Pivot::Free {
            session.pivot_at = point;
        } else {
            prefs.pivot = session.pivot;
        }
    }
    ui::tooltip(
        response,
        &Tip::new(&label).help(&tr!("center-of-rotation-help")),
        theme,
    );
}

fn angle(ui: &mut Ui, theme: &Theme, session: &mut TransformSession) {
    let mut degrees = f64::from(session.angle.to_degrees());
    let label = tr!("angle");
    let column = caption_width(ui, theme, &label).max(112.);
    let changed = named(ui, theme, &label, column, 164., |ui| {
        ui.horizontal(|ui| {
            let side = Density::of(ui).control_height();
            let place = ui.allocate_space(vec2(side, side)).1;
            let dial = ui::angle_dial("sue-paint-transform-bar-dial", &mut degrees)
                .id(egui::Id::unique("sue-paint-transform-bar-dial"))
                .wheel(false)
                .default_value(0.)
                .label(&label)
                .show_at(ui, place, theme);
            let field = ui::number_field("touch-transform-angle", &mut degrees)
                .range(-360.0..=360.0)
                .speed(0.5)
                .decimals(1)
                .suffix(&tr!("deg"))
                .label(&label)
                .width(ui.available_width())
                .show(ui, theme);
            dial.response.changed() || field.changed()
        })
        .inner
    });
    if changed {
        let by = (degrees as f32).to_radians() - session.angle;
        session.turn_about(
            session.pivot_point(),
            by,
            session.center,
            session.angle,
            session.quad(),
        );
    }
}

fn mesh(ui: &mut Ui, theme: &Theme, session: &mut TransformSession, prefs: &mut TransformPrefs) {
    let Some(grid) = &session.mesh else { return };
    ui.label(tr!("mesh-transformation"));
    let mut points = [grid.columns as f64, grid.rows as f64];
    if Pair::Grid.edit(ui, theme, &mut points).is_some() {
        let [columns, rows] = points.map(|value| value as usize);
        prefs.mesh = [columns, rows];
        session.mesh = Some(Lattice::over(session.rect, columns, rows));
    }
}

fn interpolation(ui: &mut Ui, theme: &Theme, prefs: &mut TransformPrefs) {
    let label = tr!("tp-interpolation");
    let names = Interpolation::ALL.map(interpolation_label);
    let mut choice = Interpolation::ALL
        .iter()
        .position(|v| *v == prefs.interpolation)
        .unwrap_or(1);
    let column = caption_width(ui, theme, &label).max(112.);
    let response = named(ui, theme, &label, column, 184., |ui| {
        ui::dropdown("touch-transform-interpolation", &mut choice, &names)
            .label(&label)
            .width(ui.available_width())
            .show(ui, theme)
    });
    if response.changed() {
        prefs.interpolation = Interpolation::ALL[choice];
    }
}

#[cfg(test)]
mod tests {
    use super::resized;

    #[test]
    fn touch_scale_edit_preserves_the_stretch_and_mirror_in_either_direction() {
        assert_eq!(resized([-2., 1.], 0, -300., true), [-3., 1.5]);
        assert_eq!(resized([-2., 1.], 1, 50., true), [-1., 0.5]);
        assert_eq!(resized([-2., 1.], 1, 50., false), [-2., 0.5]);
        assert_eq!(resized([0., 2.], 0, 50., true), [0.5, 2.]);
    }

    #[test]
    fn touch_scale_drag_keeps_the_ratio_at_the_limit_and_across_zero() {
        assert_eq!(resized([1., 4.], 0, 2000., true), [5., 20.]);
        let zero = resized([1., 4.], 0, 0., true);
        let flipped = resized(zero, 0, -50., true);
        assert!((flipped[0] + 0.5).abs() < 1e-5);
        assert!((flipped[1] + 2.).abs() < 1e-5);
    }
}

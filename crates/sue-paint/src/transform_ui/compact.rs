//! A short transform bar for narrow canvases, landscape phones and
//! touch layouts. Keep Apply and Cancel within reach while editing
//! numbers. The expanded panel uses the same fields as the wide bar.

use super::{Mode, TransformPrefs, TransformSession};
use egui::{Rect, Ui, Vec2};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, Tip};

pub(crate) fn needed(ui: &Ui, viewport: Rect) -> bool {
    Density::of(ui) == Density::Touch || viewport.width() < 850. || viewport.height() < 645.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Reset,
    Apply,
    Cancel,
    Delete,
}

/// The controls that differ between Transform and Puppet Warp.
pub(crate) enum Editing<'a> {
    Box(&'a mut TransformSession, &'a mut TransformPrefs),
    Pins(usize, bool),
}

fn icon(ui: &mut Ui, theme: &Theme, symbol: Icon, label: &str, selected: Option<bool>) -> bool {
    let button = ui::icon_button(("compact-transform", label), symbol, label);
    let button = if let Some(on) = selected {
        button.selected(on)
    } else {
        button
    };
    let response = button.show(ui, theme);
    if symbol == Icon::Settings {
        crate::launchers::note_mark(ui.ctx(), "transform.settings", response.rect.center());
    }
    ui::tooltip(response, &Tip::new(label), theme).clicked()
}

pub(super) fn choose_mode(
    ui: &mut Ui,
    theme: &Theme,
    session: &mut TransformSession,
    width: Option<f32>,
) {
    let names: Vec<String> = Mode::ALL.iter().map(|m| m.label()).collect();
    let mut chosen = Mode::ALL
        .iter()
        .position(|mode| *mode == session.mode)
        .unwrap_or(0);
    let label = tr!("transform-mode");
    let choose = ui::dropdown("sue-paint-transform-mode", &mut chosen, &names).label(&label);
    let choose = match width {
        Some(w) => choose.width(w),
        None => choose,
    };
    let response = choose.show(ui, theme);
    if response.changed() {
        let quad = session.quad();
        session.mode = Mode::ALL[chosen];
        if session.mode.frees_corners() && !session.free {
            session.free = true;
            session.corners = quad;
        } else if !session.mode.frees_corners() && session.free {
            // Visiting a corner mode alone did not distort the box.
            // Keep edited quads intact until the user chooses Reset.
            let [w, h] = session.box_size();
            let normal =
                super::transform::rotated(session.center, w, h, session.scale, session.angle);
            if session.corners == normal {
                session.free = false;
            }
        }
    }
    ui::tooltip(response, &Tip::new(&label), theme);
}

/// Returns the chosen action and whether to show the full settings below.
pub(crate) fn row(
    ui: &mut Ui,
    viewport: Rect,
    theme: &Theme,
    editing: Editing<'_>,
) -> (Option<Action>, bool) {
    // Setting this after the row would reset egui's vertical cursor to
    // the top and paint the settings over OK and Cancel.
    ui.set_max_height((viewport.height() - theme.space(Space::P16)).max(80.));
    let key = ui.scope_id().with("precise-transform");
    let mut expanded = ui.data(|data| data.get_temp::<bool>(key)).unwrap_or(false);
    let room = (viewport.width() - theme.space(Space::P32)).max(90.);
    let side = Density::of(ui).icon_button();
    let gap = theme.space(Space::P4);
    let step = side + gap;
    let reset = room >= 4. * step + 96. || expanded;
    let named = room >= 530.;
    let buttons = if named {
        3. * 84. + step
    } else {
        step * (3. + if reset { 1. } else { 0. })
    };
    let leading = (room - buttons).min(165.);
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        if leading >= side {
            match editing {
                Editing::Box(session, prefs) => {
                    if let Some(mesh) = &session.mesh {
                        let label =
                            tr!("mesh-dimensions", columns = mesh.columns, rows = mesh.rows);
                        if leading > 108. {
                            if ui::button("mesh-grid-choice", &label)
                                .icon(Icon::ViewGrid)
                                .show(ui, theme)
                                .clicked()
                            {
                                expanded = !expanded;
                            }
                        } else if icon(ui, theme, Icon::ViewGrid, &label, None) {
                            expanded = !expanded;
                        }
                    } else {
                        choose_mode(ui, theme, session, Some(leading));
                        if !session.mode.frees_corners() && room >= buttons + leading + step + gap {
                            let name = tr!("keep-aspect-ratio");
                            let toggle = if room >= buttons + leading + step + 175. {
                                let response =
                                    ui::switch("compact-lock-aspect", &name, prefs.keep_aspect)
                                        .show(ui, theme);
                                ui::tooltip(response, &Tip::new(&name).shortcut("Shift"), theme)
                                    .clicked()
                            } else {
                                icon(ui, theme, Icon::Aspect, &name, Some(prefs.keep_aspect))
                            };
                            if toggle {
                                prefs.keep_aspect = !prefs.keep_aspect;
                            }
                        }
                    }
                    if room >= buttons + leading + step * 2. + gap
                        && icon(
                            ui,
                            theme,
                            Icon::Duplicate,
                            &tr!("keep-original-image"),
                            Some(prefs.keep_original),
                        )
                    {
                        prefs.keep_original = !prefs.keep_original;
                    }
                }
                Editing::Pins(count, picked) => {
                    if leading >= 124. {
                        ui.label(match count {
                            0 if named => tr!("click-to-put-pins"),
                            0 => tr!("placed-pins"),
                            1 => tr!("n-1-pin"),
                            n => tr!("pins", count = n),
                        });
                    }
                    if picked
                        && room >= buttons + step + (if leading >= 124. { 104. } else { 0. })
                        && icon(ui, theme, Icon::Delete, &tr!("delete-picked-pins"), None)
                    {
                        action = Some(Action::Delete);
                    }
                }
            }
        }
        if icon(
            ui,
            theme,
            Icon::Settings,
            &tr!("transform-details"),
            Some(expanded),
        ) {
            expanded = !expanded;
        }
        for (which, symbol, label) in [
            (Action::Reset, Icon::Reset, tr!("reset")),
            (Action::Cancel, Icon::Cancel, tr!("cancel")),
            (Action::Apply, Icon::Confirm, tr!("ok")),
        ] {
            if which == Action::Reset && !reset {
                continue;
            }
            let pressed = if named {
                let button = ui::button(("transform-action", &label), &label);
                let button = if which == Action::Apply {
                    button.primary()
                } else {
                    button
                };
                button.show(ui, theme).clicked()
            } else {
                icon(ui, theme, symbol, &label, None)
            };
            if pressed {
                action = Some(which);
            }
        }
    });
    ui.data_mut(|data| data.insert_temp(key, expanded && action.is_none()));
    (action, expanded)
}

/// Wrap whole controls together with their captions, at word boundaries.
pub(crate) fn reserve(ui: &mut Ui, theme: &Theme, name: &str, extra: f32) {
    let words = ui
        .painter()
        .layout_no_wrap(
            name.to_owned(),
            theme.text_font(ui::TextRole::Body),
            theme.text,
        )
        .size()
        .x;
    let remaining = ui.available_size_before_wrap().x;
    if remaining < words + extra && remaining < ui.max_rect().width() - 1. {
        ui.end_row();
    }
}

pub(crate) fn details(ui: &mut Ui, viewport: Rect, theme: &Theme, inner: impl FnOnce(&mut Ui)) {
    let width = (viewport.width() - theme.space(Space::P32)).clamp(116., 650.);
    ui.set_width(width);
    // The area was measured with just the collapsed row. Reserve a
    // finite viewport for the first expanded frame, then shrink to fit.
    let height = (viewport.height() * 0.5).clamp(60., 250.);
    ui::ScrollView::vertical("transform-precise-scroll")
        .auto_shrink(false, true)
        .max_height(height)
        .min_scrolled_height(height)
        .show(ui, theme, inner);
}

/// A single, stationary row in a touch workspace. Settings, reset,
/// cancel and apply stay under the same fingers as the preview changes.
pub(crate) fn docked(
    ui: &mut Ui,
    theme: &Theme,
    band: &mut crate::launchers::touch::Band,
    editing: Editing<'_>,
) -> Option<Action> {
    use crate::launchers::{Button, Slot};
    let mut entries = vec![
        Button::own(
            "transform.settings",
            Icon::Settings,
            tr!("transform-details"),
        )
        .lit(band.details),
        Button::own("transform.reset", Icon::Reset, tr!("reset")),
    ];
    let mut toggle = None;
    let mut selected_pin = false;
    match editing {
        Editing::Pins(_, picked) => {
            selected_pin = picked;
            let mut delete =
                Button::own("transform.delete", Icon::Delete, tr!("delete-picked-pins"));
            delete.enabled = picked;
            entries.push(delete);
        }
        Editing::Box(session, prefs) => {
            if session.mesh.is_none() && !session.mode.frees_corners() {
                entries.push(
                    Button::own("transform.aspect", Icon::Aspect, tr!("keep-aspect-ratio"))
                        .lit(prefs.keep_aspect),
                );
                toggle = Some(&mut prefs.keep_aspect);
            } else {
                entries.push(
                    Button::own(
                        "transform.original",
                        Icon::Duplicate,
                        tr!("keep-original-image"),
                    )
                    .lit(prefs.keep_original),
                );
                toggle = Some(&mut prefs.keep_original);
            }
        }
    }
    entries.push(Button::own("transform.cancel", Icon::Cancel, tr!("cancel")));
    entries.push(Button::own("transform.ok", Icon::Confirm, tr!("ok")));
    let slots = entries.into_iter().map(Slot::Button).collect::<Vec<_>>();
    let clicked = band.show(ui, &slots, theme);
    match clicked.as_deref()? {
        "launcher.transform.reset" => Some(Action::Reset),
        "launcher.transform.cancel" => Some(Action::Cancel),
        "launcher.transform.ok" => Some(Action::Apply),
        "launcher.transform.delete" if selected_pin => Some(Action::Delete),
        "launcher.transform.settings" => {
            band.details = !band.details;
            None
        }
        "launcher.transform.aspect" | "launcher.transform.original" => {
            if let Some(toggle) = toggle {
                *toggle = !*toggle;
            }
            None
        }
        _ => None,
    }
}

/// A touch sheet or the desktop's floating property bar. The fields and
/// their actions are shared so both work on precisely the same session.
pub(crate) fn host(
    ui: &Ui,
    viewport: Rect,
    theme: &Theme,
    id: egui::Id,
    frame: egui::Frame,
    band: Option<&mut crate::launchers::touch::Band>,
    body: impl FnOnce(&mut Ui),
) -> Option<Action> {
    let mut result = None;
    if let Some(band) = band {
        let close = band.sheet(ui, theme, &tr!("transform-details"), |ui| {
            // Keep the confirmation outside the scroller so it stays
            // visible above the keyboard and after a rotation.
            let full = ui.available_rect_before_wrap();
            let bottom = full.bottom();
            let height = Density::Touch.control_height();
            let gap = theme.space(Space::P4);
            let mut space = full;
            space.max.y = (bottom - height - gap).max(space.top());
            let mut form = ui.new_child(egui::UiBuilder::new().max_rect(space));
            form.set_clip_rect(space.intersect(ui.clip_rect()));
            ui::ScrollView::vertical((id, "values"))
                .min_scrolled_height(0.)
                .show(&mut form, theme, body);
            let mut no = full;
            no.min.y = bottom - height;
            no.max.x = full.center().x - gap;
            let yes = no.translate(Vec2::new(no.width() + gap * 2., 0.));
            if ui::button((id, "cancel"), &tr!("cancel"))
                .show_at(ui, no, theme)
                .clicked()
            {
                result = Some(Action::Cancel);
            }
            if ui::button((id, "finish"), &tr!("done"))
                .primary()
                .show_at(ui, yes, theme)
                .clicked()
            {
                result = Some(Action::Apply);
            }
        });
        if close || result.is_some() {
            band.details = false;
            ui.ctx().request_repaint();
        }
    } else {
        let shown = egui::Area::new(id)
            .fade_in(false)
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(viewport.center_top() + Vec2::Y * theme.space(Space::P4))
            .constrain_to(viewport)
            .show(ui.ctx(), |ui| frame.show(ui, body));
        crate::launchers::note(ui.ctx(), shown.response.rect);
    }
    result
}

pub(super) fn orientation(ui: &mut Ui, theme: &Theme, session: &mut TransformSession) {
    ui.horizontal(|ui| {
        for (key, symbol, label) in [
            ("flip-h", Icon::FlipHorizontal, tr!("flip-horizontal")),
            ("flip-v", Icon::FlipVertical, tr!("flip-vertical")),
            ("left", Icon::RotateLeft, tr!("rotate-90-degrees-left")),
            ("right", Icon::RotateRight, tr!("rotate-90-degrees-right")),
        ] {
            if icon(ui, theme, symbol, &label, None) {
                match key {
                    "flip-h" => session.flip(true),
                    "flip-v" => session.flip(false),
                    "left" => session.quarter_turn(false),
                    _ => session.quarter_turn(true),
                }
            }
        }
    });
}

/// The transform bar and the phone's details sheet use the same option.
pub(super) fn line_width(ui: &mut Ui, theme: &Theme, session: &mut TransformSession) {
    let Some(adjust) = session.vector_width() else {
        return;
    };
    let name = tr!("adjust-line-thickness-when-scaling");
    reserve(ui, theme, &name, 56.);
    if ui::switch("transform-adjust-line-width", &name, *adjust)
        .show(ui, theme)
        .clicked()
    {
        *adjust = !*adjust;
    }
}

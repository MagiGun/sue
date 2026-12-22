//! Tool Property for picked vector lines (the Object tool on a vector
//! layer): their colors, brush size, shape and recorded input, and how
//! the box round them works. A change shows on the lines while its
//! control is dragged and is kept as one step when it is let go; a hex
//! code typed recolors them as soon as it is whole.

use egui::Ui;
use sue_wm::ui::{
    Check, Density, Space, Tip, checkbox, dropdown, heading, segmented, slider, text_field, tooltip,
};
use sue_wm::{Theme, widgets};

use crate::canvas::lines::LineChange;
use crate::dialogs::note;
use crate::studio::SuePaint;
use crate::tools::Tool;
use crate::vector::{self, Restyle};

/// The tools whose sub tools offer a brush shape for lines.
const SHAPES_FROM: [Tool; 4] = [Tool::Pen, Tool::Pencil, Tool::Brush, Tool::Airbrush];

impl SuePaint {
    /// The Object tool's rows on a vector layer: the picked lines'
    /// settings, or how to pick them. `false` when the current layer is
    /// not a vector layer or the sub tool is not Object (its rows are
    /// another's).
    pub(super) fn line_properties(
        &mut self,
        ui: &mut Ui,
        arena: &sue_core::Arena,
        theme: &Theme,
    ) -> bool {
        if self.toolbox.current().mode != 0 {
            return false;
        }
        let Some(layer) = self
            .layer()
            .filter(|layer| vector::is_vector(arena, *layer))
        else {
            return false;
        };
        heading(ui, &tr!("editing-vector"), theme);
        // One width for the color and shape rows' labels, so their
        // controls line up. Mode keeps its own: its two segments are wide
        // and would push past a narrow palette.
        let width = label_width(
            ui,
            &[tr!("main-color"), tr!("sub-color"), tr!("brush-shape")],
            theme,
        );
        // Until release, geometry holds the pre-drag settings. Follow
        // the visible preview, including points just added to a curve.
        let picked = self.picked_on(layer).unwrap_or_default();
        let saved;
        let lines: &[vector::Line] = if picked.is_empty() {
            &[]
        } else if let Some(shown) = self.line_lines_shown.as_deref()
            && self
                .line_preview
                .as_ref()
                .is_some_and(|preview| preview.layer == layer)
        {
            shown
        } else {
            saved = vector::layer_lines(arena, layer);
            &saved
        };
        // Mode and Adjust line thickness when scaling: how the box works.
        let modes = [tr!("scale"), tr!("free-transform")];
        // On the palettes' grid: its two segments share the row's
        // controls, never wider than the palette.
        let row = sue_wm::ui::property_grid().row(ui, theme, &tr!("mode"));
        let strip = segmented(
            "sue-paint-lines-mode",
            &modes,
            Some(usize::from(self.line_free)),
        )
        .full_width()
        .show_at(ui, row.field(), theme);
        if let Some(chosen) = strip.picked {
            self.line_free = chosen == 1;
        }
        tooltip(
            strip.response,
            &Tip::new(&tr!("mode")).help(&tr!("lines-mode-hint")),
            theme,
        );
        // As wide as the palette, its long name cut short in a narrow one
        // rather than widening every row after it past the scroll area.
        let (place, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), Density::of(ui).row()),
            egui::Sense::hover(),
        );
        let thicken = checkbox(
            "sue-paint-lines-thicken",
            &tr!("adjust-line-thickness-when-scaling"),
            self.line_thicken,
        )
        .show_at(ui, place, theme);
        if thicken.clicked() {
            self.line_thicken = !self.line_thicken;
        }
        tooltip(
            thicken,
            &Tip::new(&tr!("adjust-line-thickness-when-scaling")),
            theme,
        );
        let shown: Vec<&vector::Line> = picked
            .iter()
            .filter_map(|index| lines.get(*index))
            .collect();
        let Some(first) = shown.first() else {
            ui.label(
                egui::RichText::new(tr!("pick-lines-hint"))
                    .font(theme.text_font(sue_wm::ui::TextRole::Caption))
                    .color(theme.text_muted()),
            );
            return true;
        };
        ui.label(
            egui::RichText::new(tr!("lines-picked", count = shown.len()))
                .font(theme.text_font(sue_wm::ui::TextRole::Caption))
                .color(theme.text_muted()),
        );
        if let Err(reason) = self.drawable(arena) {
            note(ui, &reason, theme);
            return true;
        }
        // A restyle repaints the layer. Never erase an unknown stroke
        // while replaying a selected neighbor.
        if !vector::can_replay(lines) {
            note(ui, &tr!("lines-cannot-replay"), theme);
            return true;
        }
        let mut change: Option<LineChange> = None;
        // Main and sub color: a swatch with the wheel, and the hex code.
        for (slot, name) in [(0, tr!("main-color")), (1, tr!("sub-color"))] {
            let rgb = first.colors[slot].map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
            // The code follows the lines unless it is being typed.
            let kept = egui::Id::unique(("sue-paint-lines-hex-field", slot));
            let typing = ui
                .data(|data| data.get_temp::<egui::Id>(kept))
                .is_some_and(|id| ui.memory(|memory| memory.has_focus(id)));
            if !typing && crate::color::parse_hex(&self.line_hex[slot]) != Some(rgb) {
                self.line_hex[slot] = crate::color::hex(rgb);
            }
            ui.horizontal(|ui| {
                row_label(ui, &name, width, theme);
                let mut rgba = [rgb[0], rgb[1], rgb[2], 255];
                let pick = sue_wm::color_button(
                    ui,
                    ("sue-paint-lines-color", slot),
                    &mut rgba,
                    false,
                    theme,
                );
                if pick.changed || pick.released {
                    let unit = crate::color::unit([rgba[0], rgba[1], rgba[2]]);
                    let restyle = if slot == 0 {
                        Restyle {
                            main: Some(unit),
                            ..Restyle::default()
                        }
                    } else {
                        Restyle {
                            sub: Some(unit),
                            ..Restyle::default()
                        }
                    };
                    change = Some(LineChange {
                        restyle,
                        keep: !pick.dragging,
                    });
                }
                let field = text_field(("sue-paint-lines-hex", slot), &mut self.line_hex[slot])
                    .label(&tr!("hex-code-of", name = name.clone()))
                    .show(ui, theme);
                ui.data_mut(|data| data.insert_temp(kept, field.id));
                // A whole code recolors the lines at once, as typed.
                if field.changed()
                    && let Some(code) = crate::color::parse_hex(&self.line_hex[slot])
                    && code != rgb
                {
                    let unit = crate::color::unit(code);
                    let restyle = if slot == 0 {
                        Restyle {
                            main: Some(unit),
                            ..Restyle::default()
                        }
                    } else {
                        Restyle {
                            sub: Some(unit),
                            ..Restyle::default()
                        }
                    };
                    change = Some(LineChange {
                        restyle,
                        keep: true,
                    });
                }
                tooltip(
                    field,
                    &Tip::new(&tr!("hex-code-of", name = name.clone())).help(&tr!("hex-code-hint")),
                    theme,
                );
            });
        }
        let use_drawing =
            sue_wm::ui::button("sue-paint-lines-drawing-color", &tr!("use-drawing-color"))
                .show(ui, theme);
        let use_drawing = tooltip(
            use_drawing,
            &Tip::new(&tr!("use-drawing-color")).help(&tr!("use-drawing-color-hint")),
            theme,
        );
        if use_drawing.clicked() {
            change = Some(LineChange {
                restyle: Restyle {
                    main: Some(crate::color::unit(self.drawing_color())),
                    ..Restyle::default()
                },
                keep: true,
            });
        }
        // Brush size: shown while dragged, kept when let go.
        let mut size = f64::from(first.tip.size);
        let response = slider("sue-paint-lines-size", &mut size, 0.5..=200.0)
            .label(&tr!("brush-size"))
            .logarithmic()
            .decimals(1)
            .show(ui, theme);
        if response.changed() || response.drag_stopped() {
            change = Some(LineChange {
                restyle: Restyle {
                    size: Some(size as f32),
                    ..Restyle::default()
                },
                keep: !response.dragged(),
            });
        }
        tooltip(response, &Tip::new(&tr!("brush-size")), theme);
        // Brush shape: a pen, pencil, brush or airbrush sub tool's brush,
        // each line keeping its size.
        let shapes: Vec<(String, crate::brush::Tip)> = SHAPES_FROM
            .iter()
            .flat_map(|tool| self.toolbox.subs(*tool).iter())
            .filter(|sub| !sub.tip.eraser)
            .map(|sub| (crate::localize(&sub.name), sub.tip))
            .collect();
        let mut names = vec![tr!("brush-shape-as-drawn")];
        names.extend(shapes.iter().map(|(name, _)| name.clone()));
        // The sub tool whose brush the first picked line has, if any.
        let mut chosen = shapes
            .iter()
            .position(|(_, tip)| {
                crate::brush::Tip {
                    size: first.tip.size,
                    eraser: first.tip.eraser,
                    ..*tip
                } == first.tip
            })
            .map_or(0, |at| at + 1);
        let was = chosen;
        ui.horizontal(|ui| {
            row_label(ui, &tr!("brush-shape"), width, theme);
            let response = dropdown("sue-paint-lines-shape", &mut chosen, &names)
                .label(&tr!("brush-shape"))
                .show(ui, theme);
            if response.changed()
                && chosen != was
                && let Some((_, tip)) = chosen.checked_sub(1).and_then(|at| shapes.get(at))
            {
                change = Some(LineChange {
                    restyle: Restyle {
                        shape: Some(*tip),
                        ..Restyle::default()
                    },
                    keep: true,
                });
            }
            tooltip(
                response,
                &Tip::new(&tr!("brush-shape")).help(&tr!("brush-shape-hint")),
                theme,
            );
        });
        let input = input_rows(ui, &shown, self.pen_curve, theme);
        if let Some(change) = change.or(input) {
            self.pending_lines = Some(change);
        }
        true
    }

    /// Fill up to vector path, for the Fill tool: a fill that looks at
    /// vector layers stops at their lines' middles, under the lines.
    /// It only matters when the fill looks at other layers, so it is
    /// greyed out while the sub tool refers to the editing layer alone.
    pub(super) fn vector_path_row(&mut self, ui: &mut Ui, theme: &Theme) {
        let others = self.toolbox.current().referred() != crate::fill::Refer::Editing;
        ui.add_enabled_ui(others, |ui| {
            let response = checkbox(
                "sue-paint-fill-vector-path",
                &tr!("fill-up-to-vector-path"),
                self.fill_vector_path,
            )
            .show(ui, theme);
            if response.clicked() {
                self.fill_vector_path = !self.fill_vector_path;
            }
            let hint = if others {
                tr!("fill-up-to-vector-path-hint")
            } else {
                tr!("fill-up-to-vector-path-off-hint")
            };
            tooltip(
                response,
                &Tip::new(&tr!("fill-up-to-vector-path")).help(&hint),
                theme,
            );
        });
    }

    /// Vector magnet, for the pen, pencil, brush and Figure tools: a line
    /// laid on a vector layer joins its ends to the ends of lines near
    /// them.
    pub(super) fn magnet_row(&mut self, ui: &mut Ui, theme: &Theme) {
        let response = checkbox(
            "sue-paint-vector-magnet",
            &tr!("vector-magnet"),
            self.vector_magnet,
        )
        .show(ui, theme);
        if response.clicked() {
            self.vector_magnet = !self.vector_magnet;
        }
        tooltip(
            response,
            &Tip::new(&tr!("vector-magnet")).help(&tr!("vector-magnet-hint")),
            theme,
        );
    }
}

/// Replay input changes go through the same preview and undo step as
/// brush size. A mixed selection leaves every ineligible line alone.
fn input_rows(
    ui: &mut Ui,
    shown: &[&vector::Line],
    current: sue_model::Response,
    theme: &Theme,
) -> Option<LineChange> {
    let mut recorded = shown.iter().filter_map(|line| line.recorded_input());
    let Some(first) = recorded.next() else {
        note(ui, &tr!("lines-no-input"), theme);
        return None;
    };
    let mut available = 1;
    let mut mixed_level = false;
    let mut by_speed = Check::from(first.by_speed);
    let mut flick = Check::from(first.flick);
    for input in recorded {
        available += 1;
        mixed_level |= input.stabilization != first.stabilization;
        if input.by_speed != first.by_speed {
            by_speed = Check::Mixed;
        }
        if input.flick != first.flick {
            flick = Check::Mixed;
        }
    }
    if available != shown.len() {
        note(
            ui,
            &tr!(
                "lines-recorded-count",
                count = available,
                picked = shown.len()
            ),
            theme,
        );
    }
    let mut change = None;
    let mut level = f64::from(first.stabilization.min(100));
    let label = tr!("stabilization");
    let row = sue_wm::ui::property_grid().row(ui, theme, &label);
    let response = slider("sue-paint-lines-stabilization", &mut level, 0.0..=100.0)
        .name(&label)
        .decimals(0)
        .step(1.0)
        .show_at(ui, row.field(), theme);
    if response.changed() {
        change = Some(LineChange {
            restyle: Restyle {
                stabilization: Some(level as u32),
                ..Restyle::default()
            },
            keep: !response.dragged(),
        });
    }
    tooltip(
        response,
        &Tip::new(&label).help(&tr!("lines-stabilization-help")),
        theme,
    );
    let label = tr!("adjust-by-speed");
    let speed = checkbox("sue-paint-lines-stabilization-speed", &label, by_speed).show(ui, theme);
    if speed.clicked() {
        change = Some(LineChange {
            restyle: Restyle {
                by_speed: Some(by_speed != Check::On),
                ..Restyle::default()
            },
            keep: true,
        });
    }
    tooltip(
        speed,
        &Tip::new(&label).help(&tr!("less-smoothing-as-pen-moves-faster")),
        theme,
    );
    let label = tr!("flick-into-a-point");
    let run_out = checkbox("sue-paint-lines-flick", &label, flick).show(ui, theme);
    if run_out.clicked() {
        change = Some(LineChange {
            restyle: Restyle {
                flick: Some(flick != Check::On),
                ..Restyle::default()
            },
            keep: true,
        });
    }
    tooltip(
        run_out,
        &Tip::new(&label).help(&tr!("lines-flick-help")),
        theme,
    );
    if mixed_level {
        note(ui, &tr!("lines-mixed-input"), theme);
    }

    let mut curves = shown.iter().filter_map(|line| line.pressure_curve());
    let Some(mut curve) = curves.next() else {
        note(ui, &tr!("lines-no-pressure"), theme);
        return change;
    };
    let pens = 1 + curves.clone().count();
    heading(ui, &tr!("lines-pressure-curve"), theme);
    if pens != shown.len() {
        note(
            ui,
            &tr!("lines-pressure-count", count = pens, picked = shown.len()),
            theme,
        );
    }
    let mixed = curves.any(|other| other != curve);
    let choices = [tr!("linear"), tr!("lines-current-pen")];
    let selected = if mixed {
        None
    } else if curve == sue_model::Response::LINEAR {
        Some(0)
    } else if curve == current {
        Some(1)
    } else {
        None
    };
    let strip = segmented("sue-paint-lines-curve-source", &choices, selected)
        .full_width()
        .show(ui, theme);
    tooltip(
        strip.response,
        &Tip::new(&tr!("lines-pressure-curve")).help(&tr!("lines-curve-help")),
        theme,
    );
    let side = (ui.available_width() - 52.0).clamp(60.0, theme.space(Space::P8) * 19.0);
    let edited = widgets::response_curve(
        ui,
        "sue-paint-lines-pressure-graph",
        &mut curve,
        side,
        widgets::CurveLabels::pressure(),
        theme,
    );
    if mixed {
        note(ui, &tr!("lines-mixed-curves"), theme);
    }
    if let Some(index) = strip.picked {
        curve = if index == 0 {
            sue_model::Response::LINEAR
        } else {
            current
        };
    }
    if edited || strip.picked.is_some() {
        change = Some(LineChange {
            restyle: Restyle {
                pressure_curve: Some(curve),
                ..Restyle::default()
            },
            keep: !ui.input(|input| input.pointer.any_down()),
        });
    }
    change
}

/// The widest of the row labels `names`, in points.
fn label_width(ui: &Ui, names: &[String], theme: &Theme) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    names
        .iter()
        .map(|name| {
            ui.painter()
                .layout_no_wrap(name.clone(), font.clone(), theme.muted)
                .size()
                .x
        })
        .fold(0.0, f32::max)
}

/// A row's label, muted, then room up to `width`, so the row's
/// controls start where the other rows' do.
fn row_label(ui: &mut Ui, text: &str, _width: f32, theme: &Theme) {
    super::name_cell(ui, text, theme);
}

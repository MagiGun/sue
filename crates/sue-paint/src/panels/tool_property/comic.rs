//! Tool Property for the comic tools: Frame Border and Balloon.

use egui::Ui;

use super::{Category, Rows};
use crate::tools::{BALLOON_PEN, ColorPick, FRAME_PEN, POLYLINE_FRAME, SubTool, THOUGHT_TAIL};

/// The Frame Border tool: how a panel is drawn or divided.
pub(super) fn frame_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    sub: &mut SubTool,
    defaults: [f32; 2],
) {
    if sub.mode == 1 {
        rows.choice_u8(
            ui,
            "frame-division-shape",
            Category::Operation,
            &tr!("frame-division-shape"),
            &mut sub.division_shape,
            &[tr!("name-straight-line"), tr!("polyline"), tr!("curve")],
        );
        rows.choice_u8(
            ui,
            "frame-division",
            Category::Operation,
            &tr!("frame-dividing-method"),
            &mut sub.kind,
            &[
                tr!("frame-divide-shared"),
                tr!("frame-divide-duplicate"),
                tr!("frame-divide-empty"),
            ],
        );
        rows.check(
            ui,
            "frame-use-preferences",
            Category::Operation,
            &tr!("use-frame-preferences"),
            Some(&tr!("frame-preferences-hint")),
            &mut sub.preference_gutters,
        );
        let mut shown = if sub.preference_gutters {
            defaults
        } else {
            sub.gutter
        };
        let mut change = false;
        for ((id, label), value) in [
            ("frame-gutter-across", tr!("pref-vertical-gutter")),
            ("frame-gutter-down", tr!("pref-horizontal-gutter")),
        ]
        .into_iter()
        .zip(&mut shown)
        {
            change |= rows.slider(
                ui,
                id,
                Category::Operation,
                label.trim_end_matches(':'),
                value,
                0.0..=500.0,
                &tr!("px"),
                false,
            );
        }
        if change {
            sub.gutter = shown;
            sub.preference_gutters = false;
        }
        if sub.division_shape == 0 {
            rows.hint(ui, &tr!("frame-cut-hint"));
        } else {
            rows.hint(ui, &tr!("frame-path-hint"));
        }
        return;
    }
    let mut add = u8::from(sub.new_layer);
    if rows.choice_u8(
        ui,
        "frame-add",
        Category::Operation,
        &tr!("how-to-add"),
        &mut add,
        &[tr!("add-to-frame-folder"), tr!("create-new-frame-folder")],
    ) {
        sub.new_layer = add == 1;
    }
    if sub.new_layer {
        rows.check(
            ui,
            "frame-create-raster",
            Category::Operation,
            &tr!("frame-create-raster"),
            None,
            &mut sub.frame_layers.raster,
        );
        rows.check(
            ui,
            "frame-fill-inside",
            Category::Operation,
            &tr!("frame-fill-inside"),
            None,
            &mut sub.frame_layers.fill,
        );
    }
    if sub.mode == 0 {
        rows.choice_u8(
            ui,
            "frame-figure",
            Category::Operation,
            &tr!("figure"),
            &mut sub.kind,
            &[tr!("rectangle"), tr!("ellipse"), tr!("name-polygon")],
        );
        if sub.kind == 2 {
            rows.slider_u32(
                ui,
                "frame-sides",
                Category::Operation,
                &tr!("frame-sides"),
                &mut sub.corners,
                3..=32,
            );
        }
        super::select::aspect_rows(ui, rows, &mut sub.aspect);
        rows.check(
            ui,
            "frame-adjust-angle",
            Category::Operation,
            &tr!("adjust-angle-after-fixed"),
            Some(&tr!("frame-adjust-angle-hint")),
            &mut sub.adjust_angle,
        );
    } else if sub.mode == POLYLINE_FRAME {
        rows.choice_u8(
            ui,
            "frame-curve",
            Category::Operation,
            &tr!("curve"),
            &mut sub.kind,
            &[tr!("name-straight-line"), tr!("smooth")],
        );
    }
    rows.check(
        ui,
        "frame-draw-border",
        Category::Operation,
        &tr!("draw-border"),
        Some(&tr!("draw-border-hint")),
        &mut sub.edge,
    );
    if sub.edge {
        rows.slider(
            ui,
            "frame-border-width",
            Category::BrushSize,
            &tr!("brush-size"),
            &mut sub.tip.size,
            1.0..=50.0,
            &tr!("px"),
            false,
        );
    }
    if sub.new_layer {
        rows.anti_aliasing(ui, "frame-anti-aliasing", &mut sub.tip.aa);
    }
    rows.hint(
        ui,
        &match sub.mode {
            POLYLINE_FRAME => tr!("click-corners-frame"),
            FRAME_PEN => tr!("draw-round-frame"),
            _ if sub.adjust_angle => tr!("frame-adjust-angle-hint"),
            _ => tr!("frame-drag-hint"),
        },
    );
}

/// The Balloon tool: its edge, line and fill colors, how a balloon is
/// added, and how a balloon or its tail is drawn.
pub(super) fn balloon_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    let tail = matches!(sub.mode, 1 | THOUGHT_TAIL);
    if !tail {
        let mut add = u8::from(sub.new_layer);
        if rows.choice_u8(
            ui,
            "balloon-how-to-add",
            Category::Operation,
            &tr!("how-to-add"),
            &mut add,
            &[tr!("add-to-selected-layer"), tr!("create-new-layer-2")],
        ) {
            sub.new_layer = add == 1;
        }
        rows.check(
            ui,
            "balloon-edge",
            Category::Ink,
            &tr!("balloon-edge"),
            Some(&tr!("balloon-edge-hint")),
            &mut sub.edge,
        );
    }
    if sub.edge || tail {
        rows.slider(
            ui,
            "balloon-line-width",
            Category::BrushSize,
            &tr!("line-width-2"),
            &mut sub.tip.size,
            1.0..=20.0,
            &tr!("px"),
            false,
        );
    }
    if !tail {
        if sub.edge {
            color_pick_row(
                ui,
                rows,
                "balloon-line-color",
                &tr!("line-color"),
                &mut sub.line_color,
            );
        }
        color_pick_row(
            ui,
            rows,
            "balloon-fill-color",
            &tr!("fill-color"),
            &mut sub.fill_color,
        );
    }
    rows.hint(
        ui,
        &match sub.mode {
            1 | THOUGHT_TAIL => tr!("drag-inside-balloon-where-tail-points"),
            BALLOON_PEN => tr!("draw-round-balloon"),
            _ => tr!("drag-to-draw-a-balloon"),
        },
    );
}

/// A color that is the main, the sub or one of the sub tool's own, with
/// a swatch to pick its own.
fn color_pick_row(ui: &mut Ui, rows: &mut Rows<'_>, id: &str, label: &str, pick: &mut ColorPick) {
    let names = super::names(&ColorPick::NAMES);
    let mut chosen = pick.index();
    if rows.choice(ui, id, Category::Ink, label, &mut chosen, &names) {
        let own = match *pick {
            ColorPick::Own(rgb) => rgb,
            ColorPick::Drawing => [0, 0, 0],
            ColorPick::Other => [255, 255, 255],
        };
        *pick = ColorPick::at(chosen, own);
    }
    if let ColorPick::Own(mut rgb) = *pick {
        rows.row(
            ui,
            &format!("{id}-own"),
            Category::Ink,
            |ui, theme, enabled| {
                ui.horizontal(|ui| {
                    super::name_cell(ui, &tr!("own-color"), theme);
                    ui.add_enabled_ui(enabled, |ui| {
                        ui.color_edit_button_srgb(&mut rgb)
                            .on_hover_text(tr!("own-color"));
                    });
                });
            },
        );
        *pick = ColorPick::Own(rgb);
    }
}

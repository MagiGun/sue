//! Tool Property for the tools that paint: the pens, pencils and
//! brushes, the airbrush, decoration, the eraser and the figure tools,
//! and the Blend tool beside them.

use egui::Ui;

use super::brush::{color_jitter, dynamic_row, starting_and_ending};
use super::shape;
use super::{Category, Rows};
use crate::brush_rows::BrushWork;
use crate::tools::{SubTool, Tool};
use sue_brush::pixel::PixelShape;

/// A painting tool's settings: its size, opacity, hardness and
/// anti-aliasing, its smoothing, then its tip.
/// Returns a command a row asks for (Register of the brush shapes).
pub(super) fn paint_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    tool: Tool,
    sub: &mut SubTool,
    work: &mut BrushWork,
) -> Option<&'static str> {
    if sub.brush_rows.pixel.is_some() {
        pixel_properties(ui, rows, sub);
        return None;
    }
    if tool == Tool::Eraser {
        // How it erases lines on vector layers.
        let names = super::names(&crate::vector::Erase::NAMES);
        rows.choice_u8(
            ui,
            "vector-erase",
            Category::Erase,
            &tr!("vector"),
            &mut sub.kind,
            &names,
        );
        shape::erase_rows(ui, rows, sub);
    }
    let tip = &mut sub.tip;
    let (mut screen_size, mut at_least_one) = (tip.screen_size, tip.at_least_one);
    dynamic_row(
        ui,
        rows,
        "brush-size",
        Category::BrushSize,
        &tr!("brush-size"),
        &mut tip.size,
        0.5..=1000.0,
        &tr!("px"),
        true,
        &mut tip.size_by,
        |ui, theme| {
            ui.separator();
            for (id, label, hint, value) in [
                (
                    "screen-size",
                    tr!("specify-by-size-on-screen"),
                    tr!("brush-looks-same-size-any-zoom"),
                    &mut screen_size,
                ),
                (
                    "at-least-one",
                    tr!("at-least-1-pixel"),
                    tr!("light-pressure-never-thins-line-below"),
                    &mut at_least_one,
                ),
            ] {
                if sue_wm::ui::checkbox(("sue-paint-size-option", id), &label, *value)
                    .show(ui, theme)
                    .on_hover_text(hint)
                    .clicked()
                {
                    *value = !*value;
                }
            }
        },
    );
    tip.screen_size = screen_size;
    tip.at_least_one = at_least_one;
    let mut opacity = tip.opacity * 100.0;
    if dynamic_row(
        ui,
        rows,
        "opacity",
        Category::Ink,
        &tr!("opacity"),
        &mut opacity,
        0.0..=100.0,
        " %",
        false,
        &mut tip.opacity_by,
        |_, _| {},
    ) {
        tip.opacity = opacity / 100.0;
    }
    if tool == Tool::Figure && sub.mode == crate::tools::LASSO_FILL {
        // How the fill mixes with what is under it.
        super::blend_mode_row(ui, rows, "lasso-fill-blend", &mut sub.blend);
    }
    let tip = &mut sub.tip;
    rows.percent(
        ui,
        "hardness",
        Category::Ink,
        &tr!("hardness"),
        &mut tip.hardness,
        0.0,
        100.0,
    );

    rows.anti_aliasing(ui, "anti-aliasing", &mut tip.aa);
    rows.slider_u32(
        ui,
        "stabilization",
        Category::Correction,
        &tr!("stabilization"),
        &mut sub.stabilization,
        0..=100,
    );
    rows.check(
        ui,
        "adjust-by-speed",
        Category::Correction,
        &tr!("adjust-by-speed"),
        Some(&tr!("less-smoothing-as-pen-moves-faster")),
        &mut sub.adjust_by_speed,
    );
    rows.slider_u32(
        ui,
        "post-correction",
        Category::Correction,
        &tr!("correction"),
        &mut sub.correction,
        0..=10,
    );
    rows.check(
        ui,
        "flick",
        Category::Correction,
        &tr!("flick-into-a-point"),
        Some(&tr!("quick-stroke-carries-along-pens-momentum")),
        &mut sub.flick,
    );
    // Clip Studio Paint 5.0's Smart Shape.
    rows.check(
        ui,
        "smart-shape",
        Category::Correction,
        &tr!("smart-shape"),
        Some(&tr!("smart-shape-hint")),
        &mut sub.smart_shape,
    );
    shape::correction_rows(ui, rows, sub);
    let mut command = None;
    let mut directional = false;
    if tool != Tool::Figure {
        command = shape::shape_rows(ui, rows, sub, work);
        directional = shape::tip_rows(ui, rows, sub, work);
    }
    tip_properties(ui, rows, sub, directional);
    if tool != Tool::Figure {
        stroke_response(ui, rows, sub);
    }
    // After Color mixing, which opens the mixing rows.
    shape::ink_rows(ui, rows, sub);
    if tool != Tool::Figure {
        shape::spray_rows(ui, rows, sub);
        shape::stroke_rows(ui, rows, sub);
        behaviour_properties(ui, rows, sub);
        shape::overflow_rows(ui, rows, tool, sub);
    }
    if tool == Tool::Figure {
        rows.hint(ui, &tr!("drag-canvas-draw-shape"));
    }
    command
}

/// The rows of a pixel tip: whole sizes, its shape and its corners. What
/// would soften a pixel has no row.
fn pixel_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    let Some(mut pixel) = sub.brush_rows.pixel else {
        return;
    };
    let mut size = sub.tip.size.round().max(1.0);
    if dynamic_row(
        ui,
        rows,
        "brush-size",
        Category::BrushSize,
        &tr!("brush-size"),
        &mut size,
        1.0..=64.0,
        &tr!("px"),
        false,
        &mut sub.tip.size_by,
        |_, _| {},
    ) {
        sub.tip.size = size.round();
    }
    let mut shape = match pixel.shape {
        PixelShape::Square => 0,
        PixelShape::Round => 1,
    };
    let shapes = [tr!("pixel-square"), tr!("pixel-round")];
    if rows.choice_u8(
        ui,
        "pixel-shape",
        Category::BrushShape,
        &tr!("brush-shape"),
        &mut shape,
        &shapes,
    ) {
        pixel.shape = [PixelShape::Square, PixelShape::Round][usize::from(shape.min(1))];
    }
    rows.check(
        ui,
        "pixel-perfect",
        Category::BrushShape,
        &tr!("pixel-perfect"),
        Some(&tr!("pixel-perfect-hint")),
        &mut pixel.perfect,
    );
    if pixel.shade {
        // It lays no color of its own.
        rows.hint(ui, &tr!("shade-hint"));
        sub.brush_rows.pixel = Some(pixel);
        return;
    }
    super::fill::mix_rows(ui, rows, &mut pixel.dither, sub.tool != Tool::Eraser);
    sub.brush_rows.pixel = Some(pixel);
    let mut opacity = sub.tip.opacity * 100.0;
    if dynamic_row(
        ui,
        rows,
        "opacity",
        Category::Ink,
        &tr!("opacity"),
        &mut opacity,
        0.0..=100.0,
        " %",
        false,
        &mut sub.tip.opacity_by,
        |_, _| {},
    ) {
        sub.tip.opacity = opacity / 100.0;
    }
    rows.slider_u32(
        ui,
        "stabilization",
        Category::Correction,
        &tr!("stabilization"),
        &mut sub.stabilization,
        0..=100,
    );
}

/// The speed scale is shared by the velocity curves and by-speed
/// tapers. Each taper minimum scales the pen's own value at that point.
fn stroke_response(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    let response = &mut sub.brush_rows.response;
    rows.check(
        ui,
        "stroke-preview",
        Category::Correction,
        &tr!("pref-stroke-preview"),
        Some(&tr!("stroke-preview-hint")),
        &mut response.stroke_preview,
    );
    rows.check(
        ui,
        "hold-lift",
        Category::StartEnd,
        &tr!("hold-lift"),
        Some(&tr!("hold-lift-hint")),
        &mut response.hold_lift,
    );
    rows.check(
        ui,
        "correct-velocity",
        Category::Stroke,
        &tr!("correct-velocity"),
        Some(&tr!("correct-velocity-hint")),
        &mut response.correct_velocity,
    );
    if sub.tip.size_by.velocity
        || sub.tip.opacity_by.velocity
        || sub
            .brush_rows
            .preset
            .as_ref()
            .is_some_and(|r| r.drivers.uses_speed())
        || sub.tip.taper_by_speed
        || response.correct_velocity
    {
        rows.slider(
            ui,
            "velocity-limit",
            Category::Stroke,
            &tr!("velocity-limit"),
            &mut response.full_speed,
            100.0..=10000.0,
            &tr!("velocity-unit"),
            true,
        );
    }
    if sub.tip.taper_size {
        rows.percent(
            ui,
            "taper-size-min",
            Category::StartEnd,
            &tr!("taper-size-min"),
            &mut response.size_min,
            0.0,
            100.0,
        );
    }
    if sub.tip.taper_opacity {
        rows.percent(
            ui,
            "taper-opacity-min",
            Category::StartEnd,
            &tr!("taper-opacity-min"),
            &mut response.opacity_min,
            0.0,
            100.0,
        );
    }
    let mut density = response.density_min.is_some();
    if rows.check(
        ui,
        "taper-density",
        Category::StartEnd,
        &tr!("taper-density"),
        None,
        &mut density,
    ) {
        response.density_min = density.then_some(0.0);
    }
    if let Some(minimum) = &mut response.density_min {
        rows.percent(
            ui,
            "taper-density-min",
            Category::StartEnd,
            &tr!("taper-density-min"),
            minimum,
            0.0,
            100.0,
        );
    }
}

/// The brush tip: its shape and how it turns and scatters, spacing, build
/// up, color mixing, paper grain, starting and ending, and color jitter.
fn tip_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool, directional: bool) {
    let tip = &mut sub.tip;
    if tip.shape != 0 {
        // Clip Studio Paint's Direction and Spray: how each shape turns
        // and how far it falls from the line.
        rows.check(
            ui,
            "ribbon",
            Category::BrushTip,
            &tr!("lay-as-a-ribbon"),
            Some(&tr!("the-shape-bends-along-the-whole-stroke")),
            &mut tip.ribbon,
        );
    }
    if tip.shape != 0 || directional {
        rows.check(
            ui,
            "follow-line",
            Category::BrushTip,
            &tr!("turn-along-the-line"),
            None,
            &mut tip.follow,
        );
        rows.check(
            ui,
            "follow-tilt",
            Category::BrushTip,
            &tr!("turn-with-pen-tilt"),
            Some(&tr!("a-flat-tip-turns-the-way-the-pen-leans")),
            &mut tip.follow_tilt,
        );
        rows.slider(
            ui,
            "tip-angle",
            Category::BrushTip,
            &tr!("angle-2"),
            &mut tip.angle,
            -180.0..=180.0,
            "\u{b0}",
            false,
        );
    }
    if tip.shape != 0 {
        rows.percent(
            ui,
            "scatter",
            Category::BrushTip,
            &tr!("scatter"),
            &mut tip.scatter,
            0.0,
            300.0,
        );
        rows.percent(
            ui,
            "size-jitter",
            Category::BrushTip,
            &tr!("size-jitter"),
            &mut tip.size_jitter,
            0.0,
            100.0,
        );
        rows.percent(
            ui,
            "turn-jitter",
            Category::BrushTip,
            &tr!("turn-jitter"),
            &mut tip.turn_jitter,
            0.0,
            100.0,
        );
    }
    if tip.dabbed() {
        rows.percent(
            ui,
            "spacing",
            Category::Stroke,
            &tr!("spacing"),
            &mut tip.spacing,
            1.0,
            200.0,
        );
    }
    rows.check(
        ui,
        "build-up",
        Category::Stroke,
        &tr!("build-up-airbrush"),
        None,
        &mut tip.build_up,
    );
    let mut fresh = crate::tools::brush_rows::Drivers::default();
    let drivers = sub
        .brush_rows
        .preset
        .as_mut()
        .map_or(&mut fresh, |r| &mut r.drivers);
    if super::brush::amount_row(ui, rows, "flow", &tr!("flow"), &mut tip.flow, drivers)
        && sub.brush_rows.preset.is_none()
    {
        let mut stored = crate::brush_rows::preset_rows_of(sub);
        stored.drivers = fresh;
        sub.brush_rows.preset = Some(stored);
    }
    let tip = &mut sub.tip;
    if !tip.eraser {
        rows.percent(
            ui,
            "color-mixing",
            Category::Ink,
            &tr!("color-mixing"),
            &mut tip.mix,
            0.0,
            100.0,
        );
    }
    let mut fresh = crate::tools::brush_rows::Drivers::default();
    let drivers = sub
        .brush_rows
        .preset
        .as_mut()
        .map_or(&mut fresh, |r| &mut r.drivers);
    if super::brush::amount_row(
        ui,
        rows,
        "paper-grain",
        &tr!("paper-grain"),
        &mut tip.grain,
        drivers,
    ) && sub.brush_rows.preset.is_none()
    {
        let mut stored = crate::brush_rows::preset_rows_of(sub);
        stored.drivers = fresh;
        sub.brush_rows.preset = Some(stored);
    }
    let tip = &mut sub.tip;
    starting_and_ending(ui, rows, tip);
    let stamps = tip.dabbed();
    color_jitter(ui, rows, &mut tip.jitter, stamps);
}

/// The paint behaviours a brush's text has no word for, set per sub tool
/// (`SubTool::behaviours`): the paper texture's choice and how it is
/// laid (full guide 00:31:45, FGV-27), the watercolor edge (00:12:49,
/// 00:32:23) and the dual brush (00:32:06, FGV-28).
fn behaviour_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    use sue_brush::paint::{DualBrush, DualMode, PaperChoice, TextureChoice, WatercolorEdge};
    use sue_brush::texture::{TextureMode, TextureSettings};
    let before = crate::canvas::engine::behaviours_of(sub);
    let mut b = before.clone();
    // The paper: none, one of Sue's own, a material registered for it
    // (full guide FGV-48), or a person's picture kept as it is.
    let papers = sue_brush::texture::BUILTIN;
    let own = crate::material_props::papers();
    let mut names = vec![tr!("texture-none")];
    names.extend(papers.iter().map(|name| paper_label(name)));
    names.extend(own.iter().map(|(name, _)| name.clone()));
    let picture = match b.texture.as_ref().map(|t| &t.paper) {
        Some(PaperChoice::Picture(hash)) if !own.iter().any(|(_, h)| h == hash) => Some(*hash),
        _ => None,
    };
    if picture.is_some() {
        names.push(tr!("texture-own-picture"));
    }
    let mut chosen = match b.texture.as_ref().map(|t| &t.paper) {
        None => 0,
        Some(PaperChoice::Builtin(name)) => papers
            .iter()
            .position(|found| found == name)
            .map_or(0, |at| at + 1),
        Some(PaperChoice::Picture(hash)) => own
            .iter()
            .position(|(_, h)| h == hash)
            .map_or(papers.len() + own.len() + 1, |at| papers.len() + 1 + at),
    };
    if rows.choice(
        ui,
        "texture-paper",
        Category::Texture,
        &tr!("texture"),
        &mut chosen,
        &names,
    ) {
        let settings = b
            .texture
            .as_ref()
            .map_or_else(TextureSettings::default, |t| t.settings);
        b.texture = match chosen {
            0 => None,
            at if at <= papers.len() => Some(TextureChoice {
                paper: PaperChoice::Builtin(papers[at - 1].to_owned()),
                settings,
            }),
            at if at <= papers.len() + own.len() => Some(TextureChoice {
                paper: PaperChoice::Picture(own[at - papers.len() - 1].1),
                settings,
            }),
            _ => b.texture.clone(),
        };
        // Choosing the first paper gives immediate feedback. A saved zero
        // stays at zero when the panel reopens or the next stroke starts.
        if before.texture.is_none() && b.texture.is_some() && sub.tip.grain == 0.0 {
            sub.tip.grain = 1.;
        }
    }
    if let Some(texture) = &mut b.texture {
        let s = &mut texture.settings;
        let mut scale = s.scale * 100.0;
        if rows.slider(
            ui,
            "texture-scale",
            Category::Texture,
            &tr!("texture-scale-ratio"),
            &mut scale,
            10.0..=400.0,
            " %",
            false,
        ) {
            s.scale = scale / 100.0;
        }
        rows.check(
            ui,
            "texture-follow-size",
            Category::Texture,
            &tr!("texture-follow-size"),
            Some(&tr!("texture-follow-size-hint")),
            &mut s.follow_size,
        );
        let wet = b.dry_medium.is_none()
            && matches!(&texture.paper, PaperChoice::Builtin(name)
                if matches!(name.as_str(), "cold-press" | "canvas"));
        let hint = if wet && s.wet_deposit {
            tr!("texture-wet-deposit-hint")
        } else {
            tr!("texture-vary-hint")
        };
        rows.check(
            ui,
            "texture-vary",
            Category::Texture,
            &tr!("texture-vary"),
            Some(&hint),
            &mut s.vary_stroke,
        );
        if s.vary_stroke && wet {
            rows.check(
                ui,
                "texture-wet-deposit",
                Category::Texture,
                &tr!("texture-wet-deposit"),
                Some(&tr!("texture-wet-deposit-hint")),
                &mut s.wet_deposit,
            );
        }
        if s.vary_stroke && matches!(&texture.paper, PaperChoice::Builtin(name) if name == "grain")
        {
            use sue_brush::texture::DryMedium;
            let mut labels = vec![tr!("brush-medium-grain")];
            labels.extend(DryMedium::ALL.map(|medium| match medium {
                DryMedium::Graphite => tr!("brush-medium-graphite"),
                DryMedium::Mechanical => tr!("brush-medium-mechanical"),
                DryMedium::Charcoal => tr!("brush-medium-charcoal"),
                DryMedium::Crayon => tr!("brush-medium-crayon"),
                DryMedium::Pastel => tr!("brush-medium-pastel"),
                DryMedium::Chalk => tr!("brush-medium-chalk"),
            }));
            let mut index = DryMedium::ALL
                .iter()
                .position(|m| Some(*m) == b.dry_medium)
                .map_or(0, |i| i + 1);
            if rows.choice(
                ui,
                "texture-medium",
                Category::Texture,
                &tr!("brush-medium"),
                &mut index,
                &labels,
            ) {
                b.dry_medium = index
                    .checked_sub(1)
                    .and_then(|i| DryMedium::ALL.get(i).copied());
            }
        }
        rows.slider(
            ui,
            "texture-rotation",
            Category::Texture,
            &tr!("texture-rotation-angle"),
            &mut s.rotation,
            -180.0..=180.0,
            "\u{b0}",
            false,
        );
        rows.percent(
            ui,
            "texture-brightness",
            Category::Texture,
            &tr!("texture-brightness"),
            &mut s.brightness,
            -100.0,
            100.0,
        );
        rows.percent(
            ui,
            "texture-contrast",
            Category::Texture,
            &tr!("texture-contrast"),
            &mut s.contrast,
            -100.0,
            100.0,
        );
        rows.check(
            ui,
            "texture-invert",
            Category::Texture,
            &tr!("texture-invert"),
            None,
            &mut s.invert,
        );
        rows.check(
            ui,
            "texture-emphasize",
            Category::Texture,
            &tr!("texture-emphasize-density"),
            Some(&tr!("texture-emphasize-density-hint")),
            &mut s.emphasize,
        );
        let modes = TextureMode::ALL;
        let labels: Vec<String> = modes.iter().map(|mode| texture_mode_label(*mode)).collect();
        let mut at = modes.iter().position(|mode| *mode == s.mode).unwrap_or(0);
        if rows.choice(
            ui,
            "texture-mode",
            Category::Texture,
            &tr!("texture-mode"),
            &mut at,
            &labels,
        ) {
            s.mode = modes[at];
        }
        rows.check(
            ui,
            "texture-per-dab",
            Category::Texture,
            &tr!("texture-apply-by-each-plot"),
            Some(&tr!("texture-apply-by-each-plot-hint")),
            &mut s.per_dab,
        );
    }
    // The watercolor edge.
    let mut edge_on = b.watercolor.is_some();
    if rows.check(
        ui,
        "watercolor-edge",
        Category::WatercolorEdge,
        &tr!("watercolor-edge"),
        Some(&tr!("watercolor-edge-hint")),
        &mut edge_on,
    ) {
        b.watercolor = edge_on.then(WatercolorEdge::default);
        b.edge_follows_size = false;
        b.vivid = None;
        b.pooling = 0.0;
    }
    if let Some(edge) = &mut b.watercolor {
        let use_color = !matches!(sub.tool, Tool::Eraser | Tool::Blend);
        if use_color {
            let mut style = usize::from(b.vivid.is_some());
            if rows.choice(
                ui,
                "watercolor-style",
                Category::WatercolorEdge,
                &tr!("watercolor-style"),
                &mut style,
                &[tr!("watercolor-standard"), tr!("watercolor-vivid")],
            ) {
                b.vivid = (style == 1).then(sue_brush::paint::VividEdge::default);
            }
        }
        if use_color && b.vivid.is_none() {
            rows.percent(
                ui,
                "watercolor-pooling",
                Category::WatercolorEdge,
                &tr!("watercolor-pooling-short"),
                &mut b.pooling,
                0.0,
                100.0,
            );
        }
        rows.check(
            ui,
            "watercolor-follow-size",
            Category::WatercolorEdge,
            &tr!("watercolor-follow-size"),
            Some(&tr!("watercolor-follow-size-hint")),
            &mut b.edge_follows_size,
        );
        rows.slider(
            ui,
            "watercolor-range",
            Category::WatercolorEdge,
            &tr!("watercolor-range"),
            &mut edge.range,
            0.0..=100.0,
            &tr!("px"),
            false,
        );
        if let Some(vivid) = &mut b.vivid {
            rows.percent(
                ui,
                "watercolor-strength",
                Category::WatercolorEdge,
                &tr!("strength"),
                &mut vivid.strength,
                0.0,
                100.0,
            );
            rows.percent(
                ui,
                "watercolor-vividness",
                Category::WatercolorEdge,
                &tr!("watercolor-vividness"),
                &mut vivid.vividness,
                0.0,
                100.0,
            );
        } else {
            rows.percent(
                ui,
                "watercolor-opacity",
                Category::WatercolorEdge,
                &tr!("watercolor-opacity"),
                &mut edge.opacity,
                0.0,
                100.0,
            );
            rows.percent(
                ui,
                "watercolor-darkness",
                Category::WatercolorEdge,
                &tr!("watercolor-darkness"),
                &mut edge.darkness,
                0.0,
                100.0,
            );
        }
        rows.slider(
            ui,
            "watercolor-blur",
            Category::WatercolorEdge,
            &tr!("watercolor-blurring-width"),
            &mut edge.blur,
            0.0..=20.0,
            &tr!("px"),
            false,
        );
        rows.check(
            ui,
            "watercolor-after",
            Category::WatercolorEdge,
            &tr!("watercolor-process-after-stroke"),
            Some(&tr!("watercolor-process-after-stroke-hint")),
            &mut edge.after_stroke,
        );
    }
    // Keep the sliders editable at the reference size even with a narrow tip.
    if b.edge_follows_size
        && matches!(
            rows.view,
            super::View::Detail { .. } | super::View::Property { .. }
        )
        && rows.draws("watercolor-follow-size", Category::WatercolorEdge)
    {
        let width = crate::brush_rows::preset_rows_of(sub).thickness;
        if let Some(edge) = b.effective_watercolor(sub.tip.size * width) {
            let text = tr!(
                "watercolor-current",
                range = format!("{:.2}", edge.range),
                blur = format!("{:.2}", edge.blur)
            );
            ui.label(super::small_text(rows.theme)(&text));
        }
    }
    // The dual brush: a second round tip the stroke is laid through.
    let mut dual_on = b.dual.is_some();
    if rows.check(
        ui,
        "dual-brush",
        Category::DualBrush,
        &tr!("dual-brush"),
        Some(&tr!("dual-brush-hint")),
        &mut dual_on,
    ) {
        b.dual = dual_on.then(DualBrush::default);
    }
    if let Some(dual) = &mut b.dual {
        let modes = DualMode::ALL;
        let labels: Vec<String> = modes.iter().map(|mode| dual_mode_label(*mode)).collect();
        let mut at = modes
            .iter()
            .position(|mode| *mode == dual.mode)
            .unwrap_or(0);
        if rows.choice(
            ui,
            "dual-mode",
            Category::DualBrush,
            &tr!("dual-brush-mode"),
            &mut at,
            &labels,
        ) {
            dual.mode = modes[at];
        }
        rows.check(
            ui,
            "dual-linked",
            Category::DualBrush,
            &tr!("dual-brush-link-to-main-size"),
            None,
            &mut dual.linked,
        );
        if dual.linked {
            rows.percent(
                ui,
                "dual-size",
                Category::DualBrush,
                &tr!("dual-brush-size"),
                &mut dual.size,
                1.0,
                200.0,
            );
        } else {
            rows.slider(
                ui,
                "dual-size",
                Category::DualBrush,
                &tr!("dual-brush-size"),
                &mut dual.size,
                0.5..=1000.0,
                &tr!("px"),
                true,
            );
        }
        rows.percent(
            ui,
            "dual-spacing",
            Category::DualBrush,
            &tr!("dual-brush-spacing"),
            &mut dual.spacing,
            1.0,
            200.0,
        );
        rows.percent(
            ui,
            "dual-scatter",
            Category::DualBrush,
            &tr!("dual-brush-scatter"),
            &mut dual.scatter,
            0.0,
            300.0,
        );
        rows.percent(
            ui,
            "dual-hardness",
            Category::DualBrush,
            &tr!("dual-brush-hardness"),
            &mut dual.hardness,
            0.0,
            100.0,
        );
    }
    if b != before {
        sub.behaviours = Some(b);
    }
}

/// What people read for one of Sue's papers.
fn paper_label(name: &str) -> String {
    match name {
        "grain" => tr!("paper-grain-name"),
        "canvas" => tr!("paper-canvas"),
        "cold-press" => tr!("paper-cold-press"),
        "rough" => tr!("paper-rough"),
        other => other.to_owned(),
    }
}

/// What people read for a texture mode.
fn texture_mode_label(mode: sue_brush::texture::TextureMode) -> String {
    use sue_brush::texture::TextureMode;
    match mode {
        TextureMode::Multiply => tr!("texture-mode-multiply"),
        TextureMode::Subtract => tr!("texture-mode-subtract"),
        TextureMode::Height => tr!("texture-mode-height"),
        TextureMode::Darken => tr!("texture-mode-darken"),
        TextureMode::Overlay => tr!("texture-mode-overlay"),
    }
}

/// What people read for a dual brush mode.
fn dual_mode_label(mode: sue_brush::paint::DualMode) -> String {
    use sue_brush::paint::DualMode;
    match mode {
        DualMode::Multiply => tr!("texture-mode-multiply"),
        DualMode::Darken => tr!("texture-mode-darken"),
        DualMode::Subtract => tr!("texture-mode-subtract"),
        DualMode::Overlay => tr!("texture-mode-overlay"),
        DualMode::Height => tr!("texture-mode-height"),
    }
}

/// The Blend tool: its size and strength, and what the sub tool does.
pub(super) fn blend_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    rows.slider(
        ui,
        "blend-size",
        Category::BrushSize,
        &tr!("brush-size"),
        &mut sub.tip.size,
        2.0..=600.0,
        &tr!("px"),
        true,
    );
    rows.percent(
        ui,
        "strength",
        Category::Ink,
        &tr!("strength"),
        &mut sub.tip.opacity,
        1.0,
        100.0,
    );
    // How far out from the middle Liquify and the blenders work in full
    // before they fall off (crash course CC-4 and CC-5).
    let blender = crate::canvas::engine::is_blender(sub);
    if blender || crate::blend::is_liquify(sub.mode) {
        rows.percent(
            ui,
            "blend-hardness",
            Category::Ink,
            &tr!("hardness"),
            &mut sub.tip.hardness,
            0.0,
            100.0,
        );
    }
    // Liquify's mode, one of its seven (`blend::LiquifyMode`).
    if let Some(mode) = crate::blend::LiquifyMode::of_mode(sub.mode) {
        let modes = crate::blend::LiquifyMode::ALL;
        let names: Vec<String> = modes.iter().map(|found| found.label()).collect();
        let mut chosen = modes.iter().position(|found| *found == mode).unwrap_or(0);
        if rows.choice(
            ui,
            "liquify-mode",
            Category::Operation,
            &tr!("mode"),
            &mut chosen,
            &names,
        ) {
            sub.mode = modes[chosen].mode();
        }
    }
    if blender {
        shape::blender_ink(ui, rows, sub);
        rows.hint(
            ui,
            &match sub.name.as_str() {
                "Painterly blender" => tr!("blender-painterly-hint"),
                "Wet bleed blender" => tr!("blender-wet-bleed-hint"),
                "Textured blender" => tr!("blender-textured-hint"),
                "Soothing watercolor" => tr!("blender-soothing-watercolor-hint"),
                _ => tr!("blender-blend-hint"),
            },
        );
        return;
    }
    rows.hint(
        ui,
        &match sub.mode {
            0 => tr!("softens-what-under-brush"),
            1 => tr!("drags-color-along-the-stroke"),
            2 => tr!("moves-picture-along-stroke"),
            3 => tr!("swells-picture-brushs-middle"),
            4 => tr!("draws-picture-into-brushs-middle"),
            8 | 9 => tr!("moves-picture-across-stroke"),
            crate::blend::COPY_STAMP => tr!("copies-picture-from-source"),
            _ => tr!("turns-picture-around-brushs-middle"),
        },
    );
}

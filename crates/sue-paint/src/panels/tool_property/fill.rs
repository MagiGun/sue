//! Tool Property for Fill, Auto Select and Gradient, and for a gradient
//! layer while the Gradient or Object tool is on it.

use egui::Ui;
use sue_brush::pixel::dither::{Dither, DitherMix};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, Tip};

use super::select::select_ops;
use super::{Category, Rows};
use crate::fill::{Exclude, Refer, ScalingMode, Target};
use crate::gradient::{Edge, MIN_ASPECT, Shape};
use crate::gradient_bar::{GradientLibrary, gradient_bar, stop_ui};
use crate::gradient_map::GradientMap;
use crate::select::Op;
use crate::tools::{CLOSE_AND_FILL, CONTOUR_FILL, SubTool, Tool};

/// The choices of Refer multiple: every way of looking at more than the
/// editing layer, in Tool Property's order.
const MULTIPLE: [Refer; 4] = [Refer::All, Refer::Selected, Refer::Folder, Refer::Reference];

/// What Close and fill's Target color offers: which of the closed areas
/// fill, judged on the editing layer.
pub(crate) const CLOSE_TARGETS: [Target; 7] = [
    Target::All,
    Target::Transparent,
    Target::NotTransparent,
    Target::Black,
    Target::NotBlack,
    Target::WhiteOrClear,
    Target::NotWhiteOrClear,
];

/// Keep Close gap and Tolerance at the top of Refer Other Layers,
/// even on short palettes. Auto Select and Close and fill put the
/// selection mode or target color first.
pub(super) fn fill_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    tool: Tool,
    sub: &mut SubTool,
    select_op: &mut Op,
) {
    if tool == Tool::AutoSelect {
        select_ops(ui, rows, select_op);
    }
    if sub.leftover_pen() {
        rows.slider(
            ui,
            "leftover-pen-size",
            Category::BrushSize,
            &tr!("brush-size"),
            &mut sub.tip.size,
            0.5..=2000.0,
            &tr!("px"),
            true,
        );
    }
    if tool == Tool::Fill && sub.mode == CLOSE_AND_FILL {
        let names: Vec<String> = CLOSE_TARGETS
            .iter()
            .map(|target| crate::dialogs::target_label(*target))
            .collect();
        let mut chosen = CLOSE_TARGETS
            .iter()
            .position(|target| *target == sub.close_target)
            .unwrap_or(0);
        if rows.choice(
            ui,
            "close-target",
            Category::Area,
            &tr!("target-color"),
            &mut chosen,
            &names,
        ) {
            sub.close_target = CLOSE_TARGETS[chosen];
        }
    }
    area_rows(ui, rows, sub);
    let connected_hint = if sub.leftover_pen() {
        tr!("leftover-pen-connected-hint")
    } else if tool == Tool::Fill && sub.mode == CLOSE_AND_FILL {
        tr!("close-and-fill-connected-hint")
    } else {
        tr!("apply-to-connected-pixels-only-hint")
    };
    rows.check(
        ui,
        "connected-only",
        Category::Area,
        &tr!("apply-to-connected-pixels-only"),
        Some(&connected_hint),
        &mut sub.connected_only,
    );
    if sub.mode == 0 {
        rows.check(
            ui,
            "area-exact",
            Category::Area,
            &tr!("area-exact"),
            Some(&tr!("area-exact-hint")),
            &mut sub.exact,
        );
    }
    rows.anti_aliasing(ui, "area-anti-aliasing", &mut sub.area_aa);
    refer_rows(ui, rows, sub);
    if tool == Tool::Fill {
        mix_rows(ui, rows, &mut sub.dither, true);
        rows.percent(
            ui,
            "fill-opacity",
            Category::Ink,
            &tr!("opacity"),
            &mut sub.tip.opacity,
            0.0,
            100.0,
        );
    }
}

/// Close gap, Tolerance and Area scaling: how an area is found.
fn area_rows(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    let gaps = [
        tr!("none"),
        tr!("weak"),
        tr!("medium"),
        tr!("strong"),
        tr!("max"),
    ];
    let mut gap = (sub.gap as usize).min(gaps.len() - 1);
    if rows.choice(
        ui,
        "close-gap",
        Category::Area,
        &tr!("close-gap"),
        &mut gap,
        &gaps,
    ) {
        sub.gap = gap as u32;
    }
    if sub.gap > 0 && sub.connected_only {
        rows.check(
            ui,
            "fill-narrow-areas",
            Category::Area,
            &tr!("fill-narrow-areas"),
            Some(&tr!("fill-narrow-areas-hint")),
            &mut sub.fill_narrow,
        );
    }
    rows.percent(
        ui,
        "tolerance",
        Category::Area,
        &tr!("tolerance"),
        &mut sub.tolerance,
        0.0,
        100.0,
    );
    let mut spread = sub.spread as f32;
    if rows.slider(
        ui,
        "area-scaling",
        Category::Area,
        &tr!("area-scaling"),
        &mut spread,
        -20.0..=20.0,
        &tr!("px"),
        false,
    ) {
        sub.spread = spread.round() as i32;
    }
    if sub.spread != 0 {
        let mut chosen = ScalingMode::ALL
            .iter()
            .position(|mode| *mode == sub.scaling)
            .unwrap_or(0);
        if rows.choice(
            ui,
            "scaling-mode",
            Category::Area,
            &tr!("scaling-mode"),
            &mut chosen,
            &ScalingMode::ALL.map(ScalingMode::label),
        ) {
            sub.scaling = ScalingMode::ALL[chosen];
        }
    }
}

/// Refer multiple: whether more than the editing layer is looked at,
/// which layers, and the five kinds of layer it can leave out, as a row
/// of toggles (lit: left out).
pub(super) fn refer_rows(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    rows.check(
        ui,
        "refer-multiple",
        Category::Reference,
        &tr!("refer-multiple"),
        Some(&tr!("refer-multiple-hint")),
        &mut sub.refer_multiple,
    );
    if !sub.refer_multiple {
        return;
    }
    let names: Vec<String> = MULTIPLE.iter().map(|refer| refer.label()).collect();
    let mut chosen = MULTIPLE
        .iter()
        .position(|refer| *refer == sub.refer)
        .unwrap_or(0);
    if rows.choice(
        ui,
        "refer-layers",
        Category::Reference,
        &tr!("refer"),
        &mut chosen,
        &names,
    ) {
        sub.set_referred(MULTIPLE[chosen]);
    }
    let mut exclude = sub.exclude;
    rows.row(ui, "exclude", Category::Reference, |ui, theme, enabled| {
        exclude_row(ui, &mut exclude, true, enabled, theme);
    });
    sub.exclude = exclude;
}

/// The Exclude row: draft, text, editing (when `editing` offers it),
/// paper and locked layers, each a toggle with its name in its tooltip.
pub(super) fn exclude_row(
    ui: &mut Ui,
    exclude: &mut Exclude,
    editing: bool,
    enabled: bool,
    theme: &Theme,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme.space(Space::P2);
        super::name_cell(ui, &tr!("exclude"), theme);
        exclude_toggles(ui, exclude, editing, enabled, theme);
    });
}

/// The toggles of the Exclude row, side by side.
pub(crate) fn exclude_toggles(
    ui: &mut Ui,
    exclude: &mut Exclude,
    editing: bool,
    enabled: bool,
    theme: &Theme,
) {
    let offers_editing = editing;
    let Exclude {
        drafts,
        text,
        paper,
        locked,
        editing,
    } = exclude;
    let toggles: [(&str, Icon, String, &mut bool); 5] = [
        (
            "drafts",
            Icon::LayerDraft,
            tr!("exclude-draft-layers"),
            drafts,
        ),
        ("text", Icon::ToolText, tr!("exclude-text-layers"), text),
        ("editing", Icon::Edit, tr!("exclude-editing-layer"), editing),
        (
            "paper",
            Icon::LayerPaper,
            tr!("exclude-paper-layers"),
            paper,
        ),
        ("locked", Icon::Lock, tr!("exclude-locked-layers"), locked),
    ];
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme.space(Space::P2);
        for (salt, icon, name, on) in toggles {
            if salt == "editing" && !offers_editing {
                continue;
            }
            let response = ui::icon_button(("sue-paint-exclude", salt), icon, &name)
                .selected(*on)
                .enabled(enabled)
                .show(ui, theme);
            if response.clicked() {
                *on = !*on;
            }
        }
    });
}

/// What the gradient rows need besides the sub tool: the gradient sets,
/// the stop being edited, and the main, sub and drawing colors.
pub(super) struct GradientParts<'a> {
    pub library: &'a mut GradientLibrary,
    pub stop: &'a mut usize,
    pub colors: [[u8; 3]; 3],
}

/// Gradient: the bar of stops and the sets it can come from, then the
/// shape, the edge process, Step of angle, Where to create, opacity and
/// blending mode; Contour line fill's sub tools take the area rows of
/// Fill in place of the shape.
pub(super) fn gradient_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    sub: &mut SubTool,
    parts: GradientParts<'_>,
) {
    let GradientParts {
        library,
        stop,
        colors,
    } = parts;
    bar_rows(ui, rows, &mut sub.gradient, stop, colors, library);
    let contour = sub.mode == CONTOUR_FILL;
    if contour {
        rows.slider(
            ui,
            "contour-width",
            Category::Operation,
            &tr!("contour-width"),
            &mut sub.contour_width,
            0.0..=200.0,
            &tr!("px"),
            false,
        );
    } else {
        shape_rows(ui, rows, &mut sub.gradient_shape, &mut sub.gradient_aspect);
    }
    edge_row(ui, rows, &mut sub.gradient_edge);
    if !contour {
        dither_row(ui, rows, &mut sub.gradient_dither);
    }
    if contour {
        area_rows(ui, rows, sub);
        refer_rows(ui, rows, sub);
    } else {
        rows.slider(
            ui,
            "gradient-step-angle",
            Category::Operation,
            &tr!("step-of-angle"),
            &mut sub.angle_step,
            0.0..=90.0,
            &tr!("degrees-short"),
            false,
        );
        let mut place = usize::from(sub.new_layer);
        if rows.choice(
            ui,
            "gradient-where",
            Category::Operation,
            &tr!("where-to-create"),
            &mut place,
            &[tr!("editing-layer"), tr!("new-gradient-layer-2")],
        ) {
            sub.new_layer = place == 1;
        }
    }
    rows.percent(
        ui,
        "gradient-opacity",
        Category::Ink,
        &tr!("opacity"),
        &mut sub.tip.opacity,
        0.0,
        100.0,
    );
    super::blend_mode_row(ui, rows, "gradient-blend", &mut sub.blend);
    if !contour {
        rows.hint(ui, &tr!("gradient-drag-hint"));
    }
}

/// The gradient of a gradient layer, for Tool Property while the
/// Gradient or Object tool is on it: its bar, shape and edge process.
/// Returns `true` when something changed.
pub(super) fn gradient_layer_properties(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    gradient: &mut crate::doc::Gradient,
    stop: &mut usize,
    colors: [[u8; 3]; 3],
    library: &mut GradientLibrary,
) -> bool {
    // A layer keeps the colors it was laid with: its stops never follow
    // the drawing colors, or picking a new main color would change the
    // layer (and add an undo step) behind the person's back. A stop
    // given the main, sub or drawing color here takes that color once.
    gradient.look.map = gradient.look.map.owned();
    let before = *gradient;
    rows.hint(ui, &tr!("gradient-layer-hint"));
    let look = &mut gradient.look;
    bar_rows(ui, rows, &mut look.map, stop, colors, library);
    look.map = look.map.owned();
    shape_rows(ui, rows, &mut look.shape, &mut look.aspect);
    edge_row(ui, rows, &mut look.edge);
    dither_row(ui, rows, &mut look.dither);
    *gradient != before
}

/// The pattern pixels are laid in, or none.
fn dither_row(ui: &mut Ui, rows: &mut Rows<'_>, dither: &mut Option<Dither>) -> bool {
    let names = [
        tr!("none"),
        tr!("dither-checker"),
        "2 x 2".to_owned(),
        "4 x 4".to_owned(),
        "8 x 8".to_owned(),
    ];
    let mut chosen = Dither::ALL
        .iter()
        .position(|found| Some(*found) == *dither)
        .map_or(0, |index| index + 1);
    let changed = rows.choice(
        ui,
        "dither",
        Category::Ink,
        &tr!("dither"),
        &mut chosen,
        &names,
    );
    if changed {
        *dither = chosen
            .checked_sub(1)
            .and_then(|index| Dither::ALL.get(index))
            .copied();
    }
    changed
}

/// How one color is dithered: the pattern, how many of its pixels take
/// the color, and with `both` offered what those between take.
pub(super) fn mix_rows(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    dither: &mut Option<DitherMix>,
    both: bool,
) {
    let mut pattern = dither.map(|mix| mix.pattern);
    if dither_row(ui, rows, &mut pattern) {
        *dither = pattern.map(|pattern| DitherMix {
            pattern,
            ..dither.unwrap_or_default()
        });
    }
    let Some(mix) = dither else {
        return;
    };
    let mut percent = f32::from(mix.percent);
    if rows.slider(
        ui,
        "dither-density",
        Category::Ink,
        &tr!("density-percent"),
        &mut percent,
        1.0..=99.0,
        " %",
        false,
    ) {
        mix.percent = percent.round().clamp(1.0, 99.0) as u8;
    }
    if both {
        rows.check(
            ui,
            "dither-between",
            Category::Ink,
            &tr!("dither-between"),
            Some(&tr!("dither-between-hint")),
            &mut mix.both,
        );
    }
}

/// The bar of stops with the stop's settings, and the row that takes a
/// gradient from a set or keeps this one in the person's own set.
fn bar_rows(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    map: &mut GradientMap,
    stop: &mut usize,
    colors: [[u8; 3]; 3],
    library: &mut GradientLibrary,
) {
    // The stops that follow a drawing color show it now.
    *map = map.with_drawing(colors[0], colors[1], colors[2]);
    rows.row(ui, "gradient-bar", Category::Ink, |ui, theme, enabled| {
        ui.add_enabled_ui(enabled, |ui| {
            *stop = (*stop).min(map.stops().len().saturating_sub(1));
            gradient_bar(ui, map, stop, theme);
            stop_ui(ui, map, stop, colors, theme);
        });
    });
    rows.row(ui, "gradient-set", Category::Ink, |ui, theme, enabled| {
        set_row(ui, map, library, colors, enabled, theme);
    });
}

/// A gradient from any set (its stops copied in), and Keep in My
/// Gradients, which writes this one to the person's own set file.
fn set_row(
    ui: &mut Ui,
    map: &mut GradientMap,
    library: &mut GradientLibrary,
    colors: [[u8; 3]; 3],
    enabled: bool,
    theme: &Theme,
) {
    let mut names = vec![tr!("gradient-from-a-set")];
    let mut found = Vec::new();
    for (set, (_, gradients)) in library.sets.iter().enumerate() {
        for (index, gradient) in gradients.gradients.iter().enumerate() {
            names.push(tr!(
                "gradient-in-set",
                name = gradient.name.clone(),
                set = gradients.name.clone()
            ));
            found.push((set, index));
        }
    }
    ui.horizontal(|ui| {
        let side = Density::of(ui).icon_button();
        let room = (ui.available_width() - side - theme.space(Space::P4)).max(side);
        let mut chosen = 0;
        let label = tr!("gradient-set");
        let response = ui::input::dropdown("sue-paint-tool-gradient-set", &mut chosen, &names)
            .label(&label)
            .enabled(enabled)
            .width(room)
            .show(ui, theme);
        ui::tooltip(response, &Tip::new(&label), theme);
        if chosen > 0
            && let Some((set, index)) = found.get(chosen - 1).copied()
            && let Some(gradient) = library
                .sets
                .get(set)
                .and_then(|(_, gradients)| gradients.gradients.get(index))
        {
            *map = gradient.map.with_drawing(colors[0], colors[1], colors[2]);
            library.set = set;
            library.picked = Some(index);
        }
        let keep = tr!("gradient-keep");
        let response = ui::icon_button("sue-paint-tool-gradient-keep", Icon::Plus, &keep)
            .enabled(enabled)
            .show(ui, theme);
        if response.clicked() {
            library.add(tr!("gradient-new-name"), *map);
        }
    });
    if let Some(text) = &library.note {
        ui.label(
            egui::RichText::new(text)
                .size(theme.text_size(sue_wm::ui::TextRole::Caption))
                .color(theme.text_muted()),
        );
    }
}

/// The shape, and an Ellipse's aspect.
fn shape_rows(ui: &mut Ui, rows: &mut Rows<'_>, shape: &mut Shape, aspect: &mut f32) {
    let names = [tr!("linear"), tr!("circle"), tr!("ellipse")];
    let mut chosen = Shape::ALL
        .iter()
        .position(|found| found == shape)
        .unwrap_or(0);
    if rows.choice(
        ui,
        "gradient-shape",
        Category::Operation,
        &tr!("shape-2"),
        &mut chosen,
        &names,
    ) {
        *shape = Shape::ALL[chosen];
    }
    if *shape == Shape::Ellipse {
        let mut percent = *aspect * 100.0;
        if rows.slider(
            ui,
            "gradient-aspect",
            Category::Operation,
            &tr!("ellipse-aspect"),
            &mut percent,
            MIN_ASPECT * 100.0..=100.0,
            " %",
            false,
        ) {
            *aspect = (percent / 100.0).clamp(MIN_ASPECT, 1.0);
        }
    }
}

/// The edge process: what happens before the start and past the end.
fn edge_row(ui: &mut Ui, rows: &mut Rows<'_>, edge: &mut Edge) {
    let names = [
        tr!("edge-do-not-repeat"),
        tr!("edge-repeat"),
        tr!("edge-reverse"),
        tr!("edge-do-not-draw"),
    ];
    let mut chosen = Edge::ALL
        .iter()
        .position(|found| found == edge)
        .unwrap_or(0);
    if rows.choice(
        ui,
        "gradient-edge",
        Category::Operation,
        &tr!("edge-process"),
        &mut chosen,
        &names,
    ) {
        *edge = Edge::ALL[chosen];
    }
}

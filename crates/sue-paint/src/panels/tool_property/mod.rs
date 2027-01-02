//! The Tool Property palette, and the rows it shares with Sub Tool Detail.
//!
//! Every setting of a sub tool is a row with a stable name and a
//! [`Category`]. Tool Property shows the rows whose eye is open (the names
//! in [`crate::tools::SubTool::hidden`] are closed); Sub Tool Detail shows
//! every row of one category at a time, each with its eye. Both draw the
//! same functions through [`Rows`], so a setting is written once and shows
//! the same in both.

mod brush;
mod comic;
mod correct;
mod edges;
mod effect;
mod endless;
mod figure;
mod figure3d;
mod fill;
mod lines;
mod operation;
mod paint;
mod ruler;
mod select;
mod shape;
mod text;
mod three;
mod transform;
pub(crate) mod world;

use std::ops::RangeInclusive;

use egui::{RichText, Ui};
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{Density, PropertyGrid, PropertyRow, Space, TextRole, property_grid};

pub(crate) use figure3d::MODELS;
pub(crate) use fill::exclude_toggles;

use crate::studio::SuePaint;
use crate::tools::{SubTool, Tool};

/// Tool Property's small, muted labels and hints.
fn small_text(theme: &Theme) -> impl Fn(&str) -> RichText + '_ {
    move |text: &str| {
        RichText::new(text)
            .size(theme.text_size(TextRole::Caption))
            .color(theme.text_muted())
    }
}

/// A Blend sub tool mode that liquifies (`blend::LiquifyMode`), which the
/// Liquify button shows.
pub(super) fn is_liquify_mode(mode: u8) -> bool {
    crate::blend::is_liquify(mode)
}

/// What Sub Tool Detail sorts a setting under, in the order its list
/// shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Category {
    /// Brush Size and how the pen changes it.
    BrushSize,
    /// Opacity, hardness, color mixing: how the ink goes down.
    Ink,
    /// Anti-aliasing.
    AntiAliasing,
    /// Ready-made brush shapes to apply, and registering one.
    BrushShape,
    /// The tip's shape and how it turns.
    BrushTip,
    /// Each dab sprayed as small particles.
    SprayingEffect,
    /// Spacing, build up, flow: how dabs follow the stroke.
    Stroke,
    /// Paper grain.
    Texture,
    /// The darker, pooled rim of a watercolor stroke.
    WatercolorEdge,
    /// A second tip the stroke is laid through.
    DualBrush,
    /// Starting and ending.
    StartEnd,
    /// What an eraser erases.
    Erase,
    /// Color jitter.
    ColorJitter,
    /// Stabilization, post correction, flick, Smart Shape.
    Correction,
    /// Keeping the paint inside the reference layer's lines.
    AntiOverflow,
    /// What the tool does when it is used.
    Operation,
    /// Which layers Fill and Auto Select look at, and what they leave out.
    Reference,
    /// How a fill or a selection meets its edge.
    Area,
    /// How a new selection meets the one there.
    Selection,
    /// The Text tool's font and spacing.
    Text,
}

impl Category {
    /// Every category, in the list's order.
    pub(crate) const ALL: [Self; 20] = [
        Self::BrushSize,
        Self::Ink,
        Self::AntiAliasing,
        Self::BrushShape,
        Self::BrushTip,
        Self::SprayingEffect,
        Self::Stroke,
        Self::Texture,
        Self::WatercolorEdge,
        Self::DualBrush,
        Self::StartEnd,
        Self::Erase,
        Self::ColorJitter,
        Self::Correction,
        Self::AntiOverflow,
        Self::Operation,
        Self::Reference,
        Self::Area,
        Self::Selection,
        Self::Text,
    ];

    /// What people read.
    pub(crate) fn label(self) -> String {
        match self {
            Self::BrushSize => tr!("detail-brush-size"),
            Self::Ink => tr!("detail-ink"),
            Self::AntiAliasing => tr!("detail-anti-aliasing"),
            Self::BrushShape => tr!("detail-brush-shape"),
            Self::BrushTip => tr!("detail-brush-tip"),
            Self::SprayingEffect => tr!("detail-spraying-effect"),
            Self::Stroke => tr!("detail-stroke"),
            Self::Texture => tr!("detail-texture"),
            Self::WatercolorEdge => tr!("detail-watercolor-edge"),
            Self::DualBrush => tr!("detail-dual-brush"),
            Self::StartEnd => tr!("detail-starting-and-ending"),
            Self::Erase => tr!("detail-erase"),
            Self::ColorJitter => tr!("detail-color-jitter"),
            Self::Correction => tr!("detail-correction"),
            Self::AntiOverflow => tr!("detail-anti-overflow"),
            Self::Operation => tr!("detail-operation"),
            Self::Reference => tr!("detail-reference"),
            Self::Area => tr!("detail-area"),
            Self::Selection => tr!("detail-selection"),
            Self::Text => tr!("detail-text"),
        }
    }

    /// What the category is for, for Sub Tool Detail's help box.
    pub(crate) fn help(self) -> String {
        match self {
            Self::BrushSize => tr!("detail-help-brush-size"),
            Self::Ink => tr!("detail-help-ink"),
            Self::AntiAliasing => tr!("detail-help-anti-aliasing"),
            Self::BrushShape => tr!("detail-help-brush-shape"),
            Self::BrushTip => tr!("detail-help-brush-tip"),
            Self::SprayingEffect => tr!("detail-help-spraying-effect"),
            Self::Stroke => tr!("detail-help-stroke"),
            Self::Texture => tr!("detail-help-texture"),
            Self::WatercolorEdge => tr!("detail-help-watercolor-edge"),
            Self::DualBrush => tr!("detail-help-dual-brush"),
            Self::StartEnd => tr!("detail-help-starting-and-ending"),
            Self::Erase => tr!("detail-help-erase"),
            Self::ColorJitter => tr!("detail-help-color-jitter"),
            Self::Correction => tr!("detail-help-correction"),
            Self::AntiOverflow => tr!("detail-help-anti-overflow"),
            Self::Operation => tr!("detail-help-operation"),
            Self::Reference => tr!("detail-help-reference"),
            Self::Area => tr!("detail-help-area"),
            Self::Selection => tr!("detail-help-selection"),
            Self::Text => tr!("detail-help-text"),
        }
    }
}

/// Rows that Tool Property leaves out until a person opens their eye in
/// Sub Tool Detail (the paper texture's settings, the watercolor edge and
/// the dual brush, as Clip Studio Paint keeps them in Sub Tool Detail).
/// Their eye is kept in [`crate::tools::SubTool::hidden`] as `show:` and
/// the row's name.
const DETAIL_ONLY: &[&str] = &[
    "texture-paper",
    "texture-scale",
    "texture-follow-size",
    "texture-vary",
    "texture-wet-deposit",
    "texture-medium",
    "texture-rotation",
    "texture-brightness",
    "texture-contrast",
    "texture-invert",
    "texture-emphasize",
    "texture-mode",
    "texture-per-dab",
    "watercolor-edge",
    "watercolor-style",
    "watercolor-strength",
    "watercolor-vividness",
    "watercolor-pooling",
    "watercolor-follow-size",
    "watercolor-range",
    "watercolor-opacity",
    "watercolor-darkness",
    "watercolor-blur",
    "watercolor-after",
    "dual-brush",
    "dual-mode",
    "dual-linked",
    "dual-size",
    "dual-spacing",
    "dual-scatter",
    "dual-hardness",
    // The brush rows of FG-4 that Clip Studio Paint keeps in Sub Tool
    // Detail.
    "brush-blend",
    "pigment-mixing",
    "split-load",
    "split-load-softness",
    "split-load-angle",
    "blur-intensity",
    // Spraying effect's switch; a spraying brush shows its rows.
    "spray",
    "brush-shape",
    "brush-shape-apply",
    "brush-shape-register",
    "tip-kind",
    "tip-list",
    "tip-keep-colors",
    "brush-bristles",
    "tip-thickness",
    "tip-thickness-by",
    "tip-thickness-end",
    "tip-thickness-direction",
    "brush-density",
    "tip-flip-x",
    "tip-flip-y",
    "density-by-gap",
    "gap-preset",
    "gap-fixed",
    "continuous-spraying",
    "continuous-rate",
    "repeat-method",
    "tip-blend-darken",
    "erase-all-layers",
    "stroke-preview",
    "correct-velocity",
    "velocity-limit",
    "taper-size-min",
    "taper-opacity-min",
    "taper-density",
    "taper-density-min",
    "correction-by-speed",
    "correction-by-scale",
    "correction-bezier",
    "sharp-angles",
    "snapping",
    "anti-overflow",
    "anti-overflow-tolerance",
    "anti-overflow-scaling",
];

/// `true` when Tool Property leaves row `id` out, as `hidden` says.
fn left_out(hidden: &[String], id: &str) -> bool {
    if DETAIL_ONLY.contains(&id) {
        let shown = format!("show:{id}");
        !hidden.contains(&shown)
    } else {
        hidden.iter().any(|name| name == id)
    }
}

/// Opens (`show`) or closes row `id`'s eye in `hidden`.
fn set_shown(hidden: &mut Vec<String>, id: &str, show: bool) {
    if DETAIL_ONLY.contains(&id) {
        let name = format!("show:{id}");
        hidden.retain(|found| *found != name);
        if show {
            hidden.push(name);
        }
    } else {
        hidden.retain(|found| found != id);
        if !show {
            hidden.push(id.to_owned());
        }
    }
}

/// A real setting of the active sub tool, as it is labeled in the current
/// language. The dynamics button and its slider share a row.
#[derive(Debug)]
pub(super) struct Setting {
    pub id: String,
    pub category: Category,
    pub label: String,
    pub dynamics: bool,
    pub checked: Option<bool>,
}

/// Scroll once when the matching row is laid out. Leave a focus ring
/// briefly so the person can find it among the other controls.
#[derive(Debug)]
pub(super) struct Reveal {
    pub setting: Setting,
    pub scrolled: bool,
    pub until: f64,
}

/// Which of the two palettes the rows are drawn in.
enum View<'h> {
    /// Tool Property: every row whose eye is open, with the category's
    /// name over each new category when `headings`.
    Property {
        hidden: &'h [String],
        headings: bool,
    },
    /// Sub Tool Detail: the rows of `category`, each with its eye.
    Detail {
        category: Category,
        hidden: &'h mut Vec<String>,
        reveal: Option<&'h mut Reveal>,
    },
    /// The same rows, without drawing or changing any setting.
    Search(&'h mut Vec<Setting>),
    /// Nothing is drawn: the categories the rows fall in are written down
    /// (Sub Tool Detail's list).
    Census(&'h mut Vec<Category>),
    /// Nothing is drawn: each slider row's value is written down by its
    /// name, run over the sub tool as Sue Paint brings it to learn the
    /// rows' defaults.
    Values(&'h mut Defaults),
}

/// Slider rows' values by the row's name.
pub(crate) type Defaults = std::collections::HashMap<String, f64>;

/// The rows of a sub tool's settings as one palette draws them.
pub(crate) struct Rows<'h> {
    view: View<'h>,
    /// The settings may be changed (the sub tool is not locked).
    enabled: bool,
    /// The category of the row drawn last (for Tool Property's headings).
    last: Option<Category>,
    theme: &'h Theme,
    /// The grid every row is laid on.
    grid: PropertyGrid,
    /// The slider rows' values in the sub tool as Sue Paint brings it:
    /// what Ctrl+click and Reset to Default put back.
    defaults: Option<&'h Defaults>,
}

impl<'h> Rows<'h> {
    /// Tool Property's rows: those not in `hidden`.
    pub(crate) fn property(
        hidden: &'h [String],
        headings: bool,
        enabled: bool,
        theme: &'h Theme,
    ) -> Self {
        Self {
            view: View::Property { hidden, headings },
            enabled,
            last: None,
            theme,
            grid: tool_grid(),
            defaults: None,
        }
    }

    /// Sub Tool Detail's rows of `category`, each with an eye that adds
    /// its name to `hidden` or takes it out.
    pub(super) fn detail(
        category: Category,
        hidden: &'h mut Vec<String>,
        reveal: Option<&'h mut Reveal>,
        enabled: bool,
        theme: &'h Theme,
    ) -> Self {
        Self {
            view: View::Detail {
                category,
                hidden,
                reveal,
            },
            enabled,
            last: None,
            theme,
            grid: tool_grid(),
            defaults: None,
        }
    }

    pub(super) fn search(found: &'h mut Vec<Setting>, theme: &'h Theme) -> Self {
        Self {
            view: View::Search(found),
            enabled: false,
            last: None,
            theme,
            grid: tool_grid(),
            defaults: None,
        }
    }

    /// Rows that draw nothing and write down their slider rows' values.
    pub(crate) fn values(found: &'h mut Defaults, theme: &'h Theme) -> Self {
        Self {
            view: View::Values(found),
            enabled: false,
            last: None,
            theme,
            grid: tool_grid(),
            defaults: None,
        }
    }

    /// The rows with `defaults` for their sliders.
    #[must_use]
    pub(crate) fn with_defaults(mut self, defaults: &'h Defaults) -> Self {
        self.defaults = Some(defaults);
        self
    }

    /// The default of the slider row `id`, and writes `value` down as it
    /// when these rows learn defaults. Every slider row calls it.
    pub(crate) fn default_of(&mut self, id: &str, value: f64) -> Option<f64> {
        if let View::Values(found) = &mut self.view {
            found.insert(id.to_owned(), value);
        }
        self.defaults.and_then(|defaults| defaults.get(id).copied())
    }

    /// Rows that draw nothing and write down their categories.
    pub(crate) fn census(found: &'h mut Vec<Category>, theme: &'h Theme) -> Self {
        Self {
            view: View::Census(found),
            enabled: false,
            last: None,
            theme,
            grid: tool_grid(),
            defaults: None,
        }
    }

    /// `false` when this view would leave the row `id` of `category` out,
    /// so a row whose choices cost something to gather can skip them;
    /// the census counts every row.
    pub(crate) fn draws(&self, id: &str, category: Category) -> bool {
        match &self.view {
            View::Property { hidden, .. } => !left_out(hidden, id),
            View::Detail {
                category: chosen, ..
            } => *chosen == category,
            View::Search(_) | View::Census(_) | View::Values(_) => true,
        }
    }

    /// The grid the rows are laid on: the palettes' property grid with
    /// its icon column, where the dynamics buttons stand.
    pub(crate) fn grid(&self) -> PropertyGrid {
        self.grid
    }

    /// Draws the row named `id` of `category` with `add` when this view
    /// shows it. Returns what `add` returned, or `None` when the row is
    /// not shown.
    pub(crate) fn row<R>(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        add: impl FnOnce(&mut Ui, &Theme, bool) -> R,
    ) -> Option<R> {
        self.named_row(ui, id, category, "", add)
    }

    fn named_row<R>(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        add: impl FnOnce(&mut Ui, &Theme, bool) -> R,
    ) -> Option<R> {
        let theme = self.theme;
        let enabled = self.enabled;
        match &mut self.view {
            View::Search(found) => {
                // Composite rows draw their own label inside `add`.
                let label = if label.is_empty() {
                    match id {
                        "tip-list" => tr!("brush-tips"),
                        "gradient-bar" => tr!("gradient"),
                        "object-selectable" => tr!("tp-selectable"),
                        "eyedropper-exclude" | "select-layer-exclude" => tr!("exclude"),
                        id if id.ends_with("-own") => tr!("own-color"),
                        _ => sue_lang::text_or("paint", id, &category.label()),
                    }
                } else {
                    label.to_owned()
                };
                found.push(Setting {
                    id: id.to_owned(),
                    category,
                    label,
                    dynamics: false,
                    checked: None,
                });
                None
            }
            View::Census(found) => {
                if !found.contains(&category) {
                    found.push(category);
                }
                None
            }
            View::Values(_) => None,
            View::Property { hidden, headings } => {
                if left_out(hidden, id) {
                    return None;
                }
                if *headings && self.last != Some(category) {
                    if self.last.is_some() {
                        ui.add_space(theme.space(Space::P8));
                    }
                    ui.label(
                        RichText::new(category.label())
                            .font(theme.text_font(TextRole::BodyStrong))
                            .color(theme.text),
                    );
                }
                self.last = Some(category);
                Some(add(ui, theme, enabled))
            }
            View::Detail {
                category: chosen,
                hidden,
                reveal,
            } => {
                if *chosen != category {
                    return None;
                }
                let shown = !left_out(hidden, id);
                let side = Density::Compact.icon_button();
                let row = ui.horizontal(|ui| {
                    let name = if shown {
                        tr!("hide-in-tool-property")
                    } else {
                        tr!("show-in-tool-property")
                    };
                    let eye = sue_wm::ui::icon_button(
                        ("sue-paint-detail-eye", id),
                        if shown { Icon::Eye } else { Icon::EyeOff },
                        &name,
                    )
                    .selected(shown)
                    .quiet();
                    let (rect, _) =
                        ui.allocate_exact_size(egui::Vec2::splat(side), egui::Sense::hover());
                    if eye.show_at(ui, rect, theme).clicked() {
                        set_shown(hidden, id, !shown);
                    }
                    ui.vertical(|ui| add(ui, theme, enabled)).inner
                });
                if let Some(target) = reveal.as_deref_mut()
                    && target.setting.id == id
                    && target.setting.category == category
                {
                    let rect = row.response.rect;
                    if !target.scrolled {
                        ui.scroll_to_rect_animation(
                            rect,
                            Some(egui::Align::Center),
                            egui::style::ScrollAnimation::none(),
                        );
                        target.scrolled = true;
                    }
                    ui.painter().rect_stroke(
                        rect,
                        theme.corner(sue_wm::ui::Radius::Sm),
                        theme.focus_stroke(),
                        egui::StrokeKind::Inside,
                    );
                }
                Some(row.inner)
            }
        }
    }

    /// A slider row. Returns `true` when the value changed.
    #[allow(clippy::too_many_arguments, reason = "a slider and its row")]
    pub(crate) fn slider(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        value: &mut f32,
        range: RangeInclusive<f32>,
        suffix: &str,
        log: bool,
    ) -> bool {
        let grid = self.grid;
        let default = self.default_of(id, f64::from(*value));
        self.named_row(ui, id, category, label, |ui, theme, enabled| {
            let mut shown = f64::from(*value);
            let decimals = if (log && *range.start() < 10.0)
                || matches!(id, "watercolor-range" | "watercolor-blur")
            {
                1
            } else if matches!(id, "letter-spacing" | "line-spacing" | "fit-margin") {
                2
            } else {
                0
            };
            let mut slider = sue_wm::ui::slider(
                ("sue-paint-tool-slider", id),
                &mut shown,
                f64::from(*range.start())..=f64::from(*range.end()),
            )
            .suffix(suffix)
            .decimals(decimals)
            .enabled(enabled);
            if log {
                slider = slider.logarithmic();
            }
            if let Some(default) = default {
                slider = slider.default_value(default);
            }
            // An angle (a whole turn wide, as a brush tip's) shows which
            // way it points with a small dial before the track.
            if sue_wm::ui::whole_turn(&(f64::from(*range.start())..=f64::from(*range.end()))) {
                slider = slider.angle(sue_wm::ui::Zero::Right);
            }
            let changed = grid.slider(ui, theme, label, slider).changed();
            if changed {
                *value = shown as f32;
            }
            changed
        })
        .unwrap_or(false)
    }

    /// [`Self::slider`] over a whole number.
    #[allow(clippy::too_many_arguments, reason = "a slider and its row")]
    pub(crate) fn slider_u32(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        value: &mut u32,
        range: RangeInclusive<u32>,
    ) -> bool {
        let mut shown = *value as f32;
        let changed = self.slider(
            ui,
            id,
            category,
            label,
            &mut shown,
            *range.start() as f32..=*range.end() as f32,
            "",
            false,
        );
        if changed {
            *value = shown.round() as u32;
        }
        changed
    }

    /// [`Self::slider`] over a share from 0 to 1, shown in percent.
    #[allow(clippy::too_many_arguments, reason = "a slider and its row")]
    pub(crate) fn percent(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        value: &mut f32,
        low: f32,
        high: f32,
    ) -> bool {
        let mut shown = *value * 100.0;
        let changed = self.slider(ui, id, category, label, &mut shown, low..=high, " %", false);
        if changed {
            *value = shown / 100.0;
        }
        changed
    }

    /// A check box row, with `hint` when the pointer rests on it. Returns
    /// `true` when it flipped.
    pub(crate) fn check(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        hint: Option<&str>,
        value: &mut bool,
    ) -> bool {
        if let View::Search(found) = &mut self.view {
            found.push(Setting {
                id: id.to_owned(),
                category,
                label: label.to_owned(),
                dynamics: false,
                checked: Some(*value),
            });
            return false;
        }
        let grid = self.grid;
        self.named_row(ui, id, category, label, |ui, theme, enabled| {
            let row = grid.row(ui, theme, "");
            let check =
                sue_wm::ui::checkbox(("sue-paint-tool-check", id), label, *value).enabled(enabled);
            // Under the controls, or as far before them as its name takes.
            let wants = check.size(ui.painter(), theme, Density::of(ui)).x;
            let mut place = row.field();
            place.min.x = place.min.x.min(place.max.x - wants).max(row.rect.min.x);
            let response = check.show_at(ui, place, theme);
            let response = match hint {
                Some(hint) => response.on_hover_text(hint),
                None => response,
            };
            if response.clicked() {
                *value = !*value;
                return true;
            }
            false
        })
        .unwrap_or(false)
    }

    /// A choice of `options` with its name before it: side by side while
    /// they are few and fit, else a drop-down. Returns `true` when another
    /// was picked.
    pub(crate) fn choice(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        chosen: &mut usize,
        options: &[String],
    ) -> bool {
        let grid = self.grid;
        self.named_row(ui, id, category, label, |ui, theme, enabled| {
            let row = grid.row(ui, theme, label);
            let room = row.field();
            let strip =
                sue_wm::ui::segmented(("sue-paint-tool-choice", id), options, Some(*chosen))
                    .enabled(enabled);
            let fits = options.len() <= 4
                && strip.size(ui.painter(), theme, Density::of(ui)).x <= room.width();
            if fits {
                let answer = strip.show_at(ui, room, theme);
                match answer.picked {
                    Some(picked) if picked != *chosen => {
                        *chosen = picked;
                        true
                    }
                    _ => false,
                }
            } else {
                sue_wm::ui::input::dropdown(("sue-paint-tool-list", id), chosen, options)
                    .label(label)
                    .enabled(enabled)
                    .show_at(ui, room, theme)
                    .changed()
            }
        })
        .unwrap_or(false)
    }

    /// [`Self::choice`] over a `u8` setting whose values are the options'
    /// places.
    pub(crate) fn choice_u8(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
        value: &mut u8,
        options: &[String],
    ) -> bool {
        let mut chosen = usize::from(*value).min(options.len().saturating_sub(1));
        let changed = self.choice(ui, id, category, label, &mut chosen, options);
        if changed {
            *value = chosen as u8;
        }
        changed
    }

    /// A button row. Returns `true` when it was pressed.
    pub(crate) fn button(
        &mut self,
        ui: &mut Ui,
        id: &str,
        category: Category,
        label: &str,
    ) -> bool {
        // A button runs a command; a locked sub tool still runs it.
        let grid = self.grid;
        self.named_row(ui, id, category, label, |ui, theme, _| {
            let row = grid.row(ui, theme, "");
            let button = sue_wm::ui::button(("sue-paint-tool-button", id), label);
            let size = button.size(ui.painter(), theme, Density::of(ui));
            let at = egui::Rect::from_min_size(
                row.field().min,
                egui::vec2(size.x.min(row.field().width()), row.rect.height()),
            );
            button.show_at(ui, at, theme).clicked()
        })
        .unwrap_or(false)
    }

    /// A line of help under the settings, in Tool Property only (Sub Tool
    /// Detail has its help box).
    pub(crate) fn hint(&mut self, ui: &mut Ui, text: &str) {
        if let View::Property { .. } = self.view {
            let theme = self.theme;
            ui.label(small_text(theme)(text));
        }
    }
}

/// The grid of Tool Property's and Sub Tool Detail's rows: the
/// palettes' property grid with its icon column.
pub(crate) fn tool_grid() -> PropertyGrid {
    property_grid().icon_column(true)
}

/// A row's name in the label column, for a row of controls laid side
/// by side: the controls after it start where the grid's controls do.
pub(crate) fn name_cell(ui: &mut Ui, label: &str, theme: &Theme) {
    let height = Density::of(ui).row();
    let width =
        sue_wm::ui::PROPERTY_LABEL_WIDTH + theme.space(Space::P8) - ui.spacing().item_spacing.x;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let label_rect = egui::Rect::from_min_size(
        rect.min,
        egui::vec2(sue_wm::ui::PROPERTY_LABEL_WIDTH, height),
    );
    sue_wm::ui::property_label(ui, theme, label_rect, label);
}

/// One row of [`tool_grid`] named `label`, for a row drawn by hand.
pub(crate) fn grid_row(ui: &mut Ui, theme: &Theme, label: &str) -> PropertyRow {
    tool_grid().row(ui, theme, label)
}

/// A Blending mode row over `blend`: how the tool's color mixes with
/// the pixels under it. Returns `true` when another was picked.
pub(crate) fn blend_mode_row(
    ui: &mut Ui,
    rows: &mut Rows<'_>,
    id: &str,
    blend: &mut sue_model::BlendMode,
) -> bool {
    let modes: Vec<String> = sue_model::BlendMode::ALL
        .iter()
        .map(|mode| sue_lang::translate("model", mode.label()))
        .collect();
    let mut chosen = sue_model::BlendMode::ALL
        .iter()
        .position(|mode| mode == blend)
        .unwrap_or(0);
    let changed = rows.choice(
        ui,
        id,
        Category::Ink,
        &tr!("blending-mode"),
        &mut chosen,
        &modes,
    );
    if changed {
        *blend = sue_model::BlendMode::ALL[chosen];
    }
    changed
}

/// The names of `options` in the language in use.
pub(crate) fn names(options: &[&str]) -> Vec<String> {
    options
        .iter()
        .map(|option| crate::localize(option))
        .collect()
}

impl SuePaint {
    /// The settings of the current sub tool through `rows`, and a command
    /// they ask for. Tool Property draws them, Sub Tool Detail draws one
    /// category of them, and its list counts their categories.
    pub(crate) fn sub_tool_rows(
        &mut self,
        ui: &mut Ui,
        rows: &mut Rows<'_>,
        tool: Tool,
        theme: &Theme,
    ) -> Option<&'static str> {
        let mut command = None;
        let endless = self.doc().is_some_and(|doc| doc.endless.is_some());
        let sub = self.toolbox.current_mut();
        match tool {
            tool if tool.paints() => {
                // Vector magnet is a correction of the line: in Sub Tool
                // Detail it shows with Correction, with its eye.
                if matches!(tool, Tool::Pen | Tool::Pencil | Tool::Brush | Tool::Figure) {
                    rows.row(ui, "vector-magnet", Category::Correction, |ui, _, _| {
                        self.magnet_row(ui, theme);
                    });
                }
                let sub = self.toolbox.current_mut();
                if tool == Tool::Figure {
                    figure::figure_properties(ui, rows, sub);
                }
                command = paint::paint_properties(ui, rows, tool, sub, &mut self.brush_work);
            }
            Tool::Fill | Tool::AutoSelect => {
                fill::fill_properties(ui, rows, tool, sub, &mut self.select_op);
                if tool == Tool::Fill {
                    self.vector_path_row(ui, theme);
                }
            }
            Tool::Gradient => {
                let colors = [self.main, self.sub, self.drawing_color()];
                let parts = fill::GradientParts {
                    library: &mut self.gradients,
                    stop: &mut self.gradient_work.stop,
                    colors,
                };
                fill::gradient_properties(ui, rows, self.toolbox.current_mut(), parts);
            }
            Tool::Select => select::select_properties(ui, rows, sub, &mut self.select_op),
            Tool::Eyedropper => operation::eyedropper_properties(ui, rows, sub),
            Tool::Zoom => operation::zoom_properties(ui, rows, sub),
            Tool::Hand => hand_properties(ui, rows, sub),
            Tool::MoveLayer => operation::move_properties(ui, rows, sub),
            Tool::Ruler => command = ruler::ruler_properties(ui, rows, sub),
            Tool::CorrectLine => correct::correct_line_properties(ui, rows, sub),
            Tool::Blend => paint::blend_properties(ui, rows, sub),
            Tool::Frame => comic::frame_properties(ui, rows, sub, self.frame_gutters),
            Tool::Balloon => comic::balloon_properties(ui, rows, sub),
            Tool::Text => {
                command = text::text_properties(ui, rows, sub, self.typing.as_mut(), theme);
            }
            // Object has lines only to work on there.
            Tool::Operation if endless && sub.mode == 0 => {
                rows.hint(ui, &tr!("endless-object-hint"));
            }
            // The Operation tool's four sub tools.
            Tool::Operation => operation::operation_properties(ui, rows, sub),
            _ => rows.hint(ui, &tr!("tool-arrives-later-sue-paint")),
        }
        command
    }

    /// The gradient layer Tool Property edits instead of the sub tool:
    /// the current layer, when it is one and the Gradient tool (but for
    /// Contour line fill) or the Object tool is on.
    pub(crate) fn edited_gradient_layer(
        &self,
        arena: &sue_core::Arena,
    ) -> Option<sue_core::EntityId> {
        let tool = self.toolbox.tool();
        let edits = tool == Tool::Operation
            || (tool == Tool::Gradient
                && self.toolbox.current().mode != crate::tools::CONTOUR_FILL);
        if !edits {
            return None;
        }
        self.gradient_layer(arena).map(|(layer, _)| layer)
    }

    /// The settings of the current sub tool, and a command they ask for:
    /// Tool Property's body.
    pub(super) fn tool_properties(
        &mut self,
        ui: &mut Ui,
        tool: Tool,
        cx: &mut sue_wm::AppletContext<'_>,
        theme: &Theme,
    ) -> Option<&'static str> {
        // A transform open: its settings, whatever the tool (not Move
        // layer's drag of selected pixels, which lifts them the same way).
        if self.transforming() {
            self.transform_properties(ui, theme);
            return None;
        }
        if tool == Tool::Operation && self.frame_line_properties(ui, cx, theme) {
            return None;
        }
        let arena = &cx.world.arena;
        if tool == Tool::Operation
            && let Some(folder) = self.object_camera(arena)
        {
            return self.camera_properties(ui, folder, arena, theme);
        }
        if tool == Tool::Operation
            && let Some(layer) = self
                .layer()
                .filter(|layer| crate::three::is_3d(arena, *layer))
        {
            sue_wm::ui::input::dropdown_wheel_on_focus(ui, |ui| {
                ui.add_enabled_ui(crate::three::scene::editable(arena, layer), |ui| {
                    if crate::three::world::is_world(arena, layer) {
                        self.world_properties(ui, layer, arena, theme);
                    }
                    self.view3d_properties(ui, layer, arena, theme);
                });
            });
            return None;
        }
        if tool == Tool::Operation
            && let Some(layer) = self.layer()
            && let Some(lines) = Self::effect_of(arena, layer)
        {
            self.effect_properties(ui, layer, lines, theme);
            return None;
        }
        // The Object tool on a vector layer and on an endless canvas: the
        // picked lines' settings.
        if tool == Tool::Operation
            && (self.endless_line_properties(ui, arena, theme)
                || self.line_properties(ui, arena, theme))
        {
            return None;
        }
        // The Gradient or Object tool on a gradient layer: its gradient,
        // which stays editable.
        if self.edited_gradient_layer(arena).is_some()
            && let Some((layer, mut gradient)) = self.gradient_layer(arena)
        {
            ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
            let colors = [self.main, self.sub, self.drawing_color()];
            // A locked layer shows its gradient but takes no change.
            let unlocked = self.layer_info(arena).is_none_or(|info| !info.locked);
            let mut rows = Rows::property(&[], self.tool_palettes.headings, unlocked, theme);
            if fill::gradient_layer_properties(
                ui,
                &mut rows,
                &mut gradient,
                &mut self.gradient_work.stop,
                colors,
                &mut self.gradients,
            ) && unlocked
            {
                self.gradient_work.pending = Some((layer, gradient));
            }
            return None;
        }
        ui.spacing_mut().item_spacing.y = Density::of(ui).gap();
        let defaults = self.sub_tool_defaults(ui, tool, theme);
        let sub = self.toolbox.current();
        let hidden = sub.hidden.clone();
        let enabled = !sub.locked;
        let mut rows = Rows::property(&hidden, self.tool_palettes.headings, enabled, theme)
            .with_defaults(&defaults);
        self.sub_tool_rows(ui, &mut rows, tool, theme)
    }

    /// The current sub tool's slider rows' values as Sue Paint brings it
    /// (the settings Reset to Initial Settings puts back): its rows run
    /// over that sub tool, drawing nothing, and write them down. None
    /// for a sub tool Sue Paint does not bring.
    pub(crate) fn sub_tool_defaults(&mut self, ui: &mut Ui, tool: Tool, theme: &Theme) -> Defaults {
        let mut found = Defaults::new();
        let sub = self.toolbox.current();
        let Some(initial) = SubTool::builtin(sub.tool, &sub.name) else {
            return found;
        };
        let name = sub.name.clone();
        let kept = std::mem::replace(self.toolbox.current_mut(), SubTool { name, ..initial });
        {
            let mut values = Rows::values(&mut found, theme);
            let mut scratch = ui.new_child(egui::UiBuilder::new().invisible());
            let _ = self.sub_tool_rows(&mut scratch, &mut values, tool, theme);
        }
        *self.toolbox.current_mut() = kept;
        found
    }
}

/// The Hand tool's sub tools: Hand scrolls, Rotate turns the view.
///
/// Rotate's Snap angle (`SubTool::angle_step`, 0 for off): while it is
/// on the view turns in its steps, and Shift snaps by the same step
/// (CC-1).
fn hand_properties(ui: &mut Ui, rows: &mut Rows<'_>, sub: &mut SubTool) {
    rows.choice_u8(
        ui,
        "hand-mode",
        Category::Operation,
        &tr!("mode"),
        &mut sub.mode,
        &[tr!("scroll"), tr!("rotate")],
    );
    if sub.mode != 1 {
        return;
    }
    let mut snap = sub.angle_step > 0.0;
    if rows.check(
        ui,
        "hand-snap-angle",
        Category::Operation,
        &tr!("snap-angle"),
        Some(&tr!("snap-angle-hint")),
        &mut snap,
    ) {
        sub.angle_step = if snap { 45.0 } else { 0.0 };
    }
    if snap {
        rows.slider(
            ui,
            "hand-angle-step",
            Category::Operation,
            &tr!("step-of-angle"),
            &mut sub.angle_step,
            1.0..=90.0,
            &tr!("degrees-short"),
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_has_a_name_and_help_in_english() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut names = std::collections::BTreeSet::new();
        for category in Category::ALL {
            assert!(!category.label().is_empty(), "{category:?}");
            assert!(
                category.help().len() > category.label().len(),
                "{category:?}"
            );
            assert!(names.insert(category.label()), "{category:?} named twice");
        }
        // The list's order is the enum's.
        let mut sorted = Category::ALL;
        sorted.sort();
        assert_eq!(sorted, Category::ALL);
    }
}

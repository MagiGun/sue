//! Reduce Colors: to the colors of the open color set, or to the best few
//! of the picture's own.

use super::{Filtered, check, choice, note, whole};
use crate::pixel::palette::{Count, MOST, Mixing, Palette, Reduce};
use crate::select::Selection;
use egui::{Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sue_brush::pixel::dither::Dither;
use sue_wm::Theme;
use sue_wm::ui::Density;
use sue_wm::ui::tokens::hairline_width;

/// Where the colors of a Reduce Colors dialog come from.
#[derive(Clone, Debug)]
pub(crate) struct Reducing {
    /// The open color set: its name and its colors.
    set: (String, Palette),
    /// The colors of the layer, and of every layer once asked for.
    layer: Count,
    all: Option<Count>,
    /// The layers and cels that change with it when `every` is on.
    pub layers: Vec<Filtered>,
    /// The best `most` colors of the picture instead of the set's.
    best: bool,
    most: u32,
    /// Every layer and cel of the picture, not only this one.
    pub every: bool,
}

/// As many pixels as are counted to choose colors from; of a larger
/// picture rows are left out.
const COUNTED: usize = 1 << 20;

/// The colors of `layers` within `selection`.
fn count(layers: &[Filtered], selection: Option<&Selection>) -> Count {
    let all: usize = layers
        .iter()
        .map(|layer| layer.held.width() as usize * layer.held.height() as usize)
        .sum();
    let step = all.div_ceil(COUNTED).max(1);
    let mut count = Count::default();
    for layer in layers {
        let stride = layer.held.width().max(1) as usize * 4;
        let bytes = layer.held.bytes().unwrap_or_default();
        for (y, row) in bytes.chunks(stride).enumerate().step_by(step) {
            let Some(selection) = selection else {
                count.add(row);
                continue;
            };
            let y = y as i64 + layer.offset[1];
            let x = layer.offset[0];
            let inside = selection.part([x, y, x + (stride / 4) as i64, y + 1]);
            let picked: Vec<u8> = row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(inside)
                .filter(|(_, inside)| *inside > 127)
                .flat_map(|(pixel, _)| *pixel)
                .collect();
            count.add(&picked);
        }
    }
    count
}

impl Reducing {
    /// For `layer`, with the open color `set`, the other `layers` of the
    /// picture and what is selected. Also the settings it starts with.
    pub(crate) fn new(
        set: (String, Vec<[u8; 3]>),
        layer: &Filtered,
        layers: Vec<Filtered>,
        selection: Option<&Selection>,
    ) -> (Self, Reduce) {
        let (name, colors) = set;
        let state = Self {
            best: colors.is_empty(),
            set: (name, Palette::of(colors)),
            layer: count(std::slice::from_ref(layer), selection),
            all: None,
            layers,
            most: 16,
            every: false,
        };
        let reduce = Reduce {
            palette: state.palette(),
            mixing: Mixing::None,
            hard: true,
        };
        (state, reduce)
    }

    /// The colors it reduces to now.
    fn palette(&self) -> Palette {
        if self.best {
            let count = self.all.as_ref().filter(|_| self.every);
            Palette::of(count.unwrap_or(&self.layer).best(self.most as usize))
        } else {
            self.set.1
        }
    }
}

/// The settings of Reduce Colors.
pub(super) fn rows(
    ui: &mut Ui,
    state: &mut Reducing,
    reduce: &mut Reduce,
    selection: Option<&Selection>,
    theme: &Theme,
) {
    let mut from = u8::from(state.best);
    let sources = [tr!("reduce-to-set"), tr!("reduce-to-best")];
    let mut changed = choice(ui, "reduce-from", &sources, &mut from, theme);
    state.best = from == 1;
    if state.best {
        changed |= whole(
            ui,
            "reduce-count",
            &tr!("number-of-colors"),
            &mut state.most,
            2..=MOST as u32,
            theme,
        );
    } else {
        let (name, colors) = &state.set;
        note(
            ui,
            &tr!("reduce-set", name = name, count = colors.colors().len()),
            theme,
        );
    }
    swatches(ui, reduce.palette.colors(), theme);
    let (mut way, mut pattern) = match reduce.mixing {
        Mixing::None => (0, 2),
        Mixing::Ordered(dither) => {
            let index = Dither::ALL.iter().position(|found| *found == dither);
            (1, index.unwrap_or(2) as u8)
        }
        Mixing::Diffusion => (2, 2),
    };
    let ways = [
        tr!("reduce-plain"),
        tr!("reduce-pattern"),
        tr!("reduce-diffusion"),
    ];
    note(ui, &tr!("dithering"), theme);
    choice(ui, "reduce-way", &ways, &mut way, theme);
    if way == 1 {
        let names = [
            tr!("dither-checker"),
            "2 x 2".to_owned(),
            "4 x 4".to_owned(),
            "8 x 8".to_owned(),
        ];
        choice(ui, "reduce-dither", &names, &mut pattern, theme);
    }
    reduce.mixing = match way {
        0 => Mixing::None,
        1 => Mixing::Ordered(Dither::ALL[usize::from(pattern).min(Dither::ALL.len() - 1)]),
        _ => Mixing::Diffusion,
    };
    check(
        ui,
        "reduce-hard",
        &tr!("reduce-hard"),
        &mut reduce.hard,
        theme,
    );
    if state.layers.len() > 1
        && check(
            ui,
            "reduce-every",
            &tr!("reduce-every"),
            &mut state.every,
            theme,
        )
    {
        changed = true;
        if state.every && state.all.is_none() {
            state.all = Some(count(&state.layers, selection));
        }
    }
    if changed {
        reduce.palette = state.palette();
    }
}

/// The colors, side by side in one row.
fn swatches(ui: &mut Ui, colors: &[[u8; 3]], theme: &Theme) {
    let size = vec2(ui.available_width(), Density::of(ui).icon());
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let wide = rect.width() / colors.len().max(1) as f32;
    for (index, [r, g, b]) in colors.iter().enumerate() {
        let left = rect.left() + index as f32 * wide;
        let cell = Rect::from_min_max(pos2(left, rect.top()), pos2(left + wide, rect.bottom()));
        ui.painter()
            .rect_filled(cell, CornerRadius::ZERO, Color32::from_rgb(*r, *g, *b));
    }
    ui.painter().rect_stroke(
        rect,
        CornerRadius::ZERO,
        Stroke::new(hairline_width(), theme.border),
        StrokeKind::Inside,
    );
}

//! Edit, Pixel Art: what changes the colors and the pixels of small
//! pictures as a whole.

use sue_wm::{AppletContext, Call, Command, Facts, Flags, ItemState};

use super::when;
use crate::dialogs::filter::{FilterDialog, Filtered, reduce::Reducing};
use crate::dialogs::{Dialog, ResolutionDialog};
use crate::doc;
use crate::filters::Filter;
use crate::pixel::edit::Outline;
use crate::studio::SuePaint;

/// Works while the current layer is a raster layer.
fn on_raster(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(paint.basis(facts.arena).raster)
}

/// Works while a picture with sides is open.
fn in_picture(paint: &SuePaint, facts: &Facts<'_>, _: Call<'_>) -> ItemState {
    when(paint.picture().is_some() && !paint.endless(facts.arena))
}

/// Reduce Colors: its dialog over the current layer.
fn reduce(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let info = match paint.paintable(&cx.world.arena) {
        Ok(info) => info,
        Err(error) => {
            cx.fail(error);
            return;
        }
    };
    let Some(held) = doc::held(&cx.world.arena, info.id) else {
        return;
    };
    paint
        .color_sets
        .load(crate::colorsets::folder(cx).as_deref());
    let selection = paint.doc().and_then(|doc| doc.selection.clone());
    let layer = Filtered {
        id: info.id,
        held,
        offset: info.style.offset,
    };
    let set = paint.color_sets.set().map(|set| {
        let colors = set.cells.iter().flatten().map(|swatch| swatch.rgb);
        (set.name.clone(), colors.collect())
    });
    let (state, filter) = Reducing::new(
        set.unwrap_or_default(),
        &layer,
        paint.every_raster(&cx.world.arena, true),
        selection.as_ref(),
    );
    let mut dialog = FilterDialog::new(
        Filter::Reduce(filter),
        layer.id,
        layer.held,
        selection,
        layer.offset,
    );
    dialog.reducing = Some(Box::new(state));
    paint.dialog = Some(Dialog::Filter(dialog));
}

/// Every pixel of the main color, in every layer, becomes the sub color.
fn replace_everywhere(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let (main, sub) = (paint.main, paint.sub);
    paint.replace_everywhere(cx, main, sub);
}

fn set_from_layer(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.color_set_from(cx, false);
}

fn set_from_picture(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    paint.color_set_from(cx, true);
}

/// Outline: its dialog over the current layer, in the main color.
fn outline(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    let line = Outline {
        rgb: paint.main,
        inside: false,
        corners: false,
    };
    paint.filter_dialog(cx, Filter::Outline(line));
}

/// The picture, or with a selection what is selected, `times` as large,
/// every pixel a block.
fn enlarge(paint: &mut SuePaint, cx: &mut AppletContext<'_>, times: u32) {
    if paint.doc().is_some_and(|doc| doc.selection.is_some()) {
        let hard = crate::transform::Interpolation::Nearest;
        let kept = std::mem::replace(&mut paint.transform_prefs.interpolation, hard);
        paint.start_transform_in(cx, crate::transform::Mode::ScaleRotate, false);
        if let Some(session) = paint.transform.as_mut() {
            session.enlarge(times);
            paint.finish_transform(cx, true);
        }
        paint.transform_prefs.interpolation = kept;
        return;
    }
    let Some((old, dpi)) = super::edit::canvas_measures(paint, cx) else {
        return;
    };
    let resolution = ResolutionDialog {
        size: old.map(|side| side.saturating_mul(times)),
        old,
        dpi,
        keep: true,
        hard: true,
    };
    paint.resolution_ok(cx, &resolution);
}

fn twice(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    enlarge(paint, cx, 2);
}

fn three_times(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    enlarge(paint, cx, 3);
}

fn four_times(paint: &mut SuePaint, cx: &mut AppletContext<'_>, _: Call<'_>) {
    enlarge(paint, cx, 4);
}

/// The group, in the order of Edit, Pixel Art.
pub(super) const COMMANDS: &[Command<SuePaint>] = &[
    Command::new("pixel.outline", "pixel-outline-ellipsis", "edit", outline)
        .state(on_raster)
        .icon("border-effect")
        .with(Flags::RECORDABLE),
    Command::new("pixel.enlarge_2", "enlarge-2", "edit", twice)
        .state(in_picture)
        .icon("picture")
        .with(Flags::RECORDABLE),
    Command::new("pixel.enlarge_3", "enlarge-3", "edit", three_times)
        .state(in_picture)
        .icon("picture")
        .with(Flags::RECORDABLE),
    Command::new("pixel.enlarge_4", "enlarge-4", "edit", four_times)
        .state(in_picture)
        .icon("picture")
        .with(Flags::RECORDABLE),
    Command::new("pixel.reduce", "reduce-colors-ellipsis", "edit", reduce)
        .state(on_raster)
        .icon("palette-color-set")
        .with(Flags::RECORDABLE),
    Command::new(
        "pixel.replace_everywhere",
        "replace-main-with-sub-everywhere",
        "edit",
        replace_everywhere,
    )
    .state(in_picture)
    .icon("replace")
    .with(Flags::RECORDABLE),
    Command::new(
        "pixel.set_from_layer",
        "color-set-from-layer",
        "edit",
        set_from_layer,
    )
    .state(on_raster)
    .icon("palette-color-set"),
    Command::new(
        "pixel.set_from_picture",
        "color-set-from-picture",
        "edit",
        set_from_picture,
    )
    .state(in_picture)
    .icon("palette-color-set"),
];

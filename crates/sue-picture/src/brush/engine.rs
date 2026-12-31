//! A sub tool's brush on the brush engine (`sue-brush`): what every new
//! stroke paints with.
//!
//! A sub tool keeps its brush as the legacy [`Tip`] the Tool Property
//! palette edits. [`preset_of`] reads it as a [`BrushPreset`]: for a
//! built-in sub tool whose tip is as Sue ships it, the built-in preset
//! itself (with every paint behaviour the old text has no word for:
//! spray, a dual brush, a watercolor edge); for a tip someone changed,
//! the tip's text read as a preset, with what of the built-in the text
//! says nothing of kept (`sue_brush::presets::keep_unsaid`).
//! [`line_brush`] adds the tip's pictures, kept by hash, so a stroke
//! paints the same in any run and a vector line keeps what it needs to
//! be painted again.

use std::sync::Arc;

use sue_brush::paint::Resources;
use sue_core::txn::{RasterEdit, RasterPatch};
use sue_core::{EntityId, RasterTile2D};
use sue_model::BrushPreset;
use sue_model::brush::{PictureRef, TipSource};

use super::legacy::Tip;
use crate::vector::{BrushPicture, LineBrush};

/// The built-in preset of tool `key` (`pen`, `pencil`, `brush`,
/// `airbrush`, `decoration`, `eraser`) named `name`, if Sue ships one.
#[must_use]
pub fn builtin(key: &str, name: &str) -> Option<BrushPreset> {
    sue_brush::presets::of_tool(key)
        .into_iter()
        .find(|preset| preset.name == name)
}

/// `true` when `preset` paints as a plain round tip, laid as coverage in
/// one ink; `false` when the engine lays it through its paint behaviours
/// (dabs that build up, mixing, pictures, paper, spray, color jitter).
#[must_use]
pub fn is_plain(preset: &BrushPreset) -> bool {
    sue_brush::worker::Brush::new(preset.clone(), [0.0; 3]).is_plain()
}

/// `preset` with what the legacy text cannot say left out, so two
/// presets compare by what a tip holds.
fn as_tip_says(preset: &BrushPreset) -> Vec<u8> {
    let mut plain = BrushPreset::from_legacy_text(&sue_brush::presets::legacy_text(preset));
    plain.tip = TipSource::Round;
    plain.input = sue_model::brush::InputSettings::default();
    plain.to_bytes()
}

/// The preset `tip` paints with, `base` the built-in preset its sub tool
/// was made from (see the module).
#[must_use]
pub fn preset_of(tip: &Tip, base: Option<&BrushPreset>) -> BrushPreset {
    let read = BrushPreset::from_legacy_text(&tip.to_text());
    let Some(base) = base else {
        return read;
    };
    if as_tip_says(&read) == as_tip_says(base) {
        // As Sue ships it: the preset itself.
        let mut preset = base.clone();
        preset.tip = read.tip;
        return preset;
    }
    // Changed: the tip's settings, and what of the built-in the tip's
    // text has no word for (its behaviours, its paper's size and mode,
    // how it mixes, its other bindings).
    sue_brush::presets::keep_unsaid(base, read)
}

/// The brush `tip` paints with on the engine (see [`preset_of`]), its
/// tip pictures kept by hash.
#[must_use]
pub fn line_brush(tip: &Tip, base: Option<&BrushPreset>) -> LineBrush {
    let mut preset = preset_of(tip, base);
    sue_brush::input::confirm_pen_landing(&mut preset);
    let mut pictures = Vec::new();
    if let TipSource::Images {
        pictures: refs,
        keep_colors,
        ..
    } = &mut preset.tip
    {
        let count = tip.shape_count.max(1);
        let mut kept = Vec::new();
        for id in tip.shape..tip.shape.saturating_add(count) {
            if let Some(picture) = super::legacy::shape(id)
                .as_deref()
                .and_then(|shape| BrushPicture::of_tip(shape, *keep_colors && !preset.erase))
            {
                let hash = picture.hash();
                kept.push(PictureRef::Hash(hash));
                pictures.push((hash, picture));
            }
        }
        if kept.is_empty() {
            // No picture to stamp: the round tip.
            preset.tip = TipSource::Round;
        } else {
            *refs = kept;
        }
    }
    LineBrush { preset, pictures }
}

/// The pictures `brush` reads, decoded, as the engine takes them.
#[must_use]
pub fn resources(brush: &LineBrush) -> Resources {
    brush.resources()
}

/// What a stroke changed in `after` against `before` (the same raster
/// before the stroke, a snapshot), over the layer pixels `rects` (`[x0,
/// y0, x1, y1]`), tile by tile, as one edit of layer `id` under `label`.
#[must_use]
pub fn edit_between(
    id: EntityId,
    label: &str,
    before: &RasterTile2D,
    after: &RasterTile2D,
    rects: &[[i32; 4]],
) -> RasterEdit {
    const TILE: i32 = 64;
    let (width, height) = (after.width() as i32, after.height() as i32);
    let mut tiles: Vec<[i32; 2]> = Vec::new();
    for rect in rects {
        let (x0, y0) = (rect[0].max(0), rect[1].max(0));
        let (x1, y1) = (rect[2].min(width), rect[3].min(height));
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        for ty in y0.div_euclid(TILE)..=(y1 - 1).div_euclid(TILE) {
            for tx in x0.div_euclid(TILE)..=(x1 - 1).div_euclid(TILE) {
                tiles.push([tx, ty]);
            }
        }
    }
    tiles.sort_unstable();
    tiles.dedup();
    let patches = tiles
        .into_iter()
        .filter_map(|[tx, ty]| {
            let (x, y) = (tx * TILE, ty * TILE);
            let (w, h) = ((x + TILE).min(width) - x, (y + TILE).min(height) - y);
            let (x, y, w, h) = (x as u32, y as u32, w as u32, h as u32);
            RasterPatch::between(before, after, [x, y, w, h]).filter(|patch| !patch.is_same())
        })
        .collect();
    RasterEdit::new(id, label, patches)
}

/// The shared pictures of `brush`, for strokes that hold them.
#[must_use]
pub fn shared(brush: LineBrush) -> Arc<LineBrush> {
    Arc::new(brush)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Tool, Toolbox};

    #[test]
    fn every_built_in_sub_tool_paints_with_its_own_preset() {
        let toolbox = Toolbox::default();
        for (tool, key) in [
            (Tool::Pen, "pen"),
            (Tool::Pencil, "pencil"),
            (Tool::Brush, "brush"),
            (Tool::Airbrush, "airbrush"),
            (Tool::Decoration, "decoration"),
            (Tool::Eraser, "eraser"),
        ] {
            for sub in toolbox.subs(tool) {
                let base = builtin(key, &sub.name).expect("a built-in preset");
                let preset = preset_of(&sub.tip, Some(&base));
                let mut expected = base.clone();
                expected.tip = preset.tip.clone();
                assert_eq!(
                    preset.to_bytes(),
                    expected.to_bytes(),
                    "{key} {}: the built-in preset, every behaviour kept",
                    sub.name
                );
                let brush = line_brush(&sub.tip, Some(&base));
                if let TipSource::Images { pictures, .. } = &brush.preset.tip {
                    assert!(
                        pictures.iter().all(|p| matches!(p, PictureRef::Hash(_))),
                        "{}: pictures by hash",
                        sub.name
                    );
                    assert_eq!(brush.pictures.len(), pictures.len(), "{}", sub.name);
                }
            }
        }
    }

    /// How much of one core each built-in brush takes for a second of a
    /// quick line (3,000 px): over 100 % it falls behind the pen there.
    /// Then what one frame of it costs, its moving end drawn anew.
    /// `SUE_BRUSH=<part of a name>` measures only those.
    #[test]
    #[ignore = "a benchmark: prints a table"]
    fn how_long_every_brush_takes_on_one_core() {
        use sue_brush::input::{Device, Kind, Sample, Settings};
        use sue_brush::worker::{Brush, Canvas, StrokeWorker};
        const FRAMES: u32 = 60;
        let only = std::env::var("SUE_BRUSH").unwrap_or_default();
        let sizes: Vec<f32> = std::env::var("SUE_SIZE")
            .map(|text| text.split(' ').filter_map(|s| s.parse().ok()).collect())
            .unwrap_or_else(|_| vec![0.0, 100.0, 400.0]);
        let pool = Arc::new(sue_core::JobPool::new(1));
        let toolbox = Toolbox::default();
        let layer = RasterTile2D::blank(4096, 4096, sue_core::PixelFormat::Rgba8).expect("a layer");
        let samples: Vec<Sample> = (0..FRAMES * 4)
            .map(|k| {
                let t = f64::from(k) / f64::from(FRAMES * 4);
                let (x, y) = (550.0 + 3000.0 * t, 2000.0 + 300.0 * (t * 7.0).sin());
                let kind = if k == 0 { Kind::Down } else { Kind::Move };
                let pressure = (0.3 + 0.6 * (t * 3.1).sin()) as f32;
                Sample::new(kind, [x as f32, y as f32], 1.0 + t).pressing(pressure)
            })
            .collect();
        let mut rows = Vec::new();
        for (tool, key) in [
            (Tool::Pen, "pen"),
            (Tool::Pencil, "pencil"),
            (Tool::Brush, "brush"),
            (Tool::Airbrush, "airbrush"),
            (Tool::Decoration, "decoration"),
            (Tool::Eraser, "eraser"),
        ] {
            for sub in toolbox.subs(tool) {
                if !format!("{key}.{}", sub.name).contains(&only) {
                    continue;
                }
                let base = builtin(key, &sub.name).expect("a built-in preset");
                for size in &sizes {
                    let mut tip = sub.tip;
                    if *size > 0.0 {
                        tip.size = *size;
                    }
                    let line = line_brush(&tip, Some(&base));
                    let brush = Brush::new(line.preset.clone(), [0.1, 0.2, 0.5])
                        .with(line.resources(), [0.9, 0.6, 0.1]);
                    // `per` samples a frame, each frame waited for.
                    let took = |per: usize| {
                        let canvas = Canvas {
                            snapshot: Some(layer.clone()),
                            ..Canvas::default()
                        };
                        let start = sue_core::clock::Instant::now();
                        let mut worker = StrokeWorker::start_on(
                            Arc::clone(&pool),
                            &brush,
                            Settings::new(Device::Pen),
                            canvas,
                        );
                        for frame in samples.chunks(per) {
                            worker.push_all(frame);
                            let _ = worker.poll();
                            while worker.is_busy() || worker.waiting() > 0 {
                                std::thread::sleep(std::time::Duration::from_micros(100));
                                let _ = worker.poll();
                            }
                        }
                        let took = start.elapsed().as_secs_f64();
                        worker.abandon();
                        took
                    };
                    let (all, framed) = (took(samples.len()), took(4));
                    let frame = framed * 1000.0 / f64::from(FRAMES);
                    let name = format!("{key}.{} {} px", sub.name, tip.size);
                    rows.push((all * 100.0, frame, name));
                }
            }
        }
        rows.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (share, frame, name) in rows {
            println!("{share:>7.0} % {frame:>7.1} ms  {name}");
        }
    }

    #[test]
    fn a_changed_tip_keeps_the_behaviours_it_has_no_word_for() {
        let base = sue_brush::presets::builtin()
            .into_iter()
            .find(|preset| {
                preset
                    .extra
                    .iter()
                    .any(|(key, _)| !key.starts_with(BrushPreset::LEGACY))
            })
            .expect("a built-in brush with behaviours");
        let mut tip = Tip::from_text(&sue_brush::presets::legacy_text(&base));
        tip.size *= 2.0;
        let preset = preset_of(&tip, Some(&base));
        assert!(
            (preset.value(sue_model::brush::param::SIZE).unwrap_or(0.0) - tip.size).abs() < 1e-3
        );
        for (key, bytes) in &base.extra {
            if !key.starts_with(BrushPreset::LEGACY) {
                assert_eq!(preset.extra(key), Some(bytes.as_slice()), "{key} kept");
            }
        }
    }
}

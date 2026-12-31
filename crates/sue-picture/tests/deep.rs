//! Pictures of 16 bits a channel, from the tools to the files: gradients,
//! airbrush, blur and transforms stay smooth under a strong correction,
//! where 8 bits show steps.

use sue_brush::input::{Device, Kind, Sample, Settings};
use sue_brush::worker::{Brush, Canvas, Stroke};
use sue_core::{Arena, EntityId, PixelFormat, RasterTile2D, ReversibleTransaction, UndoStack};
use sue_picture::composite::{RenderOptions, flatten};
use sue_picture::depth::{self, float_rows};
use sue_picture::doc::{self, NewPicture};
use sue_picture::filters::Filter;
use sue_picture::gradient::{Lay, Look};
use sue_picture::{at_depth, transform};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 32;

/// 40% to 45% gray spread over black to white.
const STRONG: Filter = Filter::Levels {
    black: 0.4,
    white: 0.45,
    gamma: 1.0,
    out_black: 0.0,
    out_white: 1.0,
};

struct Page {
    arena: Arena,
    history: UndoStack<Arena>,
    picture: EntityId,
    layer: EntityId,
}

impl Page {
    fn new(deep: bool) -> Self {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (create, picture) = doc::create(&NewPicture {
            width: WIDTH,
            height: HEIGHT,
            paper: None,
            deep,
            ..NewPicture::default()
        })
        .unwrap();
        history.apply(&mut arena, create).unwrap();
        let layer = doc::layers(&arena, picture).last().unwrap().id;
        Self {
            arena,
            history,
            picture,
            layer,
        }
    }

    fn apply(&mut self, edit: impl ReversibleTransaction<Arena> + 'static) {
        self.history.apply(&mut self.arena, edit).unwrap();
    }

    fn raster(&self) -> RasterTile2D {
        doc::raster(&self.arena, self.layer).unwrap().clone()
    }

    fn flat(&self) -> RasterTile2D {
        flatten(&self.arena, self.picture, RenderOptions::default()).unwrap()
    }

    /// A gradient from 40% to 45% gray across the layer.
    fn gradient(&mut self) {
        let look = Look {
            map: sue_picture::gradient_map::GradientMap::of(&[
                sue_picture::gradient_map::Stop::new(0.0, [102; 3]),
                sue_picture::gradient_map::Stop::new(1.0, [115; 3]),
            ])
            .unwrap(),
            ..Look::default()
        };
        let line = [[0.0, 0.0], [WIDTH as f32, 0.0]];
        let edit = doc::rewrite_deep(&self.arena, self.layer, "Gradient", |pixels, w, h| {
            at_depth!(pixels, pixels => {
                sue_picture::gradient::lay(pixels, [w, h], [0, 0], line, &look, &Lay::default());
            });
        })
        .unwrap()
        .unwrap();
        self.apply(edit);
    }

    fn filter(&mut self, filter: Filter) {
        let edit = doc::rewrite_deep(&self.arena, self.layer, "Filter", |pixels, w, h| {
            at_depth!(pixels, pixels => filter.apply(pixels, w, h, None, [0, 0]));
        })
        .unwrap()
        .unwrap();
        self.apply(edit);
    }

    fn airbrush(&mut self) {
        let mut preset = sue_brush::presets::find("sue.airbrush.soft").unwrap();
        preset.set(sue_model::brush::param::SIZE, 700.0);
        let brush = Brush::new(preset, [0.0, 0.0, 0.0]);
        let raster = doc::raster_to_edit(&self.arena, self.layer).unwrap();
        let canvas = Canvas {
            snapshot: Some(raster.clone()),
            ..Canvas::default()
        };
        let mut settings = Settings::new(Device::Pen);
        settings.seed = 7;
        let mut stroke = Stroke::on(&brush, settings, 1, canvas);
        let at = [512.0, 16.0];
        let mut queue = std::collections::VecDeque::from([
            Sample::new(Kind::Down, at, 1.0).pressing(0.3),
            Sample::new(Kind::Move, [514.0, 16.0], 1.1).pressing(0.3),
            Sample::new(Kind::Up, [514.0, 16.0], 1.2),
        ]);
        stroke.update(&mut queue, None, None).unwrap();
        stroke.prepare(&raster, self.layer, "Stroke");
        let edit = stroke.take_edit().unwrap().unwrap();
        self.apply(edit);
    }
}

/// How many different red values the middle row holds.
fn levels(raster: &RasterTile2D) -> usize {
    let start = (raster.height() / 2 * raster.width()) as usize * 4;
    let mut row: Vec<u16> = raster.samples16().unwrap()[start..][..raster.width() as usize * 4]
        .iter()
        .step_by(4)
        .copied()
        .collect();
    row.sort_unstable();
    row.dedup();
    row.len()
}

/// The largest step between neighbors of the middle row, in 8-bit levels.
fn largest_step(raster: &RasterTile2D) -> f32 {
    let start = (raster.height() / 2 * raster.width()) as usize * 4;
    let row: Vec<f32> = raster.samples16().unwrap()[start..][..raster.width() as usize * 4]
        .iter()
        .step_by(4)
        .map(|value| f32::from(*value) / 257.0)
        .collect();
    row.windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_gradient_stays_smooth_under_strong_levels() {
    let mut found = Vec::new();
    for deep in [false, true] {
        let mut page = Page::new(deep);
        page.gradient();
        assert_eq!(page.raster().is_deep(), deep);
        page.filter(STRONG);
        found.push((levels(&page.raster()), largest_step(&page.raster())));
    }
    println!("levels and largest step, 8 bits then 16: {found:?}");
    let [(few, coarse), (many, fine)] = found[..] else {
        panic!("two depths");
    };
    assert!(few <= 15 && coarse > 15.0);
    assert!(many > 900 && fine < 1.0, "{many} levels, steps of {fine}");
}

#[test]
fn airbrush_blur_and_scaling_stay_smooth() {
    let mut rows = Vec::new();
    for deep in [false, true] {
        let mut page = Page::new(deep);
        page.filter_white();
        page.airbrush();
        let brushed = levels(&page.raster());
        page.filter(Filter::GaussianBlur { radius: 6.0 });
        let blurred = levels(&page.raster());
        // Scaled to half its width and back up: read between the pixels.
        let raster = doc::raster_to_edit(&page.arena, page.layer).unwrap();
        let mut scaled = raster.clone();
        let mut carried = transform::Carried::lift(&raster, None).unwrap();
        carried.bare(&mut scaled, false);
        let (wide, high) = (raster.width() as f32 * 1.37, raster.height() as f32);
        let quad = [
            [-100.0, 0.0],
            [wide - 100.0, 0.0],
            [wide - 100.0, high],
            [-100.0, high],
        ];
        let render = carried.render(
            &scaled,
            transform::Placement::Quad(quad),
            transform::Interpolation::Smooth,
        );
        let made = render.run(1, &|| false).unwrap();
        carried.put(&mut scaled, made);
        let edit = doc::rewrite_deep(&page.arena, page.layer, "Scale", |pixels, _, _| {
            at_depth!(pixels, pixels => {
                pixels.copy_from_slice(&sue_core::Depth::read(&scaled).unwrap());
            });
        })
        .unwrap()
        .unwrap();
        page.apply(edit);
        assert_eq!(raster.is_deep(), deep);
        let scaled = levels(&page.raster());
        rows.push([brushed, blurred, scaled]);
    }
    println!("airbrush, blur, scale, 8 bits then 16: {rows:?}");
    for (few, many) in rows[0].iter().zip(rows[1]) {
        assert!(*few <= 256 && many > 2 * few, "{rows:?}");
    }
}

impl Page {
    /// The whole layer white.
    fn filter_white(&mut self) {
        let edit = doc::rewrite(&self.arena, self.layer, "White", |pixels, _, _| {
            pixels.fill(255);
        })
        .unwrap()
        .unwrap();
        self.apply(edit);
    }
}

#[test]
fn undo_redo_and_a_saved_file_give_every_bit_back() {
    let mut page = Page::new(true);
    page.gradient();
    let gradient = page.raster();
    page.filter(STRONG);
    let strong = page.raster();
    assert!(strong != gradient);
    page.history.undo(&mut page.arena).unwrap();
    assert!(page.raster() == gradient);
    page.history.redo(&mut page.arena).unwrap();
    assert!(page.raster() == strong);
    let mut file = sue_core::SueFile::new();
    file.set_arena(&page.arena);
    let mut types = sue_core::ComponentRegistry::new();
    sue_model::register(&mut types);
    let back = sue_core::SueFile::from_bytes(&file.to_bytes())
        .unwrap()
        .arena(&types)
        .unwrap();
    assert!(depth::is_deep(&back, page.picture));
    assert!(doc::raster(&back, page.layer).unwrap() == &strong);
    // To 8 bits it is what it looked like, and undo brings the rest back.
    let round = depth::convert(&page.arena, page.picture, false).unwrap();
    page.apply(round);
    assert!(!depth::is_deep(&page.arena, page.picture) && !page.raster().is_deep());
    assert_eq!(page.raster().bytes(), strong.bytes());
    page.history.undo(&mut page.arena).unwrap();
    assert!(page.raster() == strong && depth::is_deep(&page.arena, page.picture));
    assert!(depth::convert(&page.arena, page.picture, true).is_none());
}

#[test]
fn a_picture_made_16_bits_paints_16_bits_from_then_on() {
    let mut page = Page::new(false);
    page.gradient();
    let before = page.raster();
    let deepen = depth::convert(&page.arena, page.picture, true).unwrap();
    page.apply(deepen);
    assert_eq!(page.raster().bytes(), before.bytes(), "no pixel changed");
    page.filter(Filter::GaussianBlur { radius: 20.0 });
    assert!(page.raster().is_deep());
    assert!(levels(&page.raster()) > 500);
    page.history.undo(&mut page.arena).unwrap();
    assert_eq!(page.raster().bytes(), before.bytes());
    assert!(
        page.raster()
            .fine()
            .is_none_or(|fine| fine.iter().all(|part| *part == 0))
    );
}

#[test]
fn correction_layers_merging_and_flattening_work_in_16_bits() {
    let mut found = Vec::new();
    for deep in [false, true] {
        let mut page = Page::new(deep);
        page.gradient();
        let text = STRONG.to_text().unwrap();
        let (edit, _) =
            doc::new_correction(&page.arena, page.picture, Some(page.layer), "Levels", &text);
        page.apply(edit);
        let flat = page.flat();
        assert_eq!(flat.is_deep(), deep);
        // A half opaque layer over the gradient, merged down.
        let (add, top) =
            doc::add_raster_layer(&page.arena, page.picture, Some(page.layer), "Top".into(), {
                Some([102, 102, 102, 128])
            })
            .unwrap();
        page.apply(add);
        let (merge, id) = doc::merge_down(&page.arena, page.picture, top).unwrap();
        page.apply(merge);
        let merged = doc::raster(&page.arena, id).unwrap();
        found.push((levels(&flat), levels(merged)));
    }
    println!("correction layer, merged: {found:?}");
    assert!(found[0].0 <= 15 && found[1].0 > 900, "{found:?}");
    assert!(found[0].1 <= 15 && found[1].1 > 300, "{found:?}");
}

#[test]
fn a_photoshop_document_carries_the_picture_at_full_depth() {
    let mut page = Page::new(true);
    page.gradient();
    page.filter(STRONG);
    let (bytes, _) = sue_picture::psd_io::encode(&page.arena, page.picture, false).unwrap();
    let psd = sue_io::psd::decode_psd(&bytes).unwrap();
    assert!(psd.deep);
    let mut other = Page::new(true);
    let below = other.layer;
    let edit = sue_picture::psd_io::import(&other.arena, other.picture, None, &psd).unwrap();
    other.apply(edit);
    let layer = doc::layers(&other.arena, other.picture)
        .into_iter()
        .rfind(|info| info.id != below)
        .unwrap();
    let back = doc::raster(&other.arena, layer.id).unwrap();
    assert!(back.samples16() == page.raster().samples16());
    let merged = RasterTile2D::from_samples16(
        WIDTH,
        HEIGHT,
        PixelFormat::Rgba8,
        &psd.merged
            .iter()
            .zip(&psd.merged_fine)
            .map(|(byte, fine)| sue_core::join16(*byte, *fine))
            .collect::<Vec<u16>>(),
    )
    .unwrap();
    assert!(levels(&merged) > 900);
}

#[test]
fn float_rows_give_the_picture_and_a_layer_at_full_depth() {
    let mut page = Page::new(true);
    page.gradient();
    let mut rows = Vec::new();
    let size = float_rows(
        &page.arena,
        page.picture,
        None,
        RenderOptions::default(),
        None,
        false,
        |y, row| {
            assert_eq!(
                (y as usize * row.len(), row.len()),
                (rows.len(), WIDTH as usize * 4)
            );
            rows.extend_from_slice(row);
        },
    );
    assert_eq!(size, Some([WIDTH, HEIGHT]));
    let samples = page.raster().samples16().unwrap();
    for (float, sample) in rows.iter().zip(&samples) {
        assert!((float * 65535.0 - f32::from(*sample)).abs() < 0.51);
    }
    let mut linear = Vec::new();
    let options = RenderOptions::default();
    let layer = Some(page.layer);
    float_rows(
        &page.arena,
        page.picture,
        layer,
        options,
        None,
        true,
        |_, row| {
            linear.extend_from_slice(row);
        },
    );
    assert!((linear[0] - 0.1329).abs() < 0.001, "{}", linear[0]);
    assert!((linear[3] - 1.0).abs() < 1e-6);
    assert!(
        float_rows(
            &page.arena,
            page.layer,
            None,
            options,
            None,
            false,
            |_, _| {}
        )
        .is_none()
    );
}

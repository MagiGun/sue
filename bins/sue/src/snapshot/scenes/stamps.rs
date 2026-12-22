//! Round-trip colored .sut tips, draw them as editable vector dabs and
//! replay a saved project from its embedded samples. This is entirely
//! local artwork. No installed materials enter the sample.

use super::{Tour, readme_art as art};
use std::path::Path;
use sue_core::EntityId;
use sue_io::brushes::sut::{self, TipPicture};
use sue_model::brush::{BrushPreset, EngineKind, Pick, PictureRef, TipSource, param};
use sue_paint::{brush::Tip, decoration, doc, vector};
use sue_wm::{AppletContext, ArenaEdit, FilePick, ShellRequest};

const SIZE: [u32; 2] = [1120, 832];
const SIDE: u32 = 224;
const STEM: [f32; 3] = [0.55, 0.70, 0.53];

fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| {
        (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t.clamp(0., 1.)).round() as u8
    })
}

/// Round leaves seen at a slight slant. The radiating veins start at
/// the petiole, a little off the center of the leaf.
fn leaf(x: f32, y: f32, dark: bool) -> Option<[u8; 3]> {
    let y = y / 0.86;
    let a = y.atan2(x);
    let radius = 0.907 + 0.032 * (a * 9.).sin() + 0.015 * (a * 17.).cos();
    let d = x.hypot(y);
    if d > radius {
        return None;
    }
    let (x, y) = (x + 0.12, y - 0.14);
    let r = x.hypot(y);
    let t = y.atan2(x) + r * 0.075;
    let rib = (4.5 * t).sin().abs();
    let vein = rib * r;
    let base = if dark { [22, 77, 82] } else { [33, 111, 101] };
    let lime = if dark {
        [46, 128, 116]
    } else {
        [140, 180, 116]
    };
    let body = blend(
        base,
        lime,
        0.38 + 0.26 * (t + 2.2).cos() - 0.34 * y + 0.16 * (t * 9.).sin() - 0.08 * r,
    );
    if r < 0.045 {
        return Some([215, 211, 136]);
    }
    if vein < 0.049 * (1. - d).max(0.015) && d < radius - 0.03 {
        return Some(blend(lime, [219, 218, 154], 0.62 - d * 0.55));
    }
    // Shorter forked veins stop just inside the scalloped edge.
    let fork = ((r - 0.20 * rib * r) * 25.).sin();
    let tint = if fork > 0.98 && d < 0.80 && r > 0.25 {
        0.18
    } else {
        0.0
    };
    Some(blend(body, lime, tint))
}

/// A five-petaled nasturtium. Petals are separate lobes. Each has a
/// darker throat, radiating marks and a cut edge.
fn flower(x: f32, y: f32, gold: bool) -> Option<[u8; 3]> {
    let mut result = None;
    let outer = if gold { [255, 191, 62] } else { [248, 83, 61] };
    let light = if gold {
        [255, 235, 153]
    } else {
        [255, 154, 108]
    };
    let deep = if gold { [208, 65, 18] } else { [161, 27, 50] };
    for i in [0, 2, 4, 1, 3] {
        let angle = std::f32::consts::TAU * i as f32 / 5. + 0.18;
        let (sn, cs) = angle.sin_cos();
        let u = x * cs + y * sn;
        let v = y * cs - x * sn;
        let r = u.hypot(v);
        let a = u.atan2(v);
        let edge = (u / (0.36 + 0.15 * v)).powi(2) + ((v - 0.48) / 0.46).powi(2);
        if v < 0.015 || edge > 1. + 0.044 * (a * 19.).sin() + 0.026 * (a * 43.).cos() {
            continue;
        }
        let warm = blend(
            outer,
            light,
            0.09 + 0.54 * u + 0.23 * v + 0.08 * (a * 16.).sin() + i as f32 * 0.025,
        );
        let mut color = blend(deep, warm, (r - 0.17) * 2.1);
        if v < 0.38 + (a * 9.).cos() * 0.08 && a.abs() < 0.46 {
            color = blend([255, 214, 72], light, v * 2.);
        }
        if a.abs() < 0.46
            && (a * 23.).sin().abs() < 0.10
            && r > 0.15
            && r < 0.56 + 0.05 * (a * 17.).cos()
        {
            color = deep;
        }
        if edge > 0.954 && v > 0.43 {
            color = blend(color, light, 0.52);
        }
        result = Some(color);
    }
    if x.hypot(y) < 0.118 {
        result = Some([98, 32, 38]);
    }
    for i in 0..7 {
        let (s, c) = (std::f32::consts::TAU * i as f32 / 7.).sin_cos();
        if (x + 0.115 * s).hypot(y + 0.100 * c) < 0.033 {
            return Some([255, 232, 130]);
        }
    }
    result
}

const NAMES: [&str; 4] = ["Jade leaf", "Lime leaf", "Marigold", "Vermilion"];

fn make_tip(dir: &Path, index: usize) -> Result<Tip, String> {
    let name = NAMES[index];
    let mut rgba = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let mut colors = [0u32; 3];
            let mut count = 0;
            for (dx, dy) in [(0.25, 0.25), (0.25, 0.75), (0.75, 0.25), (0.75, 0.75)] {
                let x = (x as f32 + dx) * 2. / SIDE as f32 - 1.;
                let y = (y as f32 + dy) * 2. / SIDE as f32 - 1.;
                let paint = if index < 2 {
                    leaf(x, y, index == 0)
                } else {
                    flower(x, y, index == 2)
                };
                if let Some(rgb) = paint {
                    count += 1;
                    for i in 0..3 {
                        colors[i] += u32::from(rgb[i]);
                    }
                }
            }
            rgba.extend(colors.map(|v| (v / count.max(1)) as u8));
            rgba.push(((count * 255 + 2) / 4) as u8);
        }
    }
    let picture = TipPicture {
        png: sue_io::encode_png_rgba(SIDE, SIDE, &rgba).map_err(|e| e.to_string())?,
    };
    let hash = picture.hash();
    let mut preset = BrushPreset::new(name);
    preset.engine = EngineKind::Dab;
    preset.spacing = sue_model::brush::Spacing::Ratio;
    preset.set(param::SIZE, 144.);
    preset.set(param::SPACING, 0.97);
    preset.tip = TipSource::Images {
        pictures: vec![PictureRef::Hash(hash)],
        pick: Pick::Sequence,
        keep_colors: true,
    };
    let bytes = sut::export(&preset, &|id: &[u8; 32]| {
        (*id == hash).then(|| picture.png.clone())
    })?;
    let file = format!("{name}.sut");
    sue_platform::fs::write_new(&dir.join(&file), &bytes).map_err(|e| e.to_string())?;
    let source = sue_io::brushes::read(&file, &bytes)?
        .into_iter()
        .next()
        .ok_or("Empty brush")?;
    let tip = decoration::imported_tip(&source, None).ok_or("Image import failed")?;
    if !tip.keep_colors {
        return Err(format!("{name} lost its colors"));
    }
    Ok(tip)
}

fn inks(cx: &mut AppletContext<'_>, tips: &[Tip]) -> Option<EntityId> {
    let [w, h] = SIZE;
    let (page, _, paper) = art::new_picture(cx, "Nasturtiums", w, h)?;
    art::rename(cx, paper, "Night garden");
    let background = doc::rewrite(&cx.world.arena, paper, "Ground", |pixels, _, _| {
        for (n, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let d = (n as u32 / w) as f32 / h as f32;
            let [r, g, b] = blend([12, 36, 53], [19, 67, 70], d);
            pixel.copy_from_slice(&[r, g, b, 255]);
        }
    })
    .ok()??;
    cx.apply(ArenaEdit(doc::Edit::new("Ground").then(background)))
        .ok()?;
    for (root, control, head) in [
        ([840., 880.], [617., 613.], [868., 147.]),
        ([906., 850.], [476., 661.], [549., 112.]),
        ([763., 850.], [72., 651.], [190., 310.]),
        ([430., 740.], [181., 341.], [420., 259.]),
        ([735., 708.], [838., 308.], [1133., 457.]),
        ([754., 648.], [755., 256.], [597., 230.]),
        ([905., 497.], [972., 268.], [1064., 216.]),
        ([289., 628.], [118., 523.], [0., 547.]),
        ([550., 594.], [668., 424.], [551., 401.]),
    ] {
        art::stroke(
            cx,
            paper,
            art::pen(5.5),
            STEM,
            &art::curve(root, control, head, 60),
            "Stems",
        );
    }
    let mut lines = Vec::new();
    for (which, x, y, diameter, turn) in [
        (0, 94., 568., 294., -33.),
        (0, 488., 520., 329., 152.),
        (0, 1040., 244., 245., 42.),
        (0, 995., 659., 401., -22.),
        (0, 680., 194., 274., 36.),
        (0, 376., 212., 195., -44.),
        (1, 578., 123., 178., -31.),
        (1, 848., 550., 244., 43.),
        (1, 356., 651., 303., -24.),
        (1, 186., 322., 254., -36.),
        (1, 987., 398., 163., -12.),
        (1, 636., 742., 250., -122.),
        (2, 858., 177., 279., 17.),
        (2, 525., 507., 181., -11.),
        (2, 206., 585., 161., -35.),
        (3, 404., 321., 359., -25.),
        (3, 743., 389., 225., 16.),
        (3, 895., 704., 212., -37.),
    ] {
        let mut tip = tips[which];
        tip.size = diameter;
        tip.angle = turn;
        lines.push(vector::figure_engine_line(
            &[[x, y], [x + 1., y]],
            tip,
            [[0., 0., 1.]; 2],
            false,
        ));
    }
    let (edit, id) = doc::add_vector_lines(
        &cx.world.arena,
        page,
        Some(paper),
        "Petals and leaves".to_owned(),
        &lines,
    )
    .ok()?;
    cx.apply(ArenaEdit(edit)).ok()?;
    Some(id)
}

pub(super) fn create(tour: &mut Tour<'_>) -> Result<EntityId, String> {
    let tips = (0..NAMES.len())
        .map(|i| make_tip(tour.dir, i))
        .collect::<Result<Vec<_>, _>>()?;
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, |cx| {
            inks(cx, &tips)
        })
        .ok_or_else(|| "Could not create stamp scene".to_owned())
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1366, 768];
    let layer = create(tour)?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.brush");
    tour.shoot_entering("garden", 12)?;
    let path = tour.dir.join("Nasturtiums.sue");
    if path.exists() {
        return Err("Existing project".to_owned());
    }
    tour.runtime.save_project_to(&path)?;
    let file = sue_core::SueFile::from_bytes(&std::fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let arena = file
        .arena(&sue_model::registry())
        .map_err(|e| e.to_string())?;
    let lines = vector::layer_lines(&arena, layer);
    let [w, h] = SIZE;
    let rendered = vector::render(&lines, w, h).ok_or("Replay failed")?;
    let pixels = rendered.bytes().ok_or("No pixels")?;
    let expected = doc::raster(&arena, layer).ok_or("Missing vector layer")?;
    if lines.len() != 18
        || Some(pixels) != expected.bytes()
        || !pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 200 && p[1] < 110 && p[3] > 240)
    {
        return Err("Saved colored strokes changed on replay".to_owned());
    }
    for name in NAMES {
        tour.request(ShellRequest::Picked {
            pick: FilePick::open(Some(tour.paint.clone()), "brush-import", "Add brush"),
            path: tour.dir.join(format!("{name}.sut")),
        });
    }
    tour.settle();
    tour.runtime.shell.clear_notices();
    tour.shoot_entering("stamp-palette", 8)?;
    tour.paint_command("sub_tool.find");
    tour.shoot_entering("stamp-finder", 8)?;
    tour.camera
        .input
        .push(vec![egui::Event::Text("Keep tip colors".to_owned())]);
    tour.shoot_entering("stamp-match", 8)?;
    Ok(())
}

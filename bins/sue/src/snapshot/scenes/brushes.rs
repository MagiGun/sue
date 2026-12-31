//! `SUE_SNAPSHOT_ONLY=brushes`: a street drawn with the Decoration
//! tool's buildings, the Building and Texture groups in the Sub Tool
//! palette, and a Clip Studio Paint brush whose tip flips on reversed
//! strokes.

use super::{Tour, readme_art as art};
use sue_core::EntityId;
use sue_io::brushes::sut::{self, TipPicture};
use sue_model::brush::{BrushPreset, EngineKind, Pick, PictureRef, Spacing, TipSource, param};
use sue_paint::tools::Tool;
use sue_paint::{doc, vector};
use sue_wm::{AppletContext, ArenaEdit, FilePick, ShellRequest};

const SIZE: [u32; 2] = [1280, 860];

/// A stroke of the street: the brush, its size, its color and its path.
type Mark = (&'static str, f32, [f32; 3], &'static [[f32; 2]]);

const INK: [f32; 3] = [0.13, 0.12, 0.2];
const FAR: [f32; 3] = [0.56, 0.63, 0.76];

const FLATS: [([u32; 4], [u8; 3]); 7] = [
    ([0, 0, 1280, 620], [222, 233, 242]),
    ([0, 400, 1280, 640], [143, 161, 194]),
    ([60, 256, 580, 640], [244, 231, 210]),
    ([30, 130, 612, 256], [178, 96, 82]),
    ([580, 460, 1280, 640], [214, 158, 132]),
    ([0, 640, 1280, 860], [205, 200, 196]),
    ([0, 632, 1280, 642], [120, 112, 122]),
];

const STREET: [Mark; 13] = [
    (
        "Distant city",
        150.0,
        FAR,
        &[[640.0, 352.0], [1330.0, 352.0]],
    ),
    (
        "Power lines",
        250.0,
        INK,
        &[[560.0, 250.0], [1290.0, 210.0]],
    ),
    ("Roof tiles", 64.0, INK, &[[30.0, 162.0], [612.0, 162.0]]),
    ("Roof tiles", 64.0, INK, &[[30.0, 226.0], [612.0, 226.0]]),
    ("Windows", 190.0, INK, &[[60.0, 351.0], [580.0, 351.0]]),
    ("Windows", 190.0, INK, &[[60.0, 541.0], [580.0, 541.0]]),
    ("Brick wall", 90.0, INK, &[[580.0, 505.0], [1280.0, 505.0]]),
    ("Brick wall", 90.0, INK, &[[580.0, 595.0], [1280.0, 595.0]]),
    ("Railing", 84.0, INK, &[[580.0, 418.0], [1280.0, 418.0]]),
    ("Cobbles", 70.0, INK, &[[0.0, 682.0], [1280.0, 682.0]]),
    ("Cobbles", 104.0, INK, &[[0.0, 770.0], [1280.0, 770.0]]),
    (
        "Wooden fence",
        150.0,
        INK,
        &[[-10.0, 790.0], [420.0, 800.0]],
    ),
    (
        "Chain-link fence",
        190.0,
        INK,
        &[[820.0, 780.0], [1300.0, 760.0]],
    ),
];

/// The street as a picture: flat colors, and the lines over them.
fn street(cx: &mut AppletContext<'_>) -> Option<EntityId> {
    let [w, h] = SIZE;
    let (page, _, paper) = art::new_picture(cx, "Street", w, h)?;
    let flats = doc::rewrite(&cx.world.arena, paper, "Flats", |pixels, _, _| {
        for ([left, top, right, bottom], [r, g, b]) in FLATS {
            for y in top..bottom {
                for x in left..right {
                    let at = ((y * w + x) * 4) as usize;
                    pixels[at..at + 4].copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    })
    .ok()??;
    cx.apply(ArenaEdit(doc::Edit::new("Flats").then(flats)))
        .ok()?;
    let subs = Tool::Decoration.sub_tools();
    let lines = STREET
        .iter()
        .map(|&(name, size, color, path)| {
            let mut tip = subs.iter().find(|sub| sub.name == name)?.tip;
            tip.size = size;
            Some(vector::figure_engine_line(path, tip, [color; 2], false))
        })
        .collect::<Option<Vec<_>>>()?;
    let (edit, id) = doc::add_vector_lines(
        &cx.world.arena,
        page,
        Some(paper),
        "Lines".to_owned(),
        &lines,
    )
    .ok()?;
    cx.apply(ArenaEdit(edit)).ok()?;
    Some(id)
}

/// A brush of three arrows that go back and forth, flipped across while
/// they go back, in a `.sut` file.
fn arrows() -> Result<Vec<u8>, String> {
    const SIDE: u32 = 48;
    let pictures = (0..3_u32)
        .map(|which| {
            let rgba: Vec<u8> = (0..SIDE * SIDE)
                .flat_map(|at| {
                    let (x, y) = (at % SIDE, at / SIDE);
                    let high = y.abs_diff(SIDE / 2);
                    let ink = x + high < 16 + which * 14 && high < 8 + which * 6;
                    [0, 0, 0, if ink { 255 } else { 0 }]
                })
                .collect();
            sue_io::encode_png_rgba(SIDE, SIDE, &rgba)
                .map(|png| TipPicture { png })
                .map_err(|error| error.to_string())
        })
        .collect::<Result<Vec<_>, String>>()?;
    let mut preset = BrushPreset::new("Arrows");
    preset.engine = EngineKind::Dab;
    preset.spacing = Spacing::Ratio;
    preset.set(param::SIZE, 40.0);
    preset.set(param::SPACING, 1.1);
    preset.tip = TipSource::Images {
        pictures: pictures
            .iter()
            .map(|picture| PictureRef::Hash(picture.hash()))
            .collect(),
        pick: Pick::Sequence,
        keep_colors: false,
    };
    sue_brush::paint::Behaviours {
        tip_order: sue_brush::paint::TipOrder::BackAndForth,
        flip: [
            sue_brush::paint::Flip::Reversed,
            sue_brush::paint::Flip::Off,
        ],
        ..Default::default()
    }
    .write_to(&mut preset);
    sut::export(&preset, &|id: &[u8; 32]| {
        pictures
            .iter()
            .find(|picture| picture.hash() == *id)
            .map(|picture| picture.png.clone())
    })
}

pub(super) fn run(tour: &mut Tour<'_>) -> Result<(), String> {
    tour.camera.size = [1440, 900];
    tour.runtime
        .with_context(&mut tour.camera.painter, tour.camera.now, street)
        .ok_or("Could not draw the street")?;
    super::open_paint(tour);
    tour.settle();
    super::paint_at_rest(tour);
    tour.paint_command("view.fit");
    tour.paint_command("tool.pick.decoration");
    for (sub, name) in [
        ("subtool.decoration.Brick_wall", "building"),
        ("subtool.decoration.Concrete", "texture"),
    ] {
        tour.paint_command(sub);
        tour.paint_go(&["tab/tool/0"]);
        tour.shoot_entering(&format!("brushes-{name}"), 12)?;
    }
    let path = tour.dir.join("Arrows.sut");
    sue_platform::fs::write_new(&path, &arrows()?).map_err(|error| error.to_string())?;
    tour.request(ShellRequest::Picked {
        pick: FilePick::open(Some(tour.paint.clone()), "brush-import", "Add brush"),
        path,
    });
    tour.settle();
    tour.runtime.shell.clear_notices();
    tour.paint_command("sub_tool.detail");
    for (page, name) in [("detail/4", "tip"), ("detail/6", "stroke")] {
        tour.paint_go(&[page]);
        tour.shoot_entering(&format!("brushes-flip-{name}"), 8)?;
    }
    tour.paint_command("window.sub_tool_detail");
    Ok(())
}

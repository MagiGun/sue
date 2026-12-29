//! Check contacts after both tool conversion and painting. A texture
//! alone must not be able to stand in for the actual mark.
use super::*;

mod natural;

const CONTACTS: [(Tool, &str); 20] = [
    (Tool::Pen, "Grainy G-pen"),
    (Tool::Pen, "Textured pen"),
    (Tool::Pen, "Rough pen"),
    (Tool::Pen, "Felt pen"),
    (Tool::Pen, "Flat marker"),
    (Tool::Pencil, "Pencil"),
    (Tool::Pencil, "Mechanical pencil"),
    (Tool::Pencil, "Charcoal"),
    (Tool::Pencil, "Crayon"),
    (Tool::Pencil, "Pastel"),
    (Tool::Pencil, "Chalk"),
    (Tool::Brush, "Round watercolor brush"),
    (Tool::Brush, "Flat watercolor brush"),
    (Tool::Brush, "Gouache"),
    (Tool::Brush, "Oil paint"),
    (Tool::Brush, "Thick oil paint"),
    (Tool::Brush, "Wet wash"),
    (Tool::Brush, "Brush pen"),
    (Tool::Brush, "Dry ink"),
    (Tool::Brush, "Watery ink"),
];

fn brush(tool: Tool, name: &str, paper: bool, size: f32) -> LineBrush {
    let mut sub = SubTool::builtin(tool, name).unwrap_or_else(|| panic!("{name}"));
    if !paper {
        sub.tip.grain = 0.0;
        let mut paint = behaviours_of(&sub);
        paint.texture = None;
        sub.behaviours = Some(paint);
    }
    sub.tip.size = size;
    brush_of(&sub, false, false).unwrap()
}

#[test]
fn drawing_contacts_reach_the_canvas_independently_of_paper() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (tool, name) in CONTACTS {
        let brush = brush(tool, name, false, 34.);
        assert_eq!(brush.resources().pictures.len(), 1, "{name}");
        assert!(brush.resources().paper.is_none(), "{name}");
        let mut tile = RasterTile2D::new(160, 64, PixelFormat::Rgba8).unwrap();
        let line: Vec<_> = (0..=30).map(|i| [20. + i as f32 * 4., 32.]).collect();
        paint(&brush, &mut tile, &line, 72);
        let visible = (40..120)
            .filter(|&x| (12..52).any(|y| alpha(&tile, x, y) > 20))
            .count();
        assert!(
            visible >= 75,
            "{name} left gaps on a continuous pass ({visible}/80)"
        );
    }
    for name in ["G-pen", "Mapping pen", "Turnip pen", "Fineliner"] {
        assert!(
            brush(Tool::Pen, name, true, 4.)
                .resources()
                .pictures
                .is_empty(),
            "{name}"
        );
    }
}

#[test]
#[ignore = "set SUE_PENCIL_SHEETS to a folder for contact proofs"]
fn drawing_contact_sheet() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let w = 912;
    let mut out = Vec::new();
    for (tool, name) in CONTACTS {
        let mut tile = RasterTile2D::new(w, 86, PixelFormat::Rgba8).unwrap();
        let raw = brush(tool, name, false, 69.);
        paint(&raw, &mut tile, &[[42., 43.]], 128);
        let dry = brush(tool, name, false, 42.);
        let line: Vec<_> = (0..=54).map(|i| [105. + 4. * i as f32, 43.]).collect();
        paint(&dry, &mut tile, &line, 345);
        let full = brush(tool, name, true, 40.);
        let line: Vec<_> = (0..=126)
            .map(|i| {
                let t = i as f32 / 126.;
                [
                    370. + 4. * i as f32,
                    43. - 18. * (std::f32::consts::TAU * 1.6 * t).sin(),
                ]
            })
            .collect();
        paint_samples(&full, &mut tile, &line, 886, |i| {
            Some(
                0.09 + 0.91
                    * (i as f32 * std::f32::consts::PI / 126.)
                        .sin()
                        .max(0.)
                        .sqrt(),
            )
        });
        for p in tile.bytes().unwrap().as_chunks::<4>().0 {
            let v = 255 - p[3];
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let dir = std::path::PathBuf::from(std::env::var_os("SUE_PENCIL_SHEETS").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let png = sue_io::encode_png_rgba(w, CONTACTS.len() as u32 * 86, &out).unwrap();
    std::fs::write(dir.join("contacts.png"), png).unwrap();
}

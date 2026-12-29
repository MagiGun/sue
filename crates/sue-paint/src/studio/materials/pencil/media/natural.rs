//! Real tool tips, pressure packets and the same layer on either side
//! of a color boundary. Measure the mark well clear of the end caps.
use super::*;
use sue_brush::paint::{Behaviours, wet::MixingSpace};
use sue_brush::replay::StoredStroke;

const W: u32 = 288;
const H: u32 = 80;

#[derive(Clone, Copy)]
struct Pass {
    rate: u32,
    seconds: f64,
    zoom: f32,
    pressure: f32,
}

const BASE: Pass = Pass {
    rate: 120,
    seconds: 0.5,
    zoom: 1.,
    pressure: 0.9,
};

fn record(brush: &LineBrush, pass: Pass) -> StoredStroke {
    let mut settings = Settings::new(Device::Pen);
    settings.seed = 537;
    settings.scale = pass.zoom;
    let inverse = 1. / pass.zoom;
    settings.to_layer = [[inverse, 0., 0.], [0., inverse, 0.]];
    let colors = Colors {
        main: [0., 0., 1.],
        sub: [1.; 3],
    };
    let mut rec = Recorder::new(ENGINE, brush.hash(), &settings, colors, Vec::new());
    let n = (f64::from(pass.rate) * pass.seconds).round() as u32;
    for i in 0..=n {
        let kind = if i == 0 { Kind::Down } else { Kind::Move };
        let x = 24. + 240. * i as f32 / n as f32;
        let p = [x * pass.zoom, 40. * pass.zoom];
        rec.take(Sample::new(kind, p, f64::from(i) / f64::from(pass.rate)).pressing(pass.pressure));
    }
    rec.take(Sample::new(
        Kind::Up,
        [264. * pass.zoom, 40. * pass.zoom],
        pass.seconds + 0.001,
    ));
    rec.finish()
}

fn render(brush: &LineBrush, press: &StoredStroke, yellow: bool) -> RasterTile2D {
    let mut image = RasterTile2D::new(W, H, PixelFormat::Rgba8).unwrap();
    if yellow {
        for row in image
            .bytes_mut()
            .unwrap()
            .as_chunks_mut::<{ 4 * W as usize }>()
            .0
        {
            row.as_chunks_mut::<4>().0[..96].fill([255, 255, 0, 255]);
        }
    }
    replay::paint(
        press,
        &brush.preset,
        brush.resources(),
        &mut image,
        [0, 0],
        false,
    )
    .unwrap();
    image
}

#[test]
fn turning_grain_down_to_zero_matches_removing_the_paper() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (tool, name, size) in [(Tool::Pencil, "Pencil", 6.), (Tool::Brush, "Wet wash", 40.)] {
        let bare = brush(tool, name, false, size);
        let mut zero = brush(tool, name, true, size);
        let full = render(&zero, &record(&zero, BASE), false);
        zero.preset
            .set(sue_model::brush::param::TEXTURE_STRENGTH, 0.);
        let plain = render(&bare, &record(&bare, BASE), false);
        assert!(
            full.bytes() != plain.bytes(),
            "{name} needs a visible paper"
        );
        assert!(
            render(&zero, &record(&zero, BASE), false).bytes() == plain.bytes(),
            "{name}"
        );
    }
}

#[test]
fn saved_wet_wash_without_paper_or_pigment_overrides_the_new_factory_preset() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let mut old = SubTool::builtin(Tool::Brush, "Wet wash").unwrap();
    let mut settings = behaviours_of(&old);
    settings.texture = None;
    settings.watercolor = None;
    settings.pooling = 0.;
    settings.edge_follows_size = false;
    old.tip.grain = 0.;
    old.behaviours = Some(settings);
    let mut rows = crate::brush_rows::preset_rows_of(&old);
    rows.mixing_space = MixingSpace::Classic;
    old.brush_rows.preset = Some(rows);
    let original = brush_of(&old, false, false).unwrap();
    let saved = crate::brush_rows::to_preset(&old).unwrap();
    let bytes = sue_model::BrushPreset::from_bytes(&saved.to_bytes()).unwrap();
    let restored = crate::brush_rows::from_preset(Tool::Brush, &bytes);
    let brush = brush_of(&restored, false, false).unwrap();
    let settings = Behaviours::from_preset(&brush.preset);
    assert!(settings.texture.is_none() && settings.watercolor.is_none());
    assert_eq!(MixingSpace::of_preset(&brush.preset), MixingSpace::Classic);
    assert_eq!(brush.preset.mix, original.preset.mix);
    let before = render(&original, &record(&original, BASE), true);
    assert!(before.bytes() == render(&brush, &record(&brush, BASE), true).bytes());
}

#[test]
fn wet_wash_carries_yellow_out_of_a_patch_and_back_toward_blue() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for paper in [false, true] {
        let wash = brush(Tool::Brush, "Wet wash", paper, 40.);
        assert_eq!(wash.resources().pictures.len(), 1);
        assert_eq!(wash.resources().paper.is_some(), paper);
        assert_eq!(MixingSpace::of_preset(&wash.preset), MixingSpace::Pigment);
        let mut rgb = wash.clone();
        MixingSpace::Classic.write(&mut rgb.preset);
        let image = render(&wash, &record(&wash, BASE), true);
        let control = render(&rgb, &record(&rgb, BASE), true);
        let tint = |tile: &RasterTile2D, left: usize| {
            let mut sum = [0.; 3];
            for x in left..left + 16 {
                let start = 4 * (40 * W as usize + x);
                let p = &tile.bytes().unwrap()[start..start + 4];
                assert!(p[3] > 12);
                for (s, &c) in sum.iter_mut().zip(p) {
                    *s += f32::from(c) / 16.;
                }
            }
            sum
        };
        let [r, g, b] = tint(&image, 108);
        let [fr, fg, fb] = tint(&image, 224);
        let [rr, gg, _] = tint(&control, 108);
        eprintln!("paper {paper}, near {r} {g} {b}, far {fr} {fg} {fb}");
        assert!(g > r + 8. && (rr - gg).abs() <= 1.);
        assert!(r + g - b > fr + fg - fb + 8.);
    }
}

#[test]
fn wet_wash_leaves_a_translucent_center_and_a_more_concentrated_rim() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    let wash = brush(Tool::Brush, "Wet wash", true, 40.);
    let mut unpooled = wash.clone();
    let mut settings = Behaviours::from_preset(&unpooled.preset);
    settings.watercolor = None;
    settings.write_to(&mut unpooled.preset);
    let stain = render(&wash, &record(&wash, BASE), false);
    let base = render(&unpooled, &record(&unpooled, BASE), false);
    let mut rim: f32 = 0.;
    for y in 0..H {
        let a = alpha(&stain, 128, y);
        let b = alpha(&base, 128, y);
        if b == 0 {
            assert_eq!(a, 0);
        } else if b > 12 {
            rim = rim.max(f32::from(a) / f32::from(b));
        }
    }
    let body = f32::from(alpha(&stain, 128, 40)) / f32::from(alpha(&base, 128, 40));
    assert!(
        (0.45..0.70).contains(&body) && rim > body + 0.08,
        "{body} {rim}"
    );
}

#[test]
fn graphite_and_wash_follow_pressure_across_speed_zoom_and_packet_rates() {
    let _english = sue_lang::scope(sue_lang::ENGLISH);
    for (tool, name, size) in [(Tool::Pencil, "Pencil", 6.), (Tool::Brush, "Wet wash", 40.)] {
        let ink = brush(tool, name, true, size);
        let mass = |pass| {
            let press = record(&ink, pass);
            let tile = render(&ink, &press, false);
            let replayed = StoredStroke::from_bytes(&press.to_bytes()).unwrap();
            assert!(tile.bytes() == render(&ink, &replayed, false).bytes());
            let mut sum = 0.;
            for y in 0..H {
                for x in 88..200 {
                    sum += f32::from(alpha(&tile, x, y));
                }
            }
            sum
        };
        let reference = mass(BASE);
        assert!(reference > 0.);
        for pass in [
            Pass {
                seconds: 0.25,
                ..BASE
            },
            Pass {
                seconds: 1.,
                ..BASE
            },
            Pass { rate: 60, ..BASE },
            Pass { rate: 240, ..BASE },
            Pass { zoom: 0.5, ..BASE },
            Pass { zoom: 2., ..BASE },
        ] {
            let firm = mass(pass);
            let faint = mass(Pass {
                pressure: 0.24,
                ..pass
            });
            assert!(firm > 1.3 * faint && faint > 0., "{name}: {firm} {faint}");
            assert!(
                (firm / reference - 1.).abs() < 0.08,
                "{name}: {firm} {reference}"
            );
        }
    }
}

//! Vary a single continuous paper application along a stroke.

use std::sync::Arc;
use sue_brush::input::StrokePoint;
use sue_brush::paint::{Behaviours, Colors, PaintStroke, PaperChoice, Resources, TextureChoice};
use sue_brush::texture::{Paper, TextureSettings};
use sue_core::{JobPool, PixelFormat, RasterTile2D};
use sue_model::{
    BrushPreset,
    brush::{Binding, input, param},
};

fn point(x: f32, strength: f32) -> StrokePoint {
    StrokePoint {
        pos: [x, 80.0],
        arc: x - 24.,
        time: f64::from(x) / 100.0,
        pressure: strength,
        speed: 0.0,
        tilt: [0.0; 2],
        twist: 0.0,
        direction: 0.0,
        taper: 1.0,
        wide: 1.0,
        size: 20.,
        opacity: 1.0,
        flow: 1.0,
        density: 1.0,
        hardness: 1.0,
        aspect: 1.0,
        angle: 0.0,
        spacing: 0.5,
        scatter: 0.0,
        texture_strength: strength,
        hue: 0.0,
        saturation: 0.0,
        luminosity: 0.0,
        extra: vec![],
    }
}

fn ramp(split: bool, driven: bool, shared: bool) -> RasterTile2D {
    let mut preset = BrushPreset::new("Graphite");
    preset.set(param::SIZE, 20.);
    let behaviour = Behaviours {
        texture: Some(TextureChoice {
            paper: PaperChoice::Builtin("grain".into()),
            settings: TextureSettings::default(),
        }),
        ..Behaviours::default()
    };
    behaviour.write_to(&mut preset);
    if driven {
        preset
            .dynamics
            .push(Binding::new(param::TEXTURE_STRENGTH, input::PRESSURE));
    }
    let paper = Paper::from_gray8(4, 4, &[64; 16]).unwrap();
    let resources = Resources {
        paper: Some(Arc::new(paper)),
        ..Resources::default()
    };
    let mut stroke = PaintStroke::new(
        &preset,
        &behaviour,
        resources,
        Colors {
            main: [0.; 3],
            sub: [1.; 3],
        },
        14,
        &[],
    );
    if shared {
        stroke.share(Arc::new(JobPool::new(2)), 2);
    }
    let marks = [
        point(24., 0.),
        point(72., 0.),
        point(184., 1.),
        point(232., 1.),
    ];
    if split {
        stroke.commit(&marks[..2], None);
        stroke.tail(&[point(96., 1.), point(144., 0.), point(224., 0.)]);
        stroke.tail(&marks[2..]);
        stroke.commit(&marks[2..], None);
    } else {
        stroke.commit(&marks, None);
    }
    stroke.finish(None);
    assert!(stroke.failure().is_none());
    let mut layer = RasterTile2D::new(256, 160, PixelFormat::Rgba8).unwrap();
    stroke.merge(&mut layer, [0; 2], false).unwrap();
    layer
}

#[test]
fn a_single_application_of_the_paper_follows_pressure_through_the_tail() {
    let driven = ramp(false, true, false);
    let alpha = |r: &RasterTile2D, x: usize| r.bytes().unwrap()[(80 * 256 + x) * 4 + 3];
    let left = alpha(&driven, 48);
    let middle = alpha(&driven, 128);
    let right = alpha(&driven, 204);
    assert!(
        left >= 248 && (145..=172).contains(&middle) && (60..=68).contains(&right),
        "{left} {middle} {right}"
    );
    let fixed = ramp(false, false, false);
    assert_eq!(alpha(&fixed, 48), alpha(&fixed, 204));
    assert_eq!(alpha(&fixed, 48), right);
    assert_eq!(ramp(true, true, false).bytes(), driven.bytes());
    assert_eq!(ramp(true, true, true).bytes(), driven.bytes());
}

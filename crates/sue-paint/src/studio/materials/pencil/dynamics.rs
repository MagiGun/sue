//! Exercise the actual sub tool conversion. A preset-only round trip can
//! pass while the pen used by the canvas has lost every flow binding.

use super::*;
use sue_io::sqlite::{self, NewTable, Value};
use sue_model::{
    BrushPreset,
    brush::{Binding, input, param},
};

fn flow_pen() -> SubTool {
    // No SueBrush record. The only pressure input in this file is on flow.
    let words = [48_i32, 240, 16, 20, 0, 0, 0, 0, 0, 0, 100, 0];
    let driver = Value::Blob(words.into_iter().flat_map(i32::to_be_bytes).collect());
    let bytes=sqlite::write(&[
        NewTable {
            name:"Manager".into(),
            sql:"CREATE TABLE Manager(_PW_ID INTEGER PRIMARY KEY, ToolType INTEGER, Version INTEGER)".into(),
            rows:vec![(1,vec![Value::Null,Value::Integer(0),Value::Integer(138)])],
        },
        NewTable {
            name:"Node".into(),
            sql:"CREATE TABLE Node(_PW_ID INTEGER PRIMARY KEY, NodeUuid BLOB, NodeName TEXT, NodeVariantID INTEGER)".into(),
            rows:vec![(1,vec![Value::Null,Value::Blob(vec![8;16]),Value::Text("Slow tide".into()),Value::Integer(7)])],
        },
        NewTable {
            name:"Variant".into(),
            sql:"CREATE TABLE Variant(_PW_ID INTEGER PRIMARY KEY, VariantID INTEGER, BrushSize REAL, BrushFlow INTEGER, BrushFlowEffector BLOB, BrushInterval REAL, BrushAutoIntervalType INTEGER, BrushRotationEffector INTEGER, BrushRotation REAL)".into(),
            rows:vec![(1,vec![Value::Null,Value::Integer(7),Value::Real(18.),Value::Integer(80),driver,Value::Real(10.),Value::Integer(0),Value::Integer(35),Value::Real(135.)])],
        }
    ]);
    let import = sue_io::brushes::read("pen.sut", &bytes).unwrap().remove(0);
    super::super::downloaded_sub_tool(Tool::Pen, &import, None)
        .unwrap()
        .0
}

fn save(sub: &SubTool) -> SubTool {
    let bytes = crate::brush_rows::to_preset(sub).unwrap().to_bytes();
    crate::brush_rows::from_preset(Tool::Pen, &BrushPreset::from_bytes(&bytes).unwrap())
}

fn sample(brush: &LineBrush, pressure: f32) -> u8 {
    let mut target = RasterTile2D::new(160, 80, PixelFormat::Rgba8).unwrap();
    let path: Vec<_> = (0..60).map(|i| [18.0 + i as f32 * 2., 40.0]).collect();
    paint_with_pressure(brush, &mut target, &path, 712, Some(pressure));
    alpha(&target, 80, 40)
}

#[test]
fn imported_flow_survives_palette_conversion_rename_and_real_pressure_strokes() {
    let mut pen = flow_pen();
    pen.name = "Harbor".into();
    pen.tip.size = 28.;
    for tool in [pen.clone(), save(&pen), save(&save(&pen))] {
        let line = brush_of(&tool, false, false).unwrap();
        assert!(!line.preset.build_up);
        assert_eq!(line.preset.bindings(param::FLOW).count(), 1);
        assert_eq!(
            line.preset
                .bindings(param::ANGLE)
                .filter(|b| b.on && b.input == input::DIRECTION)
                .count(),
            1
        );
        for pressure in [0.25, 0.50, 1.0] {
            let actual = sample(&line, pressure);
            let expected = (255. * 0.8 * (0.2 + 0.8 * pressure)).round() as u8;
            assert!(
                actual.abs_diff(expected) <= 3,
                "at {pressure}, saw {actual}, expected {expected}"
            );
        }
        let mask = brush_of(&tool, false, true).unwrap();
        assert_eq!(mask.preset.bindings(param::FLOW).count(), 1);
    }
}

#[test]
fn changing_flow_and_density_keeps_disabled_curves_and_avoids_duplicate_bindings() {
    let mut pen = flow_pen();
    let drivers = &mut pen.brush_rows.preset.as_mut().unwrap().drivers;
    let mut flow = drivers.controls(param::FLOW).unwrap();
    assert!(flow.pressure);
    flow.pressure = false;
    flow.tilt = true;
    flow.velocity = true;
    flow.velocity_min = 0.35;
    flow.tilt_min = 0.45;
    assert!(drivers.update(param::FLOW, &flow));
    let density = crate::brush::Dynamics::pressure(0.35);
    assert!(drivers.update(param::DENSITY, &density));
    let new = save(&save(&pen));
    let rows = &new.brush_rows.preset.as_ref().unwrap().drivers;
    assert_eq!(rows.controls(param::FLOW), Some(flow));
    assert_eq!(rows.controls(param::DENSITY), Some(density));
    assert!(rows.uses_speed());
    let line = brush_of(&new, false, false).unwrap();
    assert_eq!(line.preset.bindings(param::FLOW).count(), 3);
    assert_eq!(line.preset.bindings(param::DENSITY).count(), 1);
}

#[test]
fn pressure_mixing_spacing_and_custom_flow_keep_their_order() {
    let mut preset = BrushPreset::new("Puddle");
    let bindings = vec![
        Binding::new(param::FLOW, input::PRESSURE).range(0.1, 0.8),
        Binding::new(param::FLOW, input::PRESSURE)
            .range(0., 0.4)
            .added(),
        Binding::new(param::SPACING, input::TILT).range(0.25, 1.),
        Binding::new(param::TEXTURE_STRENGTH, input::SPEED).range(0.8, 1.),
        Binding::new(sue_brush::paint::key::AMOUNT_OF_PAINT, input::PRESSURE),
    ];
    preset.dynamics.clone_from(&bindings);
    let mut pen = crate::brush_rows::from_preset(Tool::Pen, &preset);
    pen.tip.flow = 0.45;
    let drivers = &mut pen.brush_rows.preset.as_mut().unwrap().drivers;
    assert!(drivers.controls(param::FLOW).is_none());
    assert!(!drivers.update(param::FLOW, &crate::brush::Dynamics::NONE));
    let line = brush_of(&save(&pen), false, false).unwrap();
    let kept: Vec<_> = line
        .preset
        .dynamics
        .into_iter()
        .filter(|b| bindings.iter().any(|old| b.param == old.param))
        .collect();
    assert_eq!(kept, bindings);
}

#[test]
fn a_paper_can_reach_zero_and_retain_its_driver_through_two_saves() {
    use sue_brush::paint::{Behaviours, PaperChoice, TextureChoice};
    let mut pen = flow_pen();
    let mut behaviours = Behaviours::from_preset(&brush_of(&pen, false, false).unwrap().preset);
    behaviours.texture = Some(TextureChoice {
        paper: PaperChoice::Builtin("rough".into()),
        settings: Default::default(),
    });
    pen.behaviours = Some(behaviours);
    pen.tip.grain = 0.;
    let drivers = &mut pen.brush_rows.preset.as_mut().unwrap().drivers;
    let pressure = crate::brush::Dynamics::pressure(0.2);
    assert!(drivers.update(param::TEXTURE_STRENGTH, &pressure));
    for strength in [0., 0.42, 1., 0.] {
        pen.tip.grain = strength;
        pen = save(&save(&pen));
        let line = brush_of(&pen, false, false).unwrap();
        assert_eq!(line.preset.value(param::TEXTURE_STRENGTH), Some(strength));
        assert_eq!(line.preset.bindings(param::TEXTURE_STRENGTH).count(), 1);
        let choice = Behaviours::from_preset(&line.preset).texture.unwrap();
        assert_eq!(choice.paper, PaperChoice::Builtin("rough".into()));
        assert_eq!(choice.settings.strength, strength);
        assert_eq!(
            pen.brush_rows
                .preset
                .as_ref()
                .unwrap()
                .drivers
                .controls(param::TEXTURE_STRENGTH),
            Some(pressure)
        );
    }
}

//! The 0.8 node tree and its one-dimensional parameter grids.

use super::{Binding, Parameter, Part, Puppet, control_id, node_id};
use serde_json::{Value, json, to_writer};

// Keep one mesh and one deformation row live at a time. Storing all the
// per-vertex pairs as JSON values would dwarf the artwork on a large rig.
pub(super) fn write(
    out: &mut Vec<u8>,
    puppet: &Puppet,
    thumbnail_id: u32,
    expressions: Option<&[(String, super::super::Pose)]>,
) -> serde_json::Result<()> {
    out.extend_from_slice(br#"{"meta":"#);
    to_writer(
        &mut *out,
        &json!({
            "name": puppet.name,
            // fmt/package.d writes IN_VERSION over the metadata default.
            "version": "v0.8.2",
            "thumbnailId": thumbnail_id,
            "preservePixels": false,
        }),
    )?;
    out.extend_from_slice(br#","physics":{"pixelsPerMeter":1000,"gravity":9.8},"nodes":{"uuid":1,"name":"Root","type":"Node","enabled":true,"zsort":0,"lockToRoot":false,"transform":"#);
    to_writer(&mut *out, &transform([0.0, 0.0]))?;
    out.extend_from_slice(br#","children":["#);
    for (index, part) in puppet.parts.iter().enumerate() {
        if index != 0 {
            out.push(b',');
        }
        to_writer(&mut *out, &node(puppet, index, part))?;
    }
    out.extend_from_slice(br#"]},"param":["#);
    for (index, parameter) in puppet.parameters.iter().enumerate() {
        if index != 0 {
            out.push(b',');
        }
        write_parameter(out, puppet, index, parameter)?;
    }
    out.extend_from_slice(br#"],"automation":[],"animations":"#);
    super::clips::write(out, puppet, expressions)?;
    out.push(b'}');
    Ok(())
}

fn transform([x, y]: [f32; 2]) -> Value {
    json!({"trans": [x, y, 0], "rot": [0, 0, 0], "scale": [1, 1]})
}

// Both formats have downward-positive Y and top-left UVs. Put the
// canvas centre at the camera origin and each part's pivot at the centre
// of its own mesh. Relative keyform offsets need no conversion.
fn node(puppet: &Puppet, index: usize, part: &Part) -> Value {
    let mut lo = part.vertices[0];
    let mut hi = lo;
    for vertex in &part.vertices {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(vertex[axis]);
            hi[axis] = hi[axis].max(vertex[axis]);
        }
    }
    let center = [0, 1].map(|i| lo[i] * 0.5 + hi[i] * 0.5);
    let translation = [0, 1].map(|i| center[i] - puppet.size[i] as f32 * 0.5);
    let vertices: Vec<_> = part
        .vertices
        .iter()
        .flat_map(|&[x, y]| [x - center[0], y - center[1]])
        .collect();
    let mask = part.clip_to.map(|source| {
        json!({
            "source": node_id(puppet, source), "mode": "Mask"
        })
    });
    // The stencil follows the source mesh and tests texture alpha only.
    // Its layer opacity (and, below, each animated fade) travels separately.
    let opacity = part.opacity * part.clip_to.map_or(1.0, |i| puppet.parts[i].opacity);
    json!({
        "uuid": node_id(puppet, index),
        "name": part.name,
        "type": "Part",
        "enabled": true,
        // The 0.8 renderer draws the largest zsort first.
        "zsort": puppet.parts.len() - 1 - index,
        "transform": transform(translation),
        "lockToRoot": false,
        "children": [],
        "mesh": {
            "verts": vertices,
            "uvs": part.uvs.as_flattened(),
            "indices": part.triangles.as_flattened(),
            "origin": [0, 0],
        },
        "textures": [index, u32::MAX, u32::MAX],
        "blend_mode": "Normal",
        "tint": [1, 1, 1],
        "screenTint": [0, 0, 0],
        "opacity": opacity,
        "mask_threshold": 0.5,
        "masks": mask.as_slice(),
    })
}

fn response(part: &Part, parameter: usize) -> Option<&Binding> {
    part.bindings
        .iter()
        .find(|binding| binding.parameter == parameter)
}

fn write_parameter(
    out: &mut Vec<u8>,
    puppet: &Puppet,
    index: usize,
    parameter: &Parameter,
) -> serde_json::Result<()> {
    let points = &parameter.axis;
    let min = points[0];
    let max = points[points.len() - 1];
    let stops: Vec<_> = points.iter().map(|v| (*v - min) / (max - min)).collect();
    // Real units for limits and defaults, normalized values for grid stops.
    // Even a scalar control has a Y axis with exactly one sample.
    out.extend_from_slice(br#"{"uuid":"#);
    to_writer(&mut *out, &control_id(index))?;
    out.extend_from_slice(br#","name":"#);
    to_writer(&mut *out, &parameter.name)?;
    out.extend_from_slice(br#","is_vec2":false,"merge_mode":"Additive","min":"#);
    to_writer(&mut *out, &[min, 0.0])?;
    out.extend_from_slice(br#","max":"#);
    to_writer(&mut *out, &[max, 1.0])?;
    out.extend_from_slice(br#","defaults":"#);
    to_writer(&mut *out, &[parameter.default, 0.0])?;
    out.extend_from_slice(br#","axis_points":["#);
    to_writer(&mut *out, &stops)?;
    out.extend_from_slice(br#",[0]],"bindings":["#);
    let mut first = true;
    for (i, part) in puppet.parts.iter().enumerate() {
        let own = response(part, index);
        let mask = part
            .clip_to
            .and_then(|base| response(&puppet.parts[base], index));
        let target = node_id(puppet, i);
        let deform = own.filter(|b| b.forms.iter().any(|f| !f.deltas.is_empty()));
        if let Some(binding) = deform {
            start_binding(out, &mut first, target, "deform", points.len())?;
            write_offsets(out, binding, part.vertices.len())?;
            out.push(b'}');
        }
        // One opacity channel per target. Combine shared controls at
        // their authored stops. Independent controls multiply at runtime.
        let fades = |binding: &Binding| binding.forms.iter().any(|f| f.opacity != 1.0);
        if own.is_some_and(fades) || mask.is_some_and(fades) || (own.is_some() && deform.is_none())
        {
            let values: Vec<_> = (0..points.len())
                .map(|k| {
                    let opacity = |b: &Binding| b.forms[k].opacity;
                    [own.map_or(1.0, opacity) * mask.map_or(1.0, opacity)]
                })
                .collect();
            start_binding(out, &mut first, target, "opacity", points.len())?;
            to_writer(&mut *out, &values)?;
            out.push(b'}');
        }
    }
    out.extend_from_slice(b"]}");
    Ok(())
}

fn start_binding(
    out: &mut Vec<u8>,
    first: &mut bool,
    node: u32,
    property: &str,
    count: usize,
) -> serde_json::Result<()> {
    if !*first {
        out.push(b',');
    }
    *first = false;
    out.extend_from_slice(br#"{"node":"#);
    to_writer(&mut *out, &node)?;
    out.extend_from_slice(br#","param_name":"#);
    to_writer(&mut *out, property)?;
    out.extend_from_slice(br#","interpolate_mode":"Linear","isSet":"#);
    to_writer(&mut *out, &vec![[true]; count])?;
    out.extend_from_slice(br#","values":"#);
    Ok(())
}

fn write_offsets(out: &mut Vec<u8>, binding: &Binding, count: usize) -> serde_json::Result<()> {
    let mut zero = Vec::new();
    out.push(b'[');
    for (i, form) in binding.forms.iter().enumerate() {
        if i != 0 {
            out.push(b',');
        }
        let offsets = if form.deltas.is_empty() {
            zero.resize(count, [0.0_f32; 2]);
            &zero
        } else {
            &form.deltas
        };
        // Deformations are [x stop][y stop][vertex][dx,dy]. A neutral
        // key needs a zero for every vertex, not an empty deformation.
        to_writer(&mut *out, &[offsets])?;
    }
    out.push(b']');
    Ok(())
}

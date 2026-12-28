//! Stable references and unitless values kept on the picture. Do not rewrite
//! newer data if any of its fields cannot be understood.
use super::{
    Channel, Keyform, MAX_EXPRESSIONS, MAX_FORMS, MAX_PINS, MAX_STORED, Pin, Pose, Rig, Role, Setup,
};
use sue_core::Value;

const VERSION: i64 = 1;

fn position(p: [f32; 2]) -> Value {
    Value::Vec2(p.map(f64::from))
}
fn optional(v: Option<Value>) -> Value {
    v.unwrap_or(Value::Bool(false))
}
fn scalar(n: f32) -> Value {
    Value::Float(f64::from(n))
}
fn pack_pose(pose: Pose) -> Value {
    Value::Map(
        Channel::ALL
            .into_iter()
            .filter_map(|axis| {
                let v = pose.get(axis);
                (v != 0.).then(|| (axis.id().into(), scalar(v)))
            })
            .collect(),
    )
}
fn pack_form(form: &Keyform) -> Value {
    let pins = form
        .pins
        .iter()
        .map(|p| {
            Value::List(vec![
                position(p.position),
                position(p.shift),
                scalar(p.radius),
            ])
        })
        .collect();
    Value::List(vec![
        form.channel.id().into(),
        Value::Int(form.stop as i64),
        position(form.shift),
        position(form.scale),
        scalar(form.angle),
        optional(form.opacity.map(scalar)),
        Value::List(pins),
    ])
}
fn pack_part(part: &Setup) -> Value {
    Value::List(vec![
        Value::Entity(part.layer),
        part.role.id().into(),
        optional(part.pivot.map(position)),
        scalar(part.strength),
        Value::Int(i64::from(part.grid)),
        optional(part.clip.map(Value::Entity)),
        Value::List(part.forms.iter().map(pack_form).collect()),
    ])
}
pub(super) fn encode(rig: &Rig) -> Value {
    let head = rig.head.map(|v| Value::Vec4(v.map(f64::from)));
    let expressions = rig
        .expressions
        .iter()
        .map(|(name, p)| Value::List(vec![Value::Text(name.clone()), pack_pose(*p)]))
        .collect();
    let parts = rig
        .parts
        .iter()
        .filter(|part| part.stored())
        .map(pack_part)
        .collect();
    Value::List(vec![
        Value::Int(VERSION),
        Value::Bool(rig.sort),
        optional(head),
        pack_pose(rig.pose),
        Value::List(expressions),
        Value::List(parts),
    ])
}

fn point(v: &Value) -> Option<[f32; 2]> {
    if let Value::Vec2(p) = v {
        Some(p.map(|v| v as f32))
    } else {
        None
    }
}
fn number(v: &Value) -> Option<f32> {
    Some(v.as_f64()? as f32)
}
fn field<T>(v: &Value, convert: impl FnOnce(&Value) -> Option<T>) -> Option<Option<T>> {
    if matches!(v, Value::Bool(false)) {
        Some(None)
    } else {
        convert(v).map(Some)
    }
}
fn list(v: &Value, max: usize) -> Option<&[Value]> {
    if let Value::List(list) = v
        && list.len() <= max
    {
        Some(list)
    } else {
        None
    }
}
fn read_pose(v: &Value) -> Option<Pose> {
    let Value::Map(values) = v else {
        return None;
    };
    let mut pose = Pose::default();
    for (key, entry) in values {
        let channel = Channel::named(key)?;
        let value = number(entry)?;
        if channel.bound(value) != value {
            return None;
        }
        pose.set(channel, value);
    }
    Some(pose)
}
fn read_form(v: &Value) -> Option<Keyform> {
    let [axis, stop, shift, scale, angle, opacity, pins] = list(v, 7)? else {
        return None;
    };
    let mut form = Keyform::new(
        Channel::named(axis.as_str()?)?,
        usize::try_from(stop.as_i64()?).ok()?,
    );
    form.shift = point(shift)?;
    form.scale = point(scale)?;
    form.angle = number(angle)?;
    form.opacity = field(opacity, number)?;
    for pin in list(pins, MAX_PINS)? {
        let [at, delta, distance] = list(pin, 3)? else {
            return None;
        };
        form.pins.push(Pin {
            position: point(at)?,
            shift: point(delta)?,
            radius: number(distance)?,
        });
    }
    Some(form)
}
fn read_part(v: &Value) -> Option<Setup> {
    let [layer, role, pivot, strength, grid, clip, forms] = list(v, 7)? else {
        return None;
    };
    Some(Setup {
        layer: layer.as_entity()?,
        role: Role::named(role.as_str()?)?,
        pivot: field(pivot, point)?,
        strength: number(strength)?,
        grid: u8::try_from(grid.as_i64()?).ok()?,
        clip: field(clip, Value::as_entity)?,
        forms: list(forms, MAX_FORMS)?
            .iter()
            .map(read_form)
            .collect::<Option<Vec<_>>>()?,
    })
}
pub(super) fn read(value: &Value) -> Option<Rig> {
    let [Value::Int(VERSION), sort, head, pose, presets, parts] = list(value, 6)? else {
        return None;
    };
    let head = field(head, |v| {
        if let Value::Vec4(rect) = v {
            Some(rect.map(|n| n as f32))
        } else {
            None
        }
    })?;
    let mut expressions = Vec::new();
    for preset in list(presets, MAX_EXPRESSIONS)? {
        let [name, p] = list(preset, 2)? else {
            return None;
        };
        expressions.push((name.as_str()?.to_owned(), read_pose(p)?));
    }
    Some(Rig {
        sort: sort.as_bool()?,
        head,
        pose: read_pose(pose)?,
        take: super::Take::default(),
        expressions,
        parts: list(parts, MAX_STORED)?
            .iter()
            .map(read_part)
            .collect::<Option<Vec<_>>>()?,
    })
}

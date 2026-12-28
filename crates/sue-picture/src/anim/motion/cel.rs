//! New Animation Cel carries the visible 3D object forward as a still.
//! The source exposure may be earlier than the next free timeline frame.

use super::{KEYFRAMES, camera3d, figure, graph, keyframes_on, light};
use crate::{figure as model, three};
use sue_core::{
    Arena, ComponentData, ComponentKind, ComponentType, Entity, EntityId, PixelFormat, Time,
};
use sue_model::{Animation, Interpolation, Key};

/// The callback runs only on fresh entities, before either is spawned.
/// The layer's pixels stay shared unless the compositor is drawing a
/// different view of the model at this time.
pub(in crate::anim) fn freeze(
    arena: &Arena,
    layer: EntityId,
    from: Time,
    to: Time,
) -> impl Fn(&mut Entity) -> Result<(), String> + '_ {
    let motion = crate::anim::cadence::movement_time(arena, layer, from);
    let figure = figure::sample(arena, layer, motion);
    let camera = light::animated_view(arena, layer, from);
    let asset = three::model_of(arena, layer);
    move |copy: &mut Entity| {
        if copy.id() == layer {
            let mut unmoved = false;
            if figure.is_some() || camera.is_some() {
                let base = three::View3D::of(copy);
                let Some(ComponentData::RasterTile2D(raster)) =
                    copy.component_mut(ComponentKind::RasterTile2D)
                else {
                    return Err(tr!("cannot-draw-the-model"));
                };
                let size = [raster.width(), raster.height()];
                let view = camera.unwrap_or(base);
                if figure.is_some() || view != base || raster.format() != PixelFormat::Rgba8 {
                    *raster = three::buffers_at(arena, layer, &view, size, figure.as_ref())
                        .and_then(|buffers| three::draw(&buffers, &view))
                        .ok_or_else(|| tr!("cannot-draw-the-model"))?;
                }
                // Add Keyframe also writes an identity layer transform.
                // A redundant key would pin the layer selection on scrub.
                unmoved = super::pose_of(copy, motion, size).is_some_and(|pose| pose.is_still());
                if let Some(view) = camera {
                    let lighting = light::active(copy);
                    let lens = !lighting || camera3d::camera_at(arena, layer, from).is_some();
                    for (name, value) in view.values() {
                        if (lens && camera3d::CHANNELS.contains(&name))
                            || (lighting && light::CHANNELS.contains(&name))
                        {
                            copy.properties_mut().set(name, value);
                        }
                    }
                }
            }
            hold_layer(copy, motion, from, to, unmoved);
        } else if Some(copy.id()) == asset
            && let Some(actor) = &figure
        {
            copy.properties_mut().set(model::POSE, actor.pose.to_text());
            for (name, value) in actor.place.values() {
                copy.properties_mut().set(name, value);
            }
        }
        Ok(())
    }
}

/// A separate layer transform (for example, a slide or a fade) still
/// needs its own sample, even after the camera and pose become editable
/// static values. Never inherit later keys or their graph handles.
fn hold_layer(copy: &mut Entity, motion: Time, from: Time, to: Time, unmoved: bool) {
    let mut held = Animation::new();
    if keyframes_on(copy)
        && let Some(animation) = copy.ext::<Animation>()
    {
        for (name, curve) in animation.channels() {
            if unmoved && name != super::OPACITY && super::VALUES.contains(&name) {
                continue;
            }
            let sample = if (name != super::OPACITY && super::VALUES.contains(&name))
                || super::placement::PLACEMENT_VALUES.contains(&name)
                || name.starts_with(super::pins::PREFIX)
                || name.starts_with(super::limb::PREFIX)
            {
                motion
            } else {
                from
            };
            if !name.starts_with(figure::PREFIX)
                && !camera3d::CHANNELS.contains(&name)
                && !light::CHANNELS.contains(&name)
                && let Some(value) = curve.sample(sample)
            {
                held.channel_mut(name).insert(Key {
                    time: to,
                    value,
                    interpolation: Interpolation::Constant,
                });
            }
        }
    }
    copy.properties_mut().remove(graph::MANUAL);
    if held.channels().next().is_some() {
        copy.set_ext(Box::new(held));
    } else {
        copy.remove_ext(Animation::NAME);
        copy.properties_mut().remove(KEYFRAMES);
    }
}

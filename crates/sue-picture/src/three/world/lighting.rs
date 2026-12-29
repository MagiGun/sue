//! One optional directional light on a World Space camera. The ordinary
//! model lights, self shadows and fog stay on the original model layers.

use crate::anim::{self, motion};
use crate::doc::Edit;
use crate::three::{self, View3D};
use sue_core::{Arena, Entity, EntityId, Value, txn::SetProperty};
use sue_model::picture;

pub use motion::world_light::{active, at, ease_at, has_key, key, keyed, remove, reset, set_ease};

/// The whole-shot switch. Its absence keeps each model's local lighting.
pub const ENABLED: &str = "view3d.world_light.enabled";

/// Saved numeric controls and their timeline channels, in the same order.
pub const CHANNELS: [&str; 10] = [
    "view3d.world_light.angle",
    "view3d.world_light.elevation",
    "view3d.world_light.intensity",
    "view3d.world_light.ambient",
    "view3d.world_light.follow",
    "view3d.world_light.opacity",
    "view3d.world_light.softness",
    "view3d.world_light.red",
    "view3d.world_light.green",
    "view3d.world_light.blue",
];

/// A light at one frame, independent of the camera's lens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// Use this light for all models in the shot.
    pub enabled: bool,
    /// Degrees about the vertical axis. Zero lights from positive Z.
    pub angle: f32,
    /// Degrees above the ground, from -89 to 89.
    pub elevation: f32,
    /// Direct light, from 0 to 2.
    pub intensity: f32,
    /// Ambient light, from 0 to 1.
    pub ambient: f32,
    /// Fraction of the camera's horizontal turn added to the angle.
    pub follow: f32,
    /// Strength of shadows on other objects and drawings, from 0 to 1.
    pub opacity: f32,
    /// Width of the soft edge, from 0 to 1.
    pub softness: f32,
    /// Shadow multiply color in sRGB, channels from 0 to 1.
    pub tint: [f32; 3],
}

impl Default for Light {
    fn default() -> Self {
        Self {
            enabled: false,
            angle: 45.,
            elevation: View3D::LIGHT_HEIGHT,
            intensity: 1.,
            ambient: 0.25,
            follow: 0.,
            opacity: 0.65,
            softness: 0.12,
            tint: [0.; 3],
        }
    }
}

impl Light {
    /// Read the static settings. A camera made before shared lights keeps
    /// its old appearance until the light is explicitly switched on.
    #[must_use]
    pub fn of(entity: &Entity) -> Self {
        let base = Self {
            enabled: entity.property(ENABLED).and_then(Value::as_bool) == Some(true),
            ..Self::default()
        };
        base.sample(|name| entity.properties().f64(name))
    }

    pub(crate) fn sample(self, read: impl Fn(&str) -> Option<f64>) -> Self {
        let base = self.values();
        let [
            angle,
            elevation,
            intensity,
            ambient,
            follow,
            opacity,
            softness,
            r,
            g,
            b,
        ] = std::array::from_fn(|i| {
            read(CHANNELS[i])
                .map(|v| v as f32)
                .filter(|v| v.is_finite())
                .unwrap_or(base[i])
        });
        let unit = |v: f32| v.clamp(0., 1.);
        Self {
            enabled: self.enabled,
            angle: motion::figure::angle(angle),
            elevation: elevation.clamp(-89., 89.),
            intensity: intensity.clamp(0., 2.),
            ambient: unit(ambient),
            follow: unit(follow),
            opacity: unit(opacity),
            softness: unit(softness),
            tint: [r, g, b].map(unit),
        }
    }

    /// Numeric channel values in [`CHANNELS`] order.
    #[must_use]
    pub fn values(&self) -> [f32; CHANNELS.len()] {
        [
            self.angle,
            self.elevation,
            self.intensity,
            self.ambient,
            self.follow,
            self.opacity,
            self.softness,
            self.tint[0],
            self.tint[1],
            self.tint[2],
        ]
    }

    /// Whether all controls are within their editable ranges.
    #[must_use]
    pub fn valid(&self) -> bool {
        (-180.0..=180.0).contains(&self.angle)
            && (-89.0..=89.0).contains(&self.elevation)
            && (0.0..=2.0).contains(&self.intensity)
            && self.values()[3..]
                .iter()
                .all(|value| (0.0..=1.0).contains(value))
    }

    /// Effective horizontal direction in world coordinates.
    #[must_use]
    pub fn azimuth(&self, camera_yaw: f32) -> f32 {
        motion::figure::angle(self.angle + self.follow * camera_yaw)
    }

    /// Unit vector toward the light. Both modeling and casting use this direction.
    #[must_use]
    pub fn direction(&self, camera_yaw: f32) -> [f32; 3] {
        three::surface::light_of(&self.illuminate(View3D::default(), camera_yaw))
    }

    /// Maximum shadow opacity. Ambient light still reaches the receiver.
    #[must_use]
    pub fn strength(&self) -> f32 {
        if self.enabled {
            self.opacity * self.intensity.min(1.) * (1. - self.ambient)
        } else {
            0.
        }
    }

    pub(super) fn illuminate(&self, layer: View3D, yaw: f32) -> View3D {
        View3D {
            light: self.azimuth(yaw),
            light_height: self.elevation,
            intensity: self.intensity,
            ambient: self.ambient,
            follow_light: false,
            ..layer
        }
    }
}

/// Resolve preview, timeline and stored settings in that order. A disabled
/// light needs no shadow map and does not invalidate held model shots.
pub(crate) fn resolved(
    arena: &Arena,
    camera: EntityId,
    frame: Option<&crate::composite::FrameView>,
) -> Option<Light> {
    let light = frame
        .and_then(|view| view.world_light(camera))
        .or_else(|| Some(Light::of(arena.get_by_id(camera).ok()?)))?;
    (light.enabled && light.valid()).then_some(light)
}

/// A shared light follows the camera layer's visibility and locks.
#[must_use]
pub fn editable(arena: &Arena, camera: EntityId) -> bool {
    super::is_world(arena, camera)
        && picture::picture_of(arena, camera).is_some()
        && three::scene::editable(arena, camera)
        && anim::editing::range::layer_editable(arena, camera)
}

pub(crate) fn checked(arena: &Arena, camera: EntityId) -> Result<&Entity, String> {
    if !super::is_world(arena, camera) {
        return Err(tr!("world-model-pick"));
    }
    if !editable(arena, camera) {
        return Err(tr!("world-model-protected"));
    }
    arena.get_by_id(camera).map_err(|_| tr!("world-model-pick"))
}

/// Toggle the light for the whole shot without touching any numeric keys.
///
/// # Errors
/// The camera must be visible and editable.
pub fn set_enabled(arena: &Arena, camera: EntityId, enabled: bool) -> Result<Edit, String> {
    checked(arena, camera)?;
    Ok(Edit::new(tr!("world-light-change")).then(SetProperty::new(camera, ENABLED, enabled)))
}

/// Change static lighting in one reversible edit.
///
/// # Errors
/// The camera must be editable, free of lighting keys and the controls valid.
pub fn set(arena: &Arena, camera: EntityId, light: &Light) -> Result<Edit, String> {
    if keyed(checked(arena, camera)?) {
        return Err(tr!("world-light-keyed"));
    }
    if !light.valid() {
        return Err(tr!("light-key-invalid"));
    }
    let mut edit = set_enabled(arena, camera, light.enabled)?;
    for (name, value) in CHANNELS.into_iter().zip(light.values()) {
        edit = edit.then(SetProperty::new(camera, name, f64::from(value)));
    }
    Ok(edit)
}

pub(super) const CASTS: &str = "view3d.world_light.casts";
pub(super) const RECEIVES: &str = "view3d.world_light.receives";

fn flag(arena: &Arena, id: EntityId, key: &str, default: bool) -> bool {
    let root = super::member(arena, id);
    super::direct_owner(arena, root).is_some()
        && arena.get_by_id(root).is_ok_and(|entity| {
            entity
                .property(key)
                .and_then(Value::as_bool)
                .unwrap_or(default)
        })
}

/// Models cast by default. A drawing casts only after explicit opt-in.
/// A nested drawing or cel reads the setting on its whole World plane.
#[must_use]
pub fn casts(arena: &Arena, member: EntityId) -> bool {
    flag(arena, member, CASTS, three::is_3d(arena, member))
}

/// All World members receive cast shadows by default. The painted alpha
/// of a drawing still determines where a shadow can land.
#[must_use]
pub fn receives(arena: &Arena, member: EntityId) -> bool {
    flag(arena, member, RECEIVES, true)
}

/// Whether this linked layer can edit its participation in shared shadows.
#[must_use]
pub fn member_editable(arena: &Arena, member: EntityId) -> bool {
    super::direct_owner(arena, member).is_some_and(|camera| {
        editable(arena, camera)
            && super::check_member(arena, camera, member, true).is_ok()
            && anim::editing::range::layer_editable(arena, member)
    })
}

fn set_flag(arena: &Arena, member: EntityId, key: &str, enabled: bool) -> Result<Edit, String> {
    if super::direct_owner(arena, member).is_none() {
        return Err(tr!("world-model-member"));
    }
    if !member_editable(arena, member) {
        return Err(tr!("world-model-protected"));
    }
    Ok(Edit::new(tr!("world-light-change")).then(SetProperty::new(member, key, enabled)))
}

/// Set whether this model or drawing casts shadows on other members.
///
/// # Errors
/// Requires a direct World member and an editable member and camera.
pub fn set_casts(arena: &Arena, member: EntityId, enabled: bool) -> Result<Edit, String> {
    set_flag(arena, member, CASTS, enabled)
}

/// Set whether this member receives shadows from other members.
///
/// # Errors
/// Requires a direct World member and an editable member and camera.
pub fn set_receives(arena: &Arena, member: EntityId, enabled: bool) -> Result<Edit, String> {
    set_flag(arena, member, RECEIVES, enabled)
}

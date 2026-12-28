//! Editable layer bindings. The source pixels stay in the picture.
use super::{Channel, Pose, Role, Take};
use crate::doc;
use sue_core::{Arena, EntityId};
use sue_model::picture::{self, LayerKind};

mod codec;
mod suggest;

pub(super) const PROPERTY: &str = "paint.avatar.rig";
/// Bound the editable mesh surface and work done on a single request.
pub const MAX_PARTS: usize = 128;
// Also allow disabled parts with customized pivots and shapes. A plain
// excluded layer uses no storage and does not count against either cap.
const MAX_STORED: usize = MAX_PARTS * 2;
/// Maximum number of artist expressions.
pub const MAX_EXPRESSIONS: usize = 64;
/// Keyed shape targets per layer.
pub const MAX_FORMS: usize = 96;
/// Handles per shape.
pub const MAX_PINS: usize = 48;

/// Positions and moves use fractions of the untrimmed picture. The art may be resized.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pin {
    /// Location on the undeformed drawing.
    pub position: [f32; 2],
    /// How far this area moves.
    pub shift: [f32; 2],
    /// Falloff distance as a fraction of the shorter picture dimension.
    pub radius: f32,
}

/// A custom shape at an axis stop, applied on top of the generated movement.
#[derive(Clone, PartialEq, Debug)]
pub struct Keyform {
    /// The axis being driven.
    pub channel: Channel,
    /// Index in the axis, independent of timeline frame numbers.
    pub stop: usize,
    /// Additional translation.
    pub shift: [f32; 2],
    /// Local x and y scale around the pivot.
    pub scale: [f32; 2],
    /// Angle in degrees, clockwise positive.
    pub angle: f32,
    /// Optional absolute opacity factor for this stop.
    pub opacity: Option<f32>,
    /// Local shape adjustments.
    pub pins: Vec<Pin>,
}
impl Keyform {
    /// A stop with no manual edits.
    #[must_use]
    pub fn new(channel: Channel, stop: usize) -> Self {
        Self {
            channel,
            stop,
            shift: [0.; 2],
            scale: [1.; 2],
            angle: 0.,
            opacity: None,
            pins: Vec::new(),
        }
    }

    fn valid(&self) -> bool {
        self.stop < self.channel.axis().len()
            && self.shift.iter().all(|a| a.abs() <= 2.)
            && self.scale.iter().all(|a| (0.01..=5.).contains(a))
            && self.angle.abs() <= 180.
            && self.opacity.is_none_or(|v| (0.0..=1.0).contains(&v))
            && self.pins.len() <= MAX_PINS
            && self.pins.iter().all(|p| {
                valid_point(p.position)
                    && p.shift.iter().all(|v| v.abs() <= 2.)
                    && (0.001..=3.).contains(&p.radius)
            })
    }
}
fn valid_point(p: [f32; 2]) -> bool {
    p.iter().all(|v| (-1.0..=2.0).contains(v))
}

/// How a single picture layer participates.
#[derive(Clone, PartialEq, Debug)]
pub struct Setup {
    /// Live reference to a layer. Names remain free to change.
    pub layer: EntityId,
    /// Behavior suggested by its drawing role.
    pub role: Role,
    /// Optional normalized pivot, usually at the attachment of hair or jewelry.
    pub pivot: Option<[f32; 2]>,
    /// Amplitude of generated motion from zero to two.
    pub strength: f32,
    /// Mesh subdivisions on the longest axis. Zero picks a suitable size.
    pub grid: u8,
    /// When present, clip this part to an earlier base.
    pub clip: Option<EntityId>,
    /// Additional edits at specific parameter values.
    pub forms: Vec<Keyform>,
}
impl Setup {
    /// The artist can bind any named or unnamed layer.
    #[must_use]
    pub fn new(layer: EntityId, role: Role) -> Self {
        Self {
            layer,
            role,
            pivot: None,
            strength: 1.,
            grid: 0,
            clip: None,
            forms: Vec::new(),
        }
    }
    fn stored(&self) -> bool {
        *self != Self::new(self.layer, Role::Ignore)
    }
    /// Find a target while editing a control.
    #[must_use]
    pub fn form(&self, channel: Channel, stop: usize) -> Option<&Keyform> {
        self.forms
            .iter()
            .find(|f| f.channel == channel && f.stop == stop)
    }
    /// Replace the target at this stop, or add a new target.
    ///
    /// # Errors
    /// Rejects an invalid shape without disturbing the previous target.
    pub fn set_form(&mut self, form: Keyform) -> Result<(), String> {
        if !form.valid() {
            return Err(tr!("avatar-invalid-form"));
        }
        if let Some(entry) = self
            .forms
            .iter_mut()
            .find(|e| e.channel == form.channel && e.stop == form.stop)
        {
            *entry = form;
        } else if self.forms.len() < MAX_FORMS {
            self.forms.push(form);
        } else {
            return Err(tr!("avatar-invalid-form"));
        }
        Ok(())
    }
    fn valid(&self) -> bool {
        let mut stops = std::collections::HashSet::new();
        (0.0..=2.0).contains(&self.strength)
            && (self.grid == 0 || (2..=24).contains(&self.grid))
            && self.pivot.is_none_or(valid_point)
            && self.forms.len() <= MAX_FORMS
            && self
                .forms
                .iter()
                .all(|f| f.valid() && stops.insert((f.channel, f.stop)))
    }
}

/// A rig describes motion of existing picture layers. Meshes and cropped pixels are derived.
#[derive(Clone, Debug, PartialEq)]
pub struct Rig {
    /// One setup for each eligible layer in the picture.
    pub parts: Vec<Setup>,
    /// Use suggested back-to-front ordering. Disabled by default to preserve the drawing.
    pub sort: bool,
    /// Optional head outline as left, top, right, bottom fractions of the canvas.
    pub head: Option<[f32; 4]>,
    /// Last pose the artist chose to keep.
    pub pose: Pose,
    /// Named, editable expressions.
    pub expressions: Vec<(String, Pose)>,
    /// Optional frame-by-frame performance.
    pub take: Take,
}

impl Rig {
    pub(super) fn encoded(&self) -> sue_core::Value {
        codec::encode(self)
    }

    /// Whether this document already contains a setup.
    #[must_use]
    pub fn saved(arena: &Arena, picture: EntityId) -> bool {
        arena
            .get_by_id(picture)
            .is_ok_and(|entity| entity.property(PROPERTY).is_some())
    }

    /// Get the existing rig or suggest one for the current drawing. New parts in a
    /// saved setup start excluded until the artist decides how they should move.
    ///
    /// # Errors
    /// Returns an error if the setup cannot be read without losing information.
    pub fn load(arena: &Arena, picture: EntityId) -> Result<Self, String> {
        let page = arena
            .get_by_id(picture)
            .map_err(|_| tr!("avatar-picture"))?;
        if picture::size(page).is_none() {
            return Err(tr!("avatar-picture"));
        }
        let take = Take::load(arena, picture)?;
        let Some(data) = page.property(PROPERTY) else {
            return Ok(Self {
                take,
                ..Self::suggest(arena, picture)
            });
        };
        let mut rig = codec::read(data).ok_or_else(|| tr!("avatar-invalid"))?;
        rig.take = take;
        if !rig.valid() {
            return Err(tr!("avatar-invalid"));
        }
        let mut map = std::collections::HashMap::new();
        for part in rig.parts {
            map.insert(part.layer, part);
        }
        rig.parts = eligible(arena, picture)
            .map(|(id, _)| {
                map.remove(&id)
                    .unwrap_or_else(|| Setup::new(id, Role::Ignore))
            })
            .collect();
        Ok(rig)
    }
    /// A one-based performance sample. Without keys, play the preview idle
    /// from the current pose at the chosen frame rate.
    #[must_use]
    pub fn pose_at_frame(&self, frame: f64) -> Pose {
        if self.take.is_empty() {
            let time =
                (frame - 1.).rem_euclid(f64::from(self.take.frames())) / f64::from(self.take.fps());
            self.pose.performed(time as f32, None, 0.)
        } else {
            self.take.sample(frame)
        }
    }

    /// Search by layer in the active setup.
    #[must_use]
    pub fn part(&self, id: EntityId) -> Option<&Setup> {
        self.parts.iter().find(|b| b.layer == id)
    }
    /// Search by layer when editing.
    pub fn part_mut(&mut self, id: EntityId) -> Option<&mut Setup> {
        self.parts.iter_mut().find(|b| b.layer == id)
    }
    /// Return the mesh order, back to front. Keep clipped parts next to their bases.
    #[must_use]
    pub fn order(&self) -> Vec<&Setup> {
        let mut parts: Vec<_> = self
            .parts
            .iter()
            .filter(|b| b.role != Role::Ignore)
            .collect();
        if self.sort {
            let bases: std::collections::HashMap<_, _> = parts
                .iter()
                .enumerate()
                .map(|(i, b)| (b.layer, (b.role.order(), i)))
                .collect();
            parts.sort_by_key(|b| {
                let base = bases
                    .get(&b.clip.unwrap_or(b.layer))
                    .copied()
                    .unwrap_or_default();
                (base, b.clip.is_some())
            });
        }
        parts
    }
    pub(super) fn valid(&self) -> bool {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        self.expressions.len() <= MAX_EXPRESSIONS
            && self.expressions.iter().all(|(name, _)| {
                !name.trim().is_empty()
                    && name.chars().count() <= 80
                    && !name.chars().any(char::is_control)
                    && names.insert(name)
            })
            && self.head.is_none_or(|[l, t, r, b]| {
                valid_point([l, t]) && valid_point([r, b]) && r - l >= 0.01 && b - t >= 0.01
            })
            && self
                .parts
                .iter()
                .all(|part| ids.insert(part.layer) && part.valid())
            && self.parts.iter().filter(|p| p.role != Role::Ignore).count() <= MAX_PARTS
            && self.parts.iter().filter(|p| p.stored()).count() <= MAX_STORED
    }
    /// Verify bindings, ordering and source ownership before rendering or saving.
    ///
    /// # Errors
    /// A stale layer, unusable mask or invalid setup is rejected before writing.
    pub fn check(&self, arena: &Arena, picture: EntityId) -> Result<(), String> {
        if !self.valid() {
            return Err(tr!("avatar-invalid"));
        }
        let enabled = self.order();
        if enabled.is_empty() {
            return Err(tr!("avatar-empty"));
        }
        if !eligible(arena, picture)
            .map(|(id, _)| id)
            .eq(self.parts.iter().map(|part| part.layer))
        {
            return Err(tr!("avatar-stale"));
        }
        let mut bases = std::collections::HashSet::new();
        for part in enabled {
            if let Some(base) = part.clip {
                if !bases.contains(&base) {
                    return Err(tr!("avatar-clip-order"));
                }
            } else {
                bases.insert(part.layer);
            }
        }
        Ok(())
    }
    /// Record just the changed rig, without modifying the source image or visibility.
    ///
    /// # Errors
    /// Refuses a locked document, invalid bindings and incompatible saved data.
    pub fn edit(&self, arena: &Arena, picture: EntityId) -> Result<Option<doc::Edit>, String> {
        self.check(arena, picture)?;
        let page = arena
            .get_by_id(picture)
            .map_err(|_| tr!("avatar-picture"))?;
        if picture::is_locked(page) {
            return Err(tr!("script-locked"));
        }
        let motion = self.take.edit(arena, picture)?;
        let data = codec::encode(self);
        if let Some(old) = page.property(PROPERTY) {
            if *old == data {
                return Ok(motion);
            }
            if codec::read(old).is_none_or(|v| !v.valid()) {
                return Err(tr!("avatar-invalid"));
            }
        }
        let edit = doc::Edit::new(tr!("avatar-rig"))
            .then(sue_core::txn::SetProperty::new(picture, PROPERTY, data));
        Ok(Some(match motion {
            Some(motion) => edit.then(motion),
            None => edit,
        }))
    }
}

fn eligible(
    arena: &Arena,
    picture: EntityId,
) -> impl Iterator<Item = (EntityId, doc::LayerInfo)> + '_ {
    doc::layers(arena, picture)
        .into_iter()
        .filter(move |info| {
            let id = info.id;
            info.kind == LayerKind::Raster
                && !doc::is_folder(arena, id)
                && crate::three::world::owner(arena, id).is_none()
                && !crate::three::is_3d(arena, id)
        })
        .map(|info| (info.id, info))
}

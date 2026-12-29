//! Keep the graph on one joint and three degree curves at a time. The
//! layer's ordinary channels remain a separate, explicit choice.

use super::*;
use crate::figure;
use std::sync::Arc;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    primary: EntityId,
    layer: EntityId,
    model: EntityId,
    revision: [u64; 2],
}

impl Stamp {
    fn of(arena: &Arena, primary: EntityId, layer: EntityId) -> Option<Self> {
        let model = figure::of_layer(arena, layer)?;
        Some(Self {
            primary,
            layer,
            model,
            revision: [
                arena.get_by_id(layer).ok()?.revision(),
                arena.get_by_id(model).ok()?.revision(),
            ],
        })
    }
}

pub(super) struct Rig {
    stamp: Stamp,
    body: figure::Body,
    labels: Vec<String>,
    help: String,
    channels: Vec<String>,
    // A useful starting curve even when no joint was picked on canvas.
    moving: Vec<[bool; 3]>,
}

impl Rig {
    fn read(arena: &Arena, stamp: Stamp) -> Option<Self> {
        let layer = arena.get_by_id(stamp.layer).ok()?;
        let animation = layer.ext::<Animation>()?;
        // The motion module supplies the compatible skeleton in pose
        // order: X/Y/Z per joint followed by local placement values.
        let channels = motion::figure::channels(arena, stamp.layer);
        animation.channel(channels.first()?)?;
        let body = figure::Body::of(arena.get_by_id(stamp.model).ok()?);
        let joints = body.joints();
        if joints.is_empty() || channels.len() != 3 * joints.len() + 7 {
            return None;
        }
        let mut moving = vec![[false; 3]; joints.len()];
        // An incomplete rig cannot play. Do not create a partial one by
        // adding a single axis to a camera-only or unkeyed layer.
        for (index, name) in channels.iter().enumerate() {
            let keys = animation.channel(name)?.keys();
            let first = keys.first()?;
            if let Some(row) = moving.get_mut(index / 3) {
                row[index % 3] = keys.iter().skip(1).any(|key| key.value != first.value);
            }
        }
        let native = if stamp.primary != stamp.layer {
            tr!("graph-world-camera")
        } else if three::world::owner(arena, stamp.layer).is_some() {
            tr!("graph-member-values")
        } else {
            tr!("graph-layer-values")
        };
        let labels = std::iter::once(native)
            .chain(joints.iter().enumerate().map(|(index, joint)| {
                let mark = if moving[index].contains(&true) {
                    "* "
                } else {
                    ""
                };
                format!("{mark}{}. {}", index + 1, crate::localize(joint.name))
            }))
            .collect();
        Some(Self {
            stamp,
            body,
            labels,
            help: tr!("graph-joint-help", name = layer.name()),
            channels,
            moving,
        })
    }

    fn first(&self) -> usize {
        self.moving
            .iter()
            .position(|axes| axes.contains(&true))
            .unwrap_or(0)
    }

    pub(super) fn joint(&self, index: usize, keep: bool) -> Option<Joint<'_>> {
        let axes = self.moving.get(index)?;
        let limits = if self.body.limits_enabled(keep) {
            figure::limits(&self.body, index)
        } else {
            [[-180., 180.]; 3]
        };
        let open = |axis: &usize| limits[*axis][0] < limits[*axis][1];
        let preferred = (0..3)
            .filter(open)
            .find(|&axis| axes[axis])
            .or_else(|| (0..3).find(open))
            .unwrap_or(0);
        Some(Joint {
            layer: self.stamp.layer,
            model: self.stamp.model,
            revision: self.stamp.revision[1],
            index,
            names: [0, 1, 2].map(|axis| self.channels[3 * index + axis].as_str()),
            limits,
            preferred,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Joint<'a> {
    pub(super) layer: EntityId,
    pub(super) model: EntityId,
    pub(super) revision: u64,
    pub(super) index: usize,
    pub(super) names: [&'a str; 3],
    limits: [[f32; 2]; 3],
    pub(super) preferred: usize,
}

impl Joint<'_> {
    pub(super) fn fixed(self, axis: usize) -> bool {
        let [min, max] = self.limits[axis];
        min >= max
    }

    pub(super) fn limits(self, axis: usize, value: f64) -> [f64; 2] {
        let [min, max] = self.limits[axis].map(f64::from);
        if min <= -180. && max >= 180. {
            return [f64::NEG_INFINITY, f64::INFINITY];
        }
        // Curves unwrap across a half-turn. Apply an anatomical stop
        // on the nearest revolution without introducing a 360 degree jump.
        let offset = 360. * ((value - (min + max) * 0.5) / 360.).round();
        [min + offset, max + offset]
    }
}

#[derive(Default)]
pub(super) struct Picker {
    stamp: Option<Stamp>,
    rig: Option<Arc<Rig>>,
    language: sue_lang::Watch,
    followed: Option<usize>,
    pub(super) selected: Option<usize>,
    pub(super) width: f32,
}

impl Picker {
    /// Avoid formatting every channel name or scanning the entire clip
    /// on every animation frame. No model buffers or curves are retained.
    pub(super) fn sync(
        &mut self,
        arena: &Arena,
        primary: EntityId,
        layer: Option<EntityId>,
        picked: Option<usize>,
    ) -> Option<Arc<Rig>> {
        self.width = 0.;
        let next = layer.and_then(|layer| Stamp::of(arena, primary, layer));
        let mut reset = self.rig.is_none();
        let translated = next.is_some() && self.language.changed();
        if self.stamp != next || translated {
            let owner = |s: Stamp| (s.primary, s.layer, s.model);
            reset |= self.stamp.map(owner) != next.map(owner);
            self.stamp = next;
            self.rig = next.and_then(|stamp| Rig::read(arena, stamp)).map(Arc::new);
        }
        let rig = self.rig.as_ref()?;
        let valid = |index: &usize| *index < rig.moving.len();
        let picked = picked.filter(valid);
        if reset || self.selected.is_some_and(|i| !valid(&i)) {
            self.selected = Some(picked.unwrap_or_else(|| rig.first()));
        } else if picked.is_some() && picked != self.followed {
            self.selected = picked;
        }
        self.followed = picked;
        Some(Arc::clone(rig))
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        rig: &Rig,
        theme: &Theme,
    ) -> Option<usize> {
        let side = Density::of(ui).icon_button();
        let gap = theme.space(Space::P2);
        let space = (area.width() - 3. * side - 6. * gap).max(0.);
        self.width = (space * 0.56).min(7.5 * side);
        let rect = Rect::from_min_size(area.min + vec2(gap, gap), vec2(self.width, side));
        let mut choice = self.selected.map_or(0, |index| index + 1);
        let response = wm_ui::input::dropdown_wheel_on_focus(ui, |ui| {
            wm_ui::dropdown(
                ("graph-joint", rig.stamp.layer, rig.stamp.model),
                &mut choice,
                &rig.labels,
            )
            .label(&tr!("graph-joint"))
            .show_at(ui, rect, theme)
        });
        wm_ui::tooltip(response, &wm_ui::Tip::new(&rig.help), theme);
        let joint = choice.checked_sub(1);
        if joint == self.selected {
            return None;
        }
        self.selected = joint;
        if joint.is_some() {
            self.followed = joint;
        }
        joint
    }
}

pub(super) fn locked(
    arena: &Arena,
    sequence: &sue_model::Sequence,
    picture: EntityId,
    entity: &Entity,
    joint: Option<Joint<'_>>,
) -> bool {
    let layer = entity.id();
    let protected_track = |id| {
        anim::track_for_layer(arena, sequence, id).is_some_and(|i| sequence.tracks[i].locked)
            || anim::setup::track_of_layer(sequence, id).is_some_and(|i| sequence.tracks[i].locked)
    };
    picture::is_locked(entity)
        || protected_track(layer)
        || doc::folders_around(arena, layer)
            .into_iter()
            .any(|folder| arena.get_by_id(folder).is_ok_and(picture::is_locked))
        || three::world::owner(arena, layer)
            .is_some_and(|id| !three::scene::editable(arena, id) || protected_track(id))
        || joint.is_some_and(|joint| {
            layer != joint.layer
                || figure::of_layer(arena, layer) != Some(joint.model)
                || picture::picture_of(arena, layer) != Some(picture)
                || !motion::figure::editable(arena, layer)
                || arena.get_by_id(picture).is_ok_and(picture::is_locked)
                || !arena.get_by_id(joint.model).is_ok_and(|model| {
                    !picture::is_locked(model) && model.revision() == joint.revision
                })
        })
}

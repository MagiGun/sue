//! A frame's layer stack. Exposure, cameras and motion all need painting
//! order, but none need the names, styles or locks of the layer palette.

use std::collections::HashMap;

use sue_core::{Arena, Entity, EntityId};
use sue_model::{Sequence, picture};

use super::{Onion, cel_at, folders, track_folder};
use crate::{composite::FrameView, doc};

#[cfg(test)]
mod tests;

pub(super) struct Layer<'a> {
    pub id: EntityId,
    pub entity: &'a Entity,
}

pub(super) fn layers(arena: &Arena, picture: EntityId) -> impl Iterator<Item = Layer<'_>> {
    picture::layers(arena, picture)
        .into_iter()
        .filter_map(|id| {
            Some(Layer {
                id,
                entity: arena.get_by_id(id).ok()?,
            })
        })
}

pub(super) struct Stack<'a> {
    arena: &'a Arena,
    picture: EntityId,
    pub layers: Vec<Layer<'a>>,
    members: Option<HashMap<EntityId, Vec<EntityId>>>,
}

impl<'a> Stack<'a> {
    pub(super) fn new(arena: &'a Arena, picture: EntityId) -> Self {
        Self {
            arena,
            picture,
            layers: layers(arena, picture).collect(),
            members: None,
        }
    }

    pub(super) fn view(
        &mut self,
        sequence: &Sequence,
        frame: u32,
        onion: Option<&Onion>,
    ) -> FrameView {
        let mut out = super::view(sequence, frame, onion);
        let time = sue_core::Time::from_frames(i64::from(frame), sequence.rate);
        out.fill_colors = self
            .layers
            .iter()
            .filter_map(|layer| {
                let swatch = doc::swatches::link(layer.entity)?;
                let color = doc::swatches::animation::animated(self.arena, swatch, time)?;
                Some((layer.id, color))
            })
            .collect();
        out.fill_colors.sort_unstable_by_key(|pair| pair.0);
        let mut shown = HashMap::new();
        for i in folders(sequence) {
            let track = &sequence.tracks[i];
            if let Some(folder) = track_folder(track) {
                let now = cel_at(track, sequence.rate, frame);
                // Each linked row hides all but its own cel. Two different
                // exposures for one folder therefore hide every cel.
                let selected = shown.entry(folder).or_insert(now);
                if *selected != now {
                    *selected = None;
                }
            }
        }
        if !shown.is_empty() {
            for layer in &self.layers {
                if let Some(folder) = doc::folder_of(self.arena, layer.id)
                    && let Some(&current) = shown.get(&folder)
                    && current != Some(layer.id)
                {
                    out.hidden.insert(layer.id);
                }
            }
        }
        let at = sue_core::Time::from_frames(i64::from(frame), sequence.rate);
        out.fx = self
            .layers
            .iter()
            .filter_map(|layer| Some((layer.id, super::motion::fx::sample(layer.entity, at)?)))
            .collect();
        out.fx.sort_unstable_by_key(|pair| pair.0);
        self.expand(out)
    }

    /// Extend hidden folders once for cels and again after standalone
    /// clips. Preserve the existing ordering of faint folder skins.
    pub(super) fn expand(&mut self, mut view: FrameView) -> FrameView {
        if !view.onion.is_empty() {
            return super::cels::whole_folders(self.arena, self.picture, view);
        }
        let hidden: Vec<_> = view
            .hidden
            .iter()
            .copied()
            .filter(|&id| doc::is_folder(self.arena, id))
            .collect();
        if hidden.is_empty() {
            return view;
        }
        // Same membership as doc::members, with the same ancestry limits,
        // walking the stack just once even for many hidden folder cels.
        let members = self.members.get_or_insert_with(|| {
            let mut members = HashMap::<_, Vec<_>>::new();
            for layer in &self.layers {
                for parent in doc::folders_around(self.arena, layer.id) {
                    members.entry(parent).or_default().push(layer.id);
                }
            }
            members
        });
        for folder in hidden {
            if let Some(ids) = members.get(&folder) {
                view.hidden.extend(ids);
            }
        }
        view
    }
}

//! Separate a keyed actor from the layer's still model and its camera.
//! Draft joints are part of the editor's frame only. Picking and rendering
//! share the same sample. Gesture cancellation just drops this override.

use super::{AppletContext, Arena, EntityId, SuePaint, Time};
use crate::{
    anim::{
        self,
        motion::figure::{self as actor, Sample},
    },
    doc, figure, three,
};
use sue_model::picture;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(crate) struct ActorDraft {
    layer: EntityId,
    model: EntityId,
    playhead: Time,
    time: Time,
    revision: [u64; 2],
    from: Sample,
    shown: Sample,
}

impl ActorDraft {
    fn revision(arena: &Arena, layer: EntityId, model: EntityId) -> Option<[u64; 2]> {
        Some([
            arena.get_by_id(layer).ok()?.revision(),
            arena.get_by_id(model).ok()?.revision(),
        ])
    }
    fn matches(&self, paint: &SuePaint, arena: &Arena, id: EntityId) -> bool {
        self.layer == id
            && paint.timeline_time_3d(arena) == Some(self.playhead)
            && anim::cadence::movement_time(arena, id, self.playhead) == self.time
            && paint.active_figure(arena) == Some(id)
            && figure::of_layer(arena, id) == Some(self.model)
            && Self::revision(arena, id, self.model) == Some(self.revision)
            && paint.picture() == picture::picture_of(arena, id)
    }
}

impl SuePaint {
    pub(crate) fn active_figure(&self, arena: &Arena) -> Option<EntityId> {
        let layer = self.layer()?;
        let id = if three::world::is_world(arena, layer) {
            self.extras
                .world
                .selected
                .filter(|&member| three::world::owner(arena, member) == Some(layer))?
        } else {
            layer
        };
        figure::of_layer(arena, id).map(|_| id)
    }

    /// Live pose and placement tools edit the tick they display. The
    /// camera and timeline commands still address exact project frames.
    pub(in crate::studio) fn movement_time_3d(
        &self,
        arena: &Arena,
        layer: EntityId,
    ) -> Option<Time> {
        self.timeline_time_3d(arena)
            .map(|time| anim::cadence::movement_time(arena, layer, time))
    }

    pub(crate) fn figure_time(&self, arena: &Arena, layer: EntityId) -> Option<Time> {
        self.movement_time_3d(arena, layer)
            .filter(|_| actor::animated(arena, layer))
    }

    pub(crate) fn figure_now(&self, arena: &Arena, layer: EntityId) -> Option<Sample> {
        if let Some(draft) = self
            .actor_draft
            .as_ref()
            .filter(|d| d.matches(self, arena, layer))
        {
            return Some(draft.shown.clone());
        }
        if let Some(time) = self.timeline_time_3d(arena) {
            return actor::current(arena, layer, time);
        }
        let model = arena.get_by_id(figure::of_layer(arena, layer)?).ok()?;
        Some(Sample {
            pose: figure::Pose::of(model),
            place: three::Placement::of(model),
        })
    }

    pub(crate) fn pose_edit(
        &self,
        arena: &Arena,
        layer: EntityId,
        pose: &figure::Pose,
        label: &str,
    ) -> Option<doc::Edit> {
        if let Some(time) = self.figure_time(arena, layer) {
            let mut sample = actor::sample(arena, layer, time)?;
            if sample.pose == *pose {
                return None;
            }
            sample.pose = pose.clone();
            return self.actor_edit(arena, layer, time, &sample);
        }
        figure::set_pose(arena, layer, pose, label)
    }

    fn actor_edit(
        &self,
        arena: &Arena,
        layer: EntityId,
        time: Time,
        sample: &Sample,
    ) -> Option<doc::Edit> {
        let picture = self.picture()?;
        if picture::picture_of(arena, layer) != Some(picture) || !actor::editable(arena, layer) {
            return None;
        }
        let edit = actor::key(arena, layer, time, sample, self.extras.world.shots.ease())?;
        Some(anim::setup::with_layer_track(arena, picture, layer, edit))
    }

    pub(crate) fn key_figure(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some(layer) = self.active_figure(arena) else {
            return cx.notify(tr!("pick-a-drawing-figure-layer"));
        };
        if self
            .picture()
            .and_then(|id| anim::timeline(arena, id))
            .is_none()
        {
            self.run("anim.timeline.new", cx);
            return;
        }
        let Some(time) = self.movement_time_3d(arena, layer) else {
            return cx.notify(tr!("world-timeline-off"));
        };
        let Some(edit) = self
            .figure_now(arena, layer)
            .and_then(|sample| self.actor_edit(arena, layer, time, &sample))
        else {
            return cx.fail(tr!("figure-key-protected"));
        };
        if let Some(doc) = self.doc_mut() {
            doc.playing = None;
        }
        if Self::apply(cx, edit) {
            self.panels.timeline = true;
            // Touch has a live key indicator beside the drawing. A toast
            // here would cover the figure on short landscape screens.
            if cx.view.form_factor == sue_platform::FormFactor::Desktop {
                cx.notify(tr!("figure-key-ready"));
            }
        }
    }

    pub(crate) fn preview_figure(&self, arena: &Arena) -> Option<(EntityId, Sample)> {
        let draft = self.actor_draft.as_ref()?;
        draft
            .matches(self, arena, draft.layer)
            .then(|| (draft.layer, draft.shown.clone()))
    }

    pub(crate) fn clear_figure_preview(&mut self) {
        self.actor_draft = None;
    }

    /// A draft always starts with the full evaluated pose. If the layer
    /// or playhead changes mid-gesture, ignore it until the next press.
    pub(super) fn edit_actor_draft(
        &mut self,
        arena: &Arena,
        layer: EntityId,
        edit: impl FnOnce(&mut Sample),
    ) -> bool {
        if self.actor_draft.is_none() {
            let Some(playhead) = self.timeline_time_3d(arena) else {
                return false;
            };
            let time = anim::cadence::movement_time(arena, layer, playhead);
            let Some(from) = actor::sample(arena, layer, time) else {
                return actor::animated(arena, layer);
            };
            let Some(model) = figure::of_layer(arena, layer) else {
                return true;
            };
            let Some(revision) = ActorDraft::revision(arena, layer, model) else {
                return true;
            };
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            self.actor_draft = Some(ActorDraft {
                layer,
                model,
                playhead,
                time,
                revision,
                shown: from.clone(),
                from,
            });
        }
        if self
            .actor_draft
            .as_ref()
            .is_some_and(|d| d.matches(self, arena, layer))
            && let Some(d) = self.actor_draft.as_mut()
        {
            edit(&mut d.shown);
        }
        true
    }

    /// Even a cancelled key or an unchanged gesture consumes its draft.
    /// Do not let the caller restore the keyed pose into the still model.
    pub(super) fn finish_actor_draft(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
    ) -> bool {
        let Some(draft) = self.actor_draft.take() else {
            return false;
        };
        if draft.matches(self, &cx.world.arena, layer)
            && draft.from != draft.shown
            && let Some(change) = self.actor_edit(&cx.world.arena, layer, draft.time, &draft.shown)
        {
            Self::apply(cx, change);
        }
        true
    }

    pub(super) fn place_figure_edit(
        &self,
        arena: &Arena,
        layer: EntityId,
        next: three::Placement,
        label: &str,
    ) -> Option<doc::Edit> {
        if let Some(time) = self.figure_time(arena, layer) {
            let mut sample = actor::sample(arena, layer, time)?;
            sample.place = next;
            return self.actor_edit(arena, layer, time, &sample);
        }
        three::set_placement(arena, layer, &next, label)
    }
}

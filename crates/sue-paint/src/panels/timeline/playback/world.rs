//! Keep animation playback proportional to the work a device can finish
//! between frames. Never alter the picture, the paused view or exports.
use crate::{
    composite::FrameView,
    three::{self, View3D},
};
use sue_core::{Arena, EntityId};

/// Playback is a local display choice. Stills, saved keys and export
/// always use the authored camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Preview {
    #[default]
    Adaptive,
    Full,
    Half,
    Draft,
}

impl Preview {
    pub(crate) fn of(command: &str) -> Option<Self> {
        match command {
            "anim.preview3d.auto" => Some(Self::Adaptive),
            "anim.preview3d.full" => Some(Self::Full),
            "anim.preview3d.half" => Some(Self::Half),
            "anim.preview3d.draft" => Some(Self::Draft),
            _ => None,
        }
    }

    pub(super) fn step(self, size: [u32; 2], quality: &Quality) -> u32 {
        match self {
            Self::Adaptive => quality.step(size),
            Self::Full => 1,
            Self::Half => 2,
            Self::Draft => size[0].max(size[1]).div_ceil(480).max(1),
        }
    }
}

#[derive(Default)]
pub(crate) struct Quality {
    level: usize,
    late: u8,
    steady: u8,
}

impl Quality {
    // Two over-budget frames reduce detail. Wait a second or so before
    // trying a finer grid to avoid jumping back and forth every frame.
    pub(super) fn update(&mut self, elapsed: f64, fps: f64) {
        let cost = elapsed * fps;
        if cost > 1.55 {
            self.steady = 0;
            self.late += 1;
            if self.late >= 2 {
                self.level = (self.level + 1).min(3);
                self.late = 0;
            }
        } else {
            self.late = 0;
            if cost <= 1.18 {
                self.steady += 1;
                if self.steady >= 24 {
                    self.level = self.level.saturating_sub(1);
                    self.steady = 0;
                }
            } else {
                self.steady = 0;
            }
        }
    }

    pub(super) fn step(&self, size: [u32; 2]) -> u32 {
        let limit = [1024, 640, 480, 320][self.level];
        size[0].max(size[1]).div_ceil(limit).max(1)
    }
}

/// Only live camera rasters are reduced. Flat layers still composite
/// at picture size, and existing key sample values remain intact.
pub(super) fn preview(arena: &Arena, picture: EntityId, view: &mut FrameView, step: u32) {
    if step <= 1 {
        return;
    }
    for layer in sue_model::picture::layers(arena, picture) {
        if view.hidden.contains(&layer) {
            continue;
        }
        let Ok(entity) = arena.get_by_id(layer) else {
            continue;
        };
        let world = three::world::is_camera(entity);
        let keyed = view.view_3d(layer);
        // A static 3D model already has a full-resolution raster. Its
        // World owner, if present, supplies the only visible projection.
        if !world
            && ((keyed.is_none() && view.figure(layer).is_none())
                || entity.class() != three::CLASS
                || three::world::owner(arena, layer).is_some())
        {
            continue;
        }
        let mut camera = keyed.unwrap_or_else(|| View3D::of(entity));
        camera.fast = true;
        if !world && step > camera.shrink {
            camera.line_width *= camera.shrink.max(1) as f32 / step as f32;
        }
        camera.shrink = camera.shrink.max(step);
        if let Some((_, existing)) = view.views_3d.iter_mut().find(|(id, _)| *id == layer) {
            *existing = camera;
        } else {
            view.views_3d.push((layer, camera));
        }
    }
}

/// Keep a keyed mannequin responsive while a joint is held. The
/// override only exists for the gesture and never enters its pose key.
pub(super) fn preview_actor(arena: &Arena, frame: &mut FrameView, layer: EntityId) {
    let camera = three::world::owner(arena, layer)
        .filter(|_| frame.world_edit != Some(layer))
        .unwrap_or(layer);
    let Some(tile) = crate::doc::raster(arena, camera) else {
        return;
    };
    let size = [tile.width(), tile.height()];
    if three::Quick::shrink_for(size) <= 1 {
        return;
    }
    let Some(lens) = frame
        .view_3d(camera)
        .or_else(|| arena.get_by_id(camera).ok().map(View3D::of))
    else {
        return;
    };
    if lens.fast {
        return;
    }
    frame.views_3d.retain(|(id, _)| *id != camera);
    frame
        .views_3d
        .push((camera, three::Quick::view(&lens, size)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_quality_overrides_adaptive_only_during_playback() {
        let mut quality = Quality::default();
        let size = [3840, 2160];
        quality.update(0.12, 24.);
        quality.update(0.12, 24.);
        for (id, step) in [("auto", 6), ("full", 1), ("half", 2), ("draft", 8)] {
            let current = Preview::of(&format!("anim.preview3d.{id}")).unwrap();
            assert_eq!(current.step(size, &quality), step);
        }
        assert!(Preview::of("unknown").is_none());
    }

    #[test]
    fn animated_actor_preview_keeps_perspective_and_the_resting_pose() {
        use crate::anim::motion::figure;
        use sue_core::ReversibleTransaction;
        let mut arena = Arena::new();
        let (mut add, picture) = crate::doc::create(&crate::doc::NewPicture {
            width: 320,
            height: 240,
            ..Default::default()
        })
        .unwrap();
        add.apply(&mut arena).unwrap();
        let (mut add, layer) = three::new_layer(
            &arena,
            picture,
            None,
            "Figure",
            crate::figure::new_model("Study"),
        )
        .unwrap();
        add.apply(&mut arena).unwrap();
        let mut view = FrameView::default();
        preview(&arena, picture, &mut view, 2);
        assert!(view.views_3d.is_empty());
        let pose = figure::current(&arena, layer, sue_core::Time::ZERO).unwrap();
        let lens = View3D {
            yaw: 15.,
            line_width: 3.,
            ..Default::default()
        };
        view.figures.push((layer, pose.clone()));
        view.views_3d.push((layer, lens));
        preview(&arena, picture, &mut view, 1);
        assert_eq!(view.view_3d(layer), Some(lens));
        preview(&arena, picture, &mut view, 3);
        let low = view.view_3d(layer).unwrap();
        assert_eq!(low.yaw, 15.);
        assert_eq!(low.shrink, 3);
        assert_eq!(low.line_width, 1.);
        assert_eq!(view.figure(layer), Some(&pose));
        assert_eq!(
            figure::current(&arena, layer, sue_core::Time::ZERO),
            Some(pose)
        );
    }

    #[test]
    fn world_preview_steps_down_on_sustained_lag_and_recovers() {
        let mut q = Quality::default();
        let size = [768, 432];
        assert_eq!(q.step(size), 1);
        q.update(0.09, 24.);
        assert_eq!(q.step(size), 1);
        q.update(0.09, 24.);
        assert_eq!(q.step(size), 2);
        for _ in 0..22 {
            q.update(1. / 24., 24.);
        }
        assert_eq!(q.step(size), 2);
        for _ in 0..2 {
            q.update(1. / 24., 24.);
        }
        assert_eq!(q.step(size), 1);
        assert_eq!(q.step([3840, 2160]), 4);
    }
}

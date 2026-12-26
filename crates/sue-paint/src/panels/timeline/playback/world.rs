//! Keep animation playback proportional to the work a device can finish
//! between frames. Never alter the picture, the paused view or exports.
use crate::{
    composite::FrameView,
    three::{self, View3D},
};
use sue_core::{Arena, EntityId};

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
        let Ok(entity) = arena.get_by_id(layer) else {
            continue;
        };
        if !three::world::is_camera(entity) || view.hidden.contains(&layer) {
            continue;
        }
        let mut camera = view.view_3d(layer).unwrap_or_else(|| View3D::of(entity));
        camera.fast = true;
        camera.shrink = camera.shrink.max(step);
        if let Some((_, existing)) = view.views_3d.iter_mut().find(|(id, _)| *id == layer) {
            *existing = camera;
        } else {
            view.views_3d.push((layer, camera));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

//! Preview the same held drawings as the exposure sheet. Playhead
//! changes stay here until the entire edit succeeds.
use sue_picture::anim::between::Timing;

#[derive(Debug, Clone)]
pub(super) struct Schedule {
    pub(super) first: u32,
    pub(super) limit: u32,
    pub(super) last: u32,
    pub(super) frame: u32,
    pub(super) stride: u32,
    pub(super) timing: Timing,
    fps: f64,
    clock: Option<(f64, u32)>,
}
impl Schedule {
    pub(super) fn new(first: u32, last: u32, limit: usize, fps: f64) -> Self {
        let limit = limit as u32;
        let stride = (last - first - 1) / (limit + 1) + 1;
        let mut out = Self {
            first,
            last,
            limit,
            frame: first,
            stride,
            timing: Timing::Linear,
            fps: fps.clamp(1., 240.),
            clock: None,
        };
        out.frame = out
            .hold(first + (last - first) / 2)
            .max(first + stride)
            .min(last);
        out
    }

    pub(super) fn count(&self) -> u32 {
        (self.last - self.first - 1) / self.stride
    }

    pub(super) fn valid(&self) -> bool {
        (1..=self.limit).contains(&self.count())
    }

    pub(super) fn frames(&self) -> Vec<u32> {
        if !self.valid() {
            return Vec::new();
        }
        (1..=self.count())
            .map(|i| self.first + i * self.stride)
            .collect()
    }

    fn hold(&self, frame: u32) -> u32 {
        if frame == self.last {
            return frame;
        }
        self.first + (frame - self.first) / self.stride * self.stride
    }

    pub(super) fn fraction(&self) -> f32 {
        let t = (self.hold(self.frame) - self.first) as f32 / (self.last - self.first) as f32;
        self.timing.weight(t)
    }

    pub(super) fn move_to(&mut self, frame: u32) {
        self.stop();
        self.frame = frame.clamp(self.first, self.last);
    }

    pub(super) fn expose(&mut self, stride: u32) {
        self.stride = stride.max(1);
        let frame = self.hold(self.frame);
        self.move_to(if frame == self.first && self.valid() {
            self.first + self.stride
        } else {
            frame
        });
    }

    pub(super) fn playing(&self) -> bool {
        self.clock.is_some()
    }

    pub(super) fn stop(&mut self) {
        self.clock = None;
    }

    pub(super) fn play(&mut self, now: f64) {
        self.clock = Some((now, self.frame - self.first));
    }

    // Count wall time, not UI passes. A slow preview may skip a frame
    // but it should not silently stretch the timing of the shot.
    pub(super) fn advance(&mut self, now: f64) -> Option<f64> {
        let (start, offset) = self.clock?;
        let ticks = (now - start).max(0.) * self.fps;
        let loop_length = u64::from(self.last - self.first) + 1;
        self.frame =
            self.first + ((ticks as u64).wrapping_add(u64::from(offset)) % loop_length) as u32;
        Some((1. - ticks.fract()) / self.fps)
    }
}

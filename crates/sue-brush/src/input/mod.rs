//! # The input pipeline: pen samples in, stroke points out
//!
//! A stroke starts with a [`Kind::Down`] sample, carries on with
//! [`Kind::Move`]s and ends with a [`Kind::Up`]. [`Pipeline::push`] takes
//! them one by one, in the order the device sent them, and turns them
//! into [`StrokePoint`]s: where the brush is, how far along the stroke,
//! and every parameter of the brush ([`sue_model::brush::param`]) after
//! its dynamics and the tapers. The stages, each in its own file:
//!
//! 1. **Ingest** (`ingest.rs`): maps to layer space, drops a packet
//!    that comes twice, repairs time that does not go forward, fills a
//!    packet without pressure from the one before (never from a full
//!    press; packets before a pen's first pressure wait for it), and
//!    says where and when the pen lifted. A mouse is a device that
//!    declares one pressure for good ([`Device::Constant`]), not a
//!    fallback.
//! 2. **Pressure** (also `ingest.rs`): the person's pressure curve, a
//!    median of three against single-packet spikes, a limit on how fast
//!    pressure may rise, and a short smoothing against the tablet's
//!    steps. The speed of the pen is measured here, on device time.
//! 3. **Resampling** (`resample.rs`): records at a fixed [`RATE`] in
//!    device time, so the stabilizer does not depend on how often the
//!    device or the frames come, laid along a centripetal Catmull-Rom
//!    curve through the device's records, so places far apart (a mouse,
//!    a fast pen) are joined by arcs, not by straight pieces.
//! 4. **Stabilizer** (`stabilize.rs`): a weighted average of whole
//!    records (place, pressure, tilt, twist and speed together) over a
//!    window of device time set by Clip Studio's 0 to 100 scale, which
//!    shortens as the pen speeds up when "adjust by speed" is on, and
//!    as far as the brush must to trail the pen by no more than
//!    `10 + 1.5 * level` screen points. On the lift it is drained along
//!    the records it still holds, without a kink, onto the pen's path
//!    and along it to where the pen lifted, each place with the pen's
//!    own pressure there; then the line ramps to the lift's pressure
//!    (none, for a pen) unless the brush keeps the last pressure.
//!    At level 0 there is neither resampling nor stabilizer: the curve
//!    goes through the device's own samples.
//! 5. **Curve** (`curve.rs`): a centripetal Catmull-Rom curve through
//!    the records, built segment by segment with an arc-length table and
//!    sampled at even steps of arc length. Only the last two segments
//!    can still change.
//! 6. **Dynamics** (`dynamics.rs`): every binding of the brush, at every
//!    point.
//! 7. **Tapers** (`taper.rs`): the starting and the ending as functions
//!    of arc length. The ending is drawn while the pen is still down, on
//!    the provisional end, so what the artist sees before the lift is
//!    what stays after it.
//! 8. **Flick** (`flick.rs`): with the brush's flick on, a pen that
//!    leaves fast carries the line on along the way the curve was going
//!    as it ended, narrowing to a point; it takes the place of the lift's
//!    ramp, so the run out starts as wide as the line was.
//!
//! What comes out is in two parts. [`Pipeline::committed`] only grows:
//! a point there never changes again. [`Pipeline::tail`] is the rest of
//! the stroke as it stands now; it is worked out afresh on every call
//! and may change with the next sample. After the [`Kind::Up`] the whole
//! stroke is committed and the tail is empty.
//!
//! Three promises hold for every stroke, and the tests hold them:
//!
//! - Nothing after the last contact presses harder than the stroke did
//!   at that contact: a lift never draws a bigger end.
//! - Over the final taper window the size never grows.
//! - The same samples give the same points, however they are split into
//!   calls, on every thread count and platform: nothing here reads a
//!   clock, a frame or the system's math library.

mod carry;
mod curve;
mod dynamics;
mod expression;
mod flick;
mod ingest;
mod math;
mod resample;
mod stabilize;
mod taper;

use sue_model::brush::BrushRegistry;
use sue_model::{BrushPreset, Response};

pub use self::carry::Carry;
use self::curve::Curve;
use self::dynamics::Dynamics;
pub use self::expression::StrokeResponse;
use self::ingest::{Event, Ingest};
use self::resample::Resampler;
use self::stabilize::Stabilizer;
use self::taper::Shaper;

const LANDING: &str = "input.confirm_landing";

/// Record the pressure response with a new line's brush. Older embedded
/// brushes have no such field and keep their original pressure curve on
/// replay, including at the first dot. The library preset stays untouched.
pub fn confirm_pen_landing(preset: &mut BrushPreset) {
    if preset.extra(LANDING).is_none() {
        preset.extra.push((LANDING.to_owned(), vec![1]));
    }
}

/// How many records a second the resampler makes, in device time.
pub const RATE: f64 = 400.0;

/// What a sample says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The tip touched here: the stroke starts.
    Down,
    /// It moved here, or pressed or leaned differently, while touching.
    Move,
    /// It lifted here. A lift is where the line ends, never one more
    /// point pressed at some strength: its pressure is not read.
    Up,
}

/// One packet of a pointing device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// Where, in the space [`Settings::to_layer`] maps from.
    pub pos: [f32; 2],
    /// When, in seconds on the device's clock (or a monotonic one).
    pub time: f64,
    /// How hard it pressed, 0 to 1. `None` when the packet did not say:
    /// the pressure before it is kept.
    pub pressure: Option<f32>,
    /// How far it leans, `[x, y]`, each -1 to 1, 0 upright.
    pub tilt: Option<[f32; 2]>,
    /// Its turn about its own axis, in degrees.
    pub twist: Option<f32>,
    /// What happened.
    pub kind: Kind,
}

impl Sample {
    /// A sample of `kind` at `pos` and `time`, saying nothing else.
    #[must_use]
    pub fn new(kind: Kind, pos: [f32; 2], time: f64) -> Self {
        Self {
            pos,
            time,
            pressure: None,
            tilt: None,
            twist: None,
            kind,
        }
    }

    /// The same sample pressing `pressure`.
    #[must_use]
    pub fn pressing(mut self, pressure: f32) -> Self {
        self.pressure = Some(pressure);
        self
    }
}

/// What kind of device draws the stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Device {
    /// A pen: pressure comes with its packets.
    Pen,
    /// A device that presses the same all the time: a mouse (1), a
    /// finger on a screen that does not feel force. Pressure in its
    /// samples is not read.
    Constant(f32),
}

impl Device {
    /// A mouse: always fully pressed.
    pub const MOUSE: Self = Self::Constant(1.0);
}

/// What a stroke is drawn with besides the brush. Everything here is
/// stored with a stroke that replays, so a replay gives the same points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The device.
    pub device: Device,
    /// The person's own pressure curve, before any brush's.
    pub curve: Response,
    /// Maps a sample's place to the layer's pixels: `x' = m[0][0] x +
    /// m[0][1] y + m[0][2]` and `y' = m[1][0] x + m[1][1] y + m[1][2]`.
    pub to_layer: [[f32; 3]; 2],
    /// Screen points per layer pixel when the stroke was drawn (the
    /// zoom). The stabilizer's farthest lag, the speed it loosens at, the
    /// spacing of the curve's knots and a size measured on the screen
    /// are in screen points.
    pub scale: f32,
    /// The seed of the stroke's chance (the `random` and
    /// `stroke_random` inputs).
    pub seed: u64,
    /// The arc length between two points, in layer pixels. `None`: a
    /// twentieth of the brush's size, from a quarter of a pixel to two.
    /// Values finer than 1/256 pixel fall back to the default spacing.
    pub step: Option<f32>,
}

impl Settings {
    /// For `device`, with a straight pressure curve, samples already in
    /// layer pixels at 100 % zoom, and seed 0.
    #[must_use]
    pub fn new(device: Device) -> Self {
        Self {
            device,
            curve: Response::LINEAR,
            to_layer: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            scale: 1.0,
            seed: 0,
            step: None,
        }
    }
}

/// One point of a stroke: where the brush is and everything about it
/// there. Sizes and lengths are in layer pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct StrokePoint {
    /// Where.
    pub pos: [f32; 2],
    /// How far along the stroke.
    pub arc: f32,
    /// The device time the point stands for.
    pub time: f64,
    /// The pressure, 0 to 1, after the curve and the stabilizer.
    pub pressure: f32,
    /// How fast the pen moved, in layer pixels a second.
    pub speed: f32,
    /// How the pen leaned.
    pub tilt: [f32; 2],
    /// How the pen was turned, degrees from 0 to 360.
    pub twist: f32,
    /// The way the line runs, degrees from 0 to 360 (0 to the right,
    /// 90 down).
    pub direction: f32,
    /// How much of the starting and ending is applied: 1 is none, 0 is
    /// gone. Already in `size` and `opacity`, as the brush says.
    pub taper: f32,
    /// How many times as large the brush was here as it is now: 1, unless
    /// the picture was zoomed since ([`Pipeline::carry`]). Already in
    /// `size`.
    pub wide: f32,
    /// The diameter.
    pub size: f32,
    /// The stroke's opacity here.
    pub opacity: f32,
    /// One dab's strength.
    pub flow: f32,
    /// The tip's own density.
    pub density: f32,
    /// The tip's hardness.
    pub hardness: f32,
    /// The tip's height over its width.
    pub aspect: f32,
    /// The tip's turn, in degrees.
    pub angle: f32,
    /// The distance between dabs.
    pub spacing: f32,
    /// How far dabs fall from the line, in sizes.
    pub scatter: f32,
    /// How strongly the texture breaks the stroke up.
    pub texture_strength: f32,
    /// The paint's hue turn, in degrees.
    pub hue: f32,
    /// The paint's saturation change.
    pub saturation: f32,
    /// The paint's luminosity change.
    pub luminosity: f32,
    /// The parameters beyond the standard ones, in the order of
    /// [`Pipeline::extra_keys`].
    pub extra: Vec<f32>,
}

/// Where the stroke stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// No [`Kind::Down`] yet.
    Waiting,
    /// The pen is down.
    Drawing,
    /// The pen has lifted; everything is committed.
    Done,
}

/// Reuse the short intermediate lists across packets. These are always
/// empty between calls, so clones of a pipeline carry no scratch data.
#[derive(Clone, Debug, Default)]
struct Scratch {
    events: Vec<Event>,
    ticks: Vec<resample::Tick>,
    bases: Vec<curve::Base>,
}

/// One stroke's way from pen samples to stroke points. See the module.
#[derive(Clone, Debug)]
pub struct Pipeline {
    phase: Phase,
    scratch: Scratch,
    ingest: Ingest,
    /// The resampler and the stabilizer; none at stabilization 0, where
    /// the curve goes through the device's own samples.
    steady: Option<(Resampler, Stabilizer)>,
    curve: Curve,
    dynamics: Dynamics,
    stroke_preview: bool,
    hold_lift: bool,
    shaper: Shaper,
    /// The brush flicks into a point when the pen leaves fast.
    flick: bool,
    /// Screen points per layer pixel.
    scale: f32,
    /// The arc length between two points.
    step: f32,
    /// The pen's speed at its latest contacts: device time and layer
    /// pixels a second, the newest last, over [`flick::WINDOW`].
    recent: std::collections::VecDeque<(f64, f32)>,
    /// The pressure of the latest contact.
    last_pressure: f32,
}

impl Pipeline {
    /// A pipeline for one stroke of `preset`, whose parameters `registry`
    /// knows, drawn as `settings` say.
    #[must_use]
    pub fn new(preset: &BrushPreset, registry: &BrushRegistry, settings: Settings) -> Self {
        let scale = if settings.scale.is_finite() && settings.scale > 0.0 {
            settings.scale
        } else {
            1.0
        };
        let response = StrokeResponse::from_preset(preset);
        let dynamics = Dynamics::new(preset, registry, scale, settings.seed, response.full_speed);
        let step = settings
            .step
            .filter(|step| step.is_finite() && *step >= 1. / 256.)
            .unwrap_or_else(|| (dynamics.base_size() * 0.05).clamp(0.25, 2.0));
        let base_size = dynamics.base_size();
        let level = preset.input.stabilization.min(100);
        let steady = (level > 0).then(|| {
            (
                Resampler::new(),
                Stabilizer::new(level, preset.input.by_speed, scale),
            )
        });
        Self {
            phase: Phase::Waiting,
            scratch: Scratch::default(),
            ingest: Ingest::new(
                settings.device,
                settings.curve,
                settings.to_layer,
                response.correct_velocity,
            )
            .confirm_landing(preset.extra(LANDING) == Some(&[1][..])),
            stroke_preview: response.stroke_preview,
            hold_lift: response.hold_lift,
            steady,
            curve: Curve::new(step, curve::knot_spacing(scale)),
            dynamics,
            shaper: Shaper::new(
                preset.taper,
                response,
                preset.min_width,
                matches!(settings.device, Device::Constant(_)),
                base_size,
            ),
            flick: preset.input.flick,
            scale,
            step,
            recent: std::collections::VecDeque::new(),
            last_pressure: 0.0,
        }
    }

    /// The current contact ended at rest. Only the lift uses this
    /// flag, so no point already laid has to be drawn again.
    pub fn suppress_flick(&mut self) {
        self.flick = false;
    }

    /// The picture moved under the pen, by `by` in layer pixels: all the
    /// pipeline holds goes with it, and the stroke goes on in the space
    /// the picture is in now. What was drawn while it was seen smaller is
    /// as much wider there. Whoever took committed points moves those.
    ///
    /// So one stroke can go on through any zoom: the brush, the
    /// stabilizer and the tapers are always as large as they are for the
    /// hand, and no number ever gets large.
    pub fn carry(&mut self, by: &Carry) {
        self.ingest.carry(by);
        if let Some((resampler, stabilizer)) = &mut self.steady {
            resampler.carry(by);
            stabilizer.carry(by);
        }
        self.curve.carry(by);
        self.shaper.carry(by);
    }

    /// Takes the device's next sample.
    pub fn push(&mut self, sample: Sample) {
        self.push_since(sample, None);
    }

    /// Takes a sample from when the picture was not yet where it is now:
    /// it went by `since` after it.
    pub fn push_since(&mut self, sample: Sample, since: Option<&Carry>) {
        if self.phase == Phase::Done {
            return;
        }
        let mut events = std::mem::take(&mut self.scratch.events);
        self.ingest.push(sample, since, &mut events);
        for event in events.drain(..) {
            match event {
                Event::Contact(record) => {
                    self.phase = Phase::Drawing;
                    self.dynamics.start_at(record.time);
                    self.feed(record);
                }
                Event::Lift(record) => {
                    self.finish(record);
                    self.phase = Phase::Done;
                }
            }
        }
        // A long run without pressure can flush many contacts at once.
        // Keep only the working set for ordinary packets.
        if self.phase == Phase::Done {
            self.scratch = Scratch::default();
        } else if events.capacity() <= 64 {
            self.scratch.events = events;
        }
    }

    /// Takes several samples, as a frame hands them over. The same as
    /// pushing each in turn.
    pub fn push_all(&mut self, samples: &[Sample]) {
        for sample in samples {
            self.push(*sample);
        }
    }

    /// The points that never change again, from the stroke's start (or
    /// since [`Self::take_committed`] last took them).
    #[must_use]
    pub fn committed(&self) -> &[StrokePoint] {
        self.shaper.committed()
    }

    /// Takes the committed points away: the ones committed since the
    /// last call, in order. Whoever lays a stroke as it is drawn takes
    /// them as they come, so the pipeline of a stroke that never lifts
    /// holds only what can still change, however long the stroke is.
    /// After it [`Self::committed`] and [`Self::points`] start from the
    /// points that came since.
    pub fn take_committed(&mut self) -> Vec<StrokePoint> {
        self.shaper.take_committed()
    }

    /// How many points the pipeline holds: the committed ones not taken
    /// yet and the ones that may still change. Bounded for a stroke
    /// whose committed points are taken as they come.
    #[must_use]
    pub fn held(&self) -> usize {
        self.shaper.held()
    }

    /// The rest of the stroke as it stands now, after the committed
    /// points. Empty before the first contact and after the lift.
    #[must_use]
    pub fn tail(&self) -> Vec<StrokePoint> {
        self.tail_with_preview(false)
    }

    /// A display-only extension along the smoothed path to the pen.
    /// Continuous spray, commits and replay always use the ordinary tail.
    #[must_use]
    pub fn preview_tail(&self) -> Vec<StrokePoint> {
        self.tail_with_preview(self.stroke_preview)
    }

    fn tail_with_preview(&self, preview: bool) -> Vec<StrokePoint> {
        if self.phase != Phase::Drawing {
            return Vec::new();
        }
        let mut curve = self.curve.clone();
        let mut bases = Vec::new();
        if let Some((resampler, stabilizer)) = &self.steady {
            // The curve's newest piece, laid with the way it is going.
            let (ticks, partial) = resampler.provisional();
            let mut stabilizer = stabilizer.clone();
            for tick in ticks {
                let steady = stabilizer.push(tick);
                curve.push(steady, &mut bases);
            }
            // This is already a temporary stabilizer. Consume the partial
            // tick here instead of cloning its window a second time.
            if let Some(tick) = partial {
                curve.push(stabilizer.push(tick), &mut bases);
            } else if !preview && let Some(record) = stabilizer.peek(None) {
                curve.push(record, &mut bases);
            }
            if preview {
                Self::catch_up(&mut stabilizer, &mut curve, &mut bases);
            }
        }
        curve.finish(&mut bases);
        let points: Vec<StrokePoint> = bases.iter().map(|base| self.dynamics.eval(base)).collect();
        self.shaper.tail(&points)
    }

    /// The whole stroke as it stands now: the committed points, then the
    /// tail.
    #[must_use]
    pub fn points(&self) -> Vec<StrokePoint> {
        let mut points = self.committed().to_vec();
        points.extend(self.tail());
        points
    }

    /// `true` once the pen has lifted.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.phase == Phase::Done
    }

    /// The keys of [`StrokePoint::extra`], in order.
    #[must_use]
    pub fn extra_keys(&self) -> &[String] {
        self.dynamics.extra_keys()
    }

    /// One record of a touching pen, through the stages.
    fn feed(&mut self, record: ingest::Record) {
        self.recent.push_back((record.time, record.speed));
        while self
            .recent
            .front()
            .is_some_and(|(time, _)| record.time - time > flick::WINDOW)
        {
            self.recent.pop_front();
        }
        self.last_pressure = record.pressure;
        let bases = &mut self.scratch.bases;
        match &mut self.steady {
            Some((resampler, stabilizer)) => {
                resampler.push(record, &mut self.scratch.ticks);
                for tick in self.scratch.ticks.drain(..) {
                    self.curve.push(stabilizer.push(tick), bases);
                }
            }
            None => self.curve.push(record, bases),
        }
        for base in bases.drain(..) {
            self.shaper.push(self.dynamics.eval(&base));
        }
        if bases.capacity() > 4096 {
            *bases = Vec::new();
        }
    }

    /// Follow the stabilizer to the current contact with exactly the
    /// pressure limits a lift here would use. The preview drains only
    /// temporary copies, leaving the next packet's history intact.
    fn catch_up(
        stabilizer: &mut Stabilizer,
        curve: &mut Curve,
        bases: &mut Vec<curve::Base>,
    ) -> f32 {
        let mut cap = stabilizer
            .peek(None)
            .map_or(f32::INFINITY, |steady| steady.pressure);
        curve.settle(bases);
        for mut steady in stabilizer.drain() {
            steady.pressure = steady.pressure.min(cap);
            cap = steady.pressure;
            curve.push(steady, bases);
        }
        cap
    }

    /// The lift at `up`: the last records, the stabilizer drained, the
    /// curve finished, everything committed.
    fn finish(&mut self, up: ingest::Record) {
        let mut bases = std::mem::take(&mut self.scratch.bases);
        // A flick: how fast the pen left, if fast enough.
        let flick = self
            .flick
            .then(|| flick::speed(&self.recent, up.time, self.scale))
            .flatten();
        // The lift can coincide with the last contact but still land
        // between curve samples. A synthetic zero there can lay a tiny
        // dab with a different split of the two pigments. Keep real
        // pressure changes, including a pen easing off before it leaves.
        let keep_pressure = self.hold_lift || flick.is_some();
        match &mut self.steady {
            Some((resampler, stabilizer)) => {
                // The last contact as a tick of its own, then the drain
                // to it. Nothing after the brush's place at the last
                // contact presses harder than the brush did there.
                let mut ticks = std::mem::take(&mut self.scratch.ticks);
                resampler.flush(&mut ticks);
                ticks.extend(resampler.partial());
                for tick in ticks {
                    let steady = stabilizer.push(tick);
                    self.curve.push(steady, &mut bases);
                }
                let cap = Self::catch_up(stabilizer, &mut self.curve, &mut bases);
                // Then the lift itself, where the drain ended: the ramp
                // to its pressure (a flick runs out from the line's own
                // width instead).
                let mut up = up;
                up.pressure = if keep_pressure && cap.is_finite() {
                    cap
                } else {
                    up.pressure.min(cap)
                };
                if let Some(end) = stabilizer.peek(None) {
                    up.pos = end.pos;
                }
                self.curve.push(up, &mut bases);
            }
            None => {
                // The last contact stays on the curve; the ramp runs from
                // it to the lift (a flick runs out from the line's own
                // width instead).
                self.curve.settle(&mut bases);
                let mut up = up;
                if keep_pressure {
                    up.pressure = self.last_pressure;
                }
                self.curve.push(up, &mut bases);
            }
        }
        self.curve.finish(&mut bases);
        let mut points: Vec<StrokePoint> =
            bases.iter().map(|base| self.dynamics.eval(base)).collect();
        let mut reach = 0.0;
        if let Some(speed) = flick {
            let size = self.dynamics.base_size();
            let narrowing = if self.shaper.ends_tapered() {
                flick::Narrowing::Taper
            } else {
                flick::Narrowing::Own
            };
            reach = flick::run_out(
                &mut points,
                self.shaper.last(),
                speed,
                size,
                self.step,
                narrowing,
            );
        }
        self.shaper.finish(&points, reach);
    }
}

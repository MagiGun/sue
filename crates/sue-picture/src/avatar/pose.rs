//! Parameter samples and expressions. A pose never depends on wall-clock time.
use super::Channel;

/// Parameter values ordered like [`Channel::ALL`].
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Pose([f32; Channel::ALL.len()]);

impl Pose {
    /// Value in the units of the channel.
    #[must_use]
    pub fn get(&self, channel: Channel) -> f32 {
        self.0[channel as usize]
    }
    /// Set one parameter, keeping the whole pose in the model's supported range.
    pub fn set(&mut self, channel: Channel, value: f32) {
        self.0[channel as usize] = channel.bound(value);
    }
    /// Return a copy with one parameter adjusted.
    #[must_use]
    pub fn with(mut self, channel: Channel, value: f32) -> Self {
        self.set(channel, value);
        self
    }
    /// A simple performance preview. The playhead can be moved in either direction.
    #[must_use]
    pub fn performed(self, seconds: f32, follow: Option<[f32; 2]>, talk: f32) -> Self {
        use Channel::*;
        let t = if seconds.is_finite() {
            seconds.rem_euclid(60.)
        } else {
            0.
        };
        let mut value = self;
        let swing = |t: f32| (t * std::f32::consts::TAU / 6.).sin();
        if let Some([x, y]) = follow {
            value.set(HeadYaw, self.get(HeadYaw) + x * 24.);
            value.set(HeadPitch, self.get(HeadPitch) + y * 18.);
            value.set(GazeX, self.get(GazeX) + x * 1.25);
            value.set(GazeY, self.get(GazeY) + y * 1.25);
            value.set(BodyLean, self.get(BodyLean) + x * 0.45);
        } else {
            value.set(HeadYaw, self.get(HeadYaw) + 17. * swing(t));
            value.set(HeadPitch, self.get(HeadPitch) + 5. * swing(t * 2.));
            value.set(GazeX, self.get(GazeX) + 0.7 * swing(t + 0.32));
            value.set(GazeY, self.get(GazeY) + 0.28 * swing(t * 2. + 0.2));
            value.set(BodyLean, self.get(BodyLean) + 0.22 * swing(t - 0.4));
        }
        value.set(HeadRoll, self.get(HeadRoll) + 5. * swing(t - 0.6));
        value.set(Hair, self.get(Hair) + 0.55 * swing(t - 1.8));
        value.set(Accessory, self.get(Accessory) + 0.66 * swing(t - 1.32));
        value.set(Breath, self.get(Breath) + 0.5 - 0.5 * swing(t * 2. + 1.5));
        let blink = |time: f32| (1.0 - ((t.rem_euclid(6.) - time) / 0.14).abs()).clamp(0., 1.);
        let blink = blink(1.34).max(blink(4.72)).sqrt();
        for lid in [BlinkL, BlinkR] {
            value.set(lid, self.get(lid).max(blink));
        }
        value.set(MouthOpen, self.get(MouthOpen).max(talk));
        value
    }

    /// Starting poses for trying or keying the character.
    #[must_use]
    pub fn expression(kind: Expression) -> Self {
        use Channel::*;
        let v = Self::default();
        match kind {
            Expression::Neutral => v,
            Expression::Smile => v
                .with(Smile, 1.)
                .with(BrowL, 0.35)
                .with(BrowR, 0.35)
                .with(BlinkL, 0.2)
                .with(BlinkR, 0.2),
            Expression::Wink => v
                .with(Smile, 1.)
                .with(BlinkL, 1.)
                .with(BrowR, 0.35)
                .with(HeadRoll, -8.)
                .with(Accessory, 0.35),
            Expression::Surprise => v
                .with(MouthOpen, 0.9)
                .with(BrowL, 0.95)
                .with(BrowR, 0.95)
                .with(HeadPitch, -5.),
            Expression::Sleepy => v
                .with(BlinkL, 0.62)
                .with(BlinkR, 0.62)
                .with(HeadPitch, 8.)
                .with(BrowR, -0.42)
                .with(BrowL, -0.42),
            Expression::Puzzled => v
                .with(BrowR, -0.3)
                .with(BrowL, 0.7)
                .with(HeadRoll, 12.)
                .with(GazeX, 0.6)
                .with(GazeY, -0.3),
        }
    }
}
/// Quick previews which can be refined or saved as expressions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expression {
    /// Resting face.
    Neutral,
    /// Friendly smile.
    Smile,
    /// Smile with one eye closed.
    Wink,
    /// Lift the eyebrows.
    Surprise,
    /// Half-closed eyes.
    Sleepy,
    /// A questioning tilt.
    Puzzled,
}
impl Expression {
    /// Built-in expressions in display order.
    pub const ALL: [Self; 6] = [
        Self::Neutral,
        Self::Smile,
        Self::Wink,
        Self::Surprise,
        Self::Sleepy,
        Self::Puzzled,
    ];
    /// Stable name in scripts.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Smile => "smile",
            Self::Wink => "wink",
            Self::Surprise => "surprise",
            Self::Sleepy => "sleepy",
            Self::Puzzled => "puzzled",
        }
    }
    /// Localized expression name.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Neutral => tr!("avatar-neutral"),
            Self::Smile => tr!("avatar-channel-smile"),
            Self::Wink => tr!("avatar-wink"),
            Self::Surprise => tr!("avatar-surprise"),
            Self::Sleepy => tr!("avatar-sleepy"),
            Self::Puzzled => tr!("avatar-puzzled"),
        }
    }
}

//! Stable keys for native rig bindings, the tool palette and agent calls.

/// Independent axes of the performance. Zero is the neutral value on every axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Channel {
    /// Turn.
    HeadYaw,
    /// Nod.
    HeadPitch,
    /// Tilt.
    HeadRoll,
    /// Eyes left and right.
    GazeX,
    /// Eyes up and down.
    GazeY,
    /// Blink left.
    BlinkL,
    /// Blink right.
    BlinkR,
    /// Left eyebrow.
    BrowL,
    /// Right eyebrow.
    BrowR,
    /// Smile.
    Smile,
    /// Mouth open.
    MouthOpen,
    /// Lean.
    BodyLean,
    /// Breathing.
    Breath,
    /// Hair sway.
    Hair,
    /// Accessories.
    Accessory,
}
impl Channel {
    /// In display order.
    pub const ALL: [Self; 15] = [
        Self::HeadYaw,
        Self::HeadPitch,
        Self::HeadRoll,
        Self::GazeX,
        Self::GazeY,
        Self::BlinkL,
        Self::BlinkR,
        Self::BrowL,
        Self::BrowR,
        Self::Smile,
        Self::MouthOpen,
        Self::BodyLean,
        Self::Breath,
        Self::Hair,
        Self::Accessory,
    ];
    /// The language-independent name used by saved setups and agents.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::HeadYaw => "head_yaw",
            Self::HeadPitch => "head_pitch",
            Self::HeadRoll => "head_roll",
            Self::GazeX => "gaze_x",
            Self::GazeY => "gaze_y",
            Self::BlinkL => "blink_l",
            Self::BlinkR => "blink_r",
            Self::BrowL => "brow_l",
            Self::BrowR => "brow_r",
            Self::Smile => "smile",
            Self::MouthOpen => "mouth_open",
            Self::BodyLean => "body_lean",
            Self::Breath => "breath",
            Self::Hair => "hair",
            Self::Accessory => "accessory",
        }
    }
    /// Find a saved name.
    #[must_use]
    pub fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == key)
    }
    /// The local name used in the controls.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::HeadYaw => tr!("avatar-channel-head-yaw"),
            Self::HeadPitch => tr!("avatar-channel-head-pitch"),
            Self::HeadRoll => tr!("avatar-channel-head-roll"),
            Self::GazeX => tr!("avatar-channel-gaze-x"),
            Self::GazeY => tr!("avatar-channel-gaze-y"),
            Self::BlinkL => tr!("avatar-channel-blink-l"),
            Self::BlinkR => tr!("avatar-channel-blink-r"),
            Self::BrowL => tr!("avatar-channel-brow-l"),
            Self::BrowR => tr!("avatar-channel-brow-r"),
            Self::Smile => tr!("avatar-channel-smile"),
            Self::MouthOpen => tr!("avatar-channel-mouth-open"),
            Self::BodyLean => tr!("avatar-channel-body-lean"),
            Self::Breath => tr!("avatar-channel-breath"),
            Self::Hair => tr!("avatar-channel-hair"),
            Self::Accessory => tr!("avatar-channel-accessory"),
        }
    }
    /// The standard axis points in ascending order.
    #[must_use]
    pub fn axis(self) -> &'static [f32] {
        match self {
            Self::HeadYaw | Self::HeadPitch | Self::HeadRoll => &[-30.0, -15.0, 0.0, 15.0, 30.0],
            Self::GazeX
            | Self::GazeY
            | Self::BrowL
            | Self::BrowR
            | Self::BodyLean
            | Self::Hair
            | Self::Accessory => &[-1.0, 0.0, 1.0],
            // Neighboring stops exchange ink in one slider tick. Long
            // crossfades superimpose two sets of lashes, lips and teeth.
            Self::BlinkL | Self::BlinkR => &[0.0, 0.76, 0.77, 1.0],
            Self::Smile => &[0.0, 0.49, 0.50, 1.0],
            Self::MouthOpen => &[0.0, 0.18, 0.19, 0.68, 1.0],
            Self::Breath => &[0.0, 1.0],
        }
    }
    /// Clamp a performance value to this parameter.
    #[must_use]
    pub fn bound(self, value: f32) -> f32 {
        let axis = self.axis();
        if value.is_finite() {
            value.clamp(axis[0], axis[axis.len() - 1])
        } else {
            0.
        }
    }
    /// Name for interoperability with other rigging programs.
    #[must_use]
    pub fn export_name(self) -> &'static str {
        match self {
            Self::HeadYaw => "Head yaw",
            Self::HeadPitch => "Head pitch",
            Self::HeadRoll => "Head roll",
            Self::GazeX => "Eye X",
            Self::GazeY => "Eye Y",
            Self::BlinkL => "Blink L",
            Self::BlinkR => "Blink R",
            Self::BrowL => "Left eyebrow",
            Self::BrowR => "Right eyebrow",
            Self::Smile => "Smile",
            Self::MouthOpen => "Mouth open",
            Self::BodyLean => "Lean",
            Self::Breath => "Breathing",
            Self::Hair => "Hair sway",
            Self::Accessory => "Accessories",
        }
    }
}
/// The role a drawing plays. Left and right refer to the sides of the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Role {
    /// Exclude.
    Ignore,
    /// Fixed.
    Static,
    /// Back hair.
    BackHair,
    /// Body and shoulders.
    Body,
    /// Neck.
    Neck,
    /// Chest.
    Chest,
    /// Ribbon.
    Ribbon,
    /// Left ear.
    EarL,
    /// Right ear.
    EarR,
    /// Face.
    Face,
    /// Cheeks.
    Cheeks,
    /// Nose.
    Nose,
    /// Left eye.
    EyeL,
    /// Right eye.
    EyeR,
    /// Left iris.
    IrisL,
    /// Right iris.
    IrisR,
    /// Left lashes.
    LashesL,
    /// Right lashes.
    LashesR,
    /// Left eye closed.
    BlinkL,
    /// Right eye closed.
    BlinkR,
    /// Left eyebrow.
    BrowL,
    /// Right eyebrow.
    BrowR,
    /// Mouth closed.
    MouthClosed,
    /// Mouth open.
    MouthOpen,
    /// Smiling mouth.
    MouthSmile,
    /// Left side hair.
    SideHairL,
    /// Right side hair.
    SideHairR,
    /// Left earring.
    EarringL,
    /// Right earring.
    EarringR,
    /// Bangs.
    Bangs,
    /// Hat.
    Hat,
    /// Badge.
    Badge,
    /// Move with head.
    Head,
}
impl Role {
    /// In display order.
    pub const ALL: [Self; 33] = [
        Self::Ignore,
        Self::Static,
        Self::BackHair,
        Self::Body,
        Self::Neck,
        Self::Chest,
        Self::Ribbon,
        Self::EarL,
        Self::EarR,
        Self::Face,
        Self::Cheeks,
        Self::Nose,
        Self::EyeL,
        Self::EyeR,
        Self::IrisL,
        Self::IrisR,
        Self::LashesL,
        Self::LashesR,
        Self::BlinkL,
        Self::BlinkR,
        Self::BrowL,
        Self::BrowR,
        Self::MouthClosed,
        Self::MouthOpen,
        Self::MouthSmile,
        Self::SideHairL,
        Self::SideHairR,
        Self::EarringL,
        Self::EarringR,
        Self::Bangs,
        Self::Hat,
        Self::Badge,
        Self::Head,
    ];
    /// The language-independent name used by saved setups and agents.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Ignore => "ignore",
            Self::Static => "static",
            Self::BackHair => "back_hair",
            Self::Body => "body",
            Self::Neck => "neck",
            Self::Chest => "chest",
            Self::Ribbon => "ribbon",
            Self::EarL => "ear_l",
            Self::EarR => "ear_r",
            Self::Face => "face",
            Self::Cheeks => "cheeks",
            Self::Nose => "nose",
            Self::EyeL => "eye_l",
            Self::EyeR => "eye_r",
            Self::IrisL => "iris_l",
            Self::IrisR => "iris_r",
            Self::LashesL => "lashes_l",
            Self::LashesR => "lashes_r",
            Self::BlinkL => "blink_l",
            Self::BlinkR => "blink_r",
            Self::BrowL => "brow_l",
            Self::BrowR => "brow_r",
            Self::MouthClosed => "mouth_closed",
            Self::MouthOpen => "mouth_open",
            Self::MouthSmile => "mouth_smile",
            Self::SideHairL => "side_hair_l",
            Self::SideHairR => "side_hair_r",
            Self::EarringL => "earring_l",
            Self::EarringR => "earring_r",
            Self::Bangs => "bangs",
            Self::Hat => "hat",
            Self::Badge => "badge",
            Self::Head => "head",
        }
    }
    /// Find a saved name.
    #[must_use]
    pub fn named(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == key)
    }
    /// The local name used in the controls.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Ignore => tr!("avatar-part-ignore"),
            Self::Static => tr!("avatar-part-static"),
            Self::BackHair => tr!("avatar-part-back-hair"),
            Self::Body => tr!("avatar-part-body"),
            Self::Neck => tr!("avatar-part-neck"),
            Self::Chest => tr!("avatar-part-chest"),
            Self::Ribbon => tr!("avatar-part-ribbon"),
            Self::EarL => tr!("avatar-part-ear-l"),
            Self::EarR => tr!("avatar-part-ear-r"),
            Self::Face => tr!("avatar-part-face"),
            Self::Cheeks => tr!("avatar-part-cheeks"),
            Self::Nose => tr!("avatar-part-nose"),
            Self::EyeL => tr!("avatar-part-eye-l"),
            Self::EyeR => tr!("avatar-part-eye-r"),
            Self::IrisL => tr!("avatar-part-iris-l"),
            Self::IrisR => tr!("avatar-part-iris-r"),
            Self::LashesL => tr!("avatar-part-lashes-l"),
            Self::LashesR => tr!("avatar-part-lashes-r"),
            Self::BlinkL => tr!("avatar-part-blink-l"),
            Self::BlinkR => tr!("avatar-part-blink-r"),
            Self::BrowL => tr!("avatar-part-brow-l"),
            Self::BrowR => tr!("avatar-part-brow-r"),
            Self::MouthClosed => tr!("avatar-part-mouth-closed"),
            Self::MouthOpen => tr!("avatar-part-mouth-open"),
            Self::MouthSmile => tr!("avatar-part-mouth-smile"),
            Self::SideHairL => tr!("avatar-part-side-hair-l"),
            Self::SideHairR => tr!("avatar-part-side-hair-r"),
            Self::EarringL => tr!("avatar-part-earring-l"),
            Self::EarringR => tr!("avatar-part-earring-r"),
            Self::Bangs => tr!("avatar-part-bangs"),
            Self::Hat => tr!("avatar-part-hat"),
            Self::Badge => tr!("avatar-part-badge"),
            Self::Head => tr!("avatar-part-head"),
        }
    }
    /// Suggested painting order. Keep the artist's order within each group.
    #[must_use]
    pub fn order(self) -> u8 {
        match self {
            Self::Ignore => 0,
            Self::Static => 1,
            Self::BackHair => 10,
            Self::Body => 30,
            Self::Neck => 20,
            Self::Chest => 32,
            Self::Ribbon => 33,
            Self::EarL | Self::EarR => 35,
            Self::Face => 40,
            Self::Cheeks => 46,
            Self::Nose => 47,
            Self::EyeL | Self::EyeR => 50,
            Self::IrisL | Self::IrisR => 51,
            Self::LashesL | Self::LashesR => 52,
            Self::BlinkL | Self::BlinkR => 53,
            Self::BrowL | Self::BrowR => 54,
            Self::MouthClosed => 55,
            Self::MouthOpen => 56,
            Self::MouthSmile => 57,
            Self::SideHairL | Self::SideHairR => 62,
            Self::EarringL | Self::EarringR => 64,
            Self::Bangs => 70,
            Self::Hat => 72,
            Self::Badge => 75,
            Self::Head => 58,
        }
    }
}

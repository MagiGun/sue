//! Independent export targets. External players keep the neutral control
//! defaults. Still images use the exact pose the artist is inspecting.
use super::{Channel, Pose, Rig, Studio, cubism, inp, mini, stream};

/// Ways to use a rig outside Sue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Format {
    /// Editable Inochi2D puppet with Session tracking mappings.
    #[default]
    Inochi,
    /// Transparent, self-contained browser source.
    Browser,
    /// A folder of transparent animation frames for VTube Studio.
    Item,
    /// Native veadotube mini avatar.
    Mini,
    /// PNGTuber Plus sprite file.
    Plus,
    /// PNGTube Remix project.
    Remix,
    /// PNGtuber standing, talking and blinking drawings packaged together.
    States,
    /// Source drawing for rigging and exporting a model in Cubism Editor.
    Cubism,
    /// A transparent still.
    Png,
}

impl Format {
    /// Available outputs in menu order.
    pub const ALL: [Self; 9] = [
        Self::Inochi,
        Self::Browser,
        Self::Item,
        Self::Mini,
        Self::Plus,
        Self::Remix,
        Self::States,
        Self::Cubism,
        Self::Png,
    ];
    /// Stable scripting key and suggested file extension.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Inochi => "inp",
            Self::Browser => "html",
            Self::Item => "item.zip",
            Self::Mini => "veado",
            Self::Plus => "save",
            Self::Remix => "pngRemix",
            Self::States => "zip",
            Self::Cubism => "psd",
            Self::Png => "png",
        }
    }
    /// Recognize the file type without relying on the translated name.
    #[must_use]
    pub fn named(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| {
            format
                .extension()
                .eq_ignore_ascii_case(value.trim_start_matches('.'))
        })
    }
    /// Name shown in the export selector.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Inochi => tr!("avatar-export-inochi"),
            Self::Browser => tr!("avatar-export-browser"),
            Self::Item => tr!("avatar-export-item"),
            Self::Mini => tr!("avatar-export-mini"),
            Self::Plus => tr!("avatar-export-plus"),
            Self::Remix => tr!("avatar-export-remix"),
            Self::States => tr!("avatar-export-states"),
            Self::Cubism => tr!("avatar-export-cubism"),
            Self::Png => tr!("avatar-export-png"),
        }
    }
    /// What to do with this file.
    #[must_use]
    pub fn help(self) -> String {
        match self {
            Self::Inochi => tr!("avatar-help-inochi"),
            Self::Browser => tr!("avatar-help-browser"),
            Self::Item => tr!("avatar-help-item"),
            Self::Mini => tr!("avatar-help-mini"),
            Self::Plus => tr!("avatar-help-plus"),
            Self::Remix => tr!("avatar-help-remix"),
            Self::States => tr!("avatar-help-states"),
            Self::Cubism => tr!("avatar-help-cubism"),
            Self::Png => tr!("avatar-help-png"),
        }
    }
    /// Whether the output can be resized during export.
    #[must_use]
    pub fn raster(self) -> bool {
        matches!(
            self,
            Self::Mini | Self::Plus | Self::Remix | Self::States | Self::Item | Self::Png
        )
    }
}

/// The four aligned images for a voice-driven PNGtuber.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Silent.
    Idle,
    /// Speaking.
    Talk,
    /// Silent with the eyes closed.
    Blink,
    /// Speaking with the eyes closed.
    TalkBlink,
}

impl State {
    /// Order used by veadotube mini.
    pub const ALL: [Self; 4] = [Self::Idle, Self::Talk, Self::Blink, Self::TalkBlink];
    /// Filename inside the portable PNG archive.
    #[must_use]
    pub fn filename(self) -> &'static str {
        match self {
            Self::Idle => "01-idle.png",
            Self::Talk => "02-talking.png",
            Self::Blink => "03-blinking.png",
            Self::TalkBlink => "04-talking-blinking.png",
        }
    }
    /// Use the current expression, including winks, as the base pose.
    #[must_use]
    pub fn pose(self, mut source: Pose) -> Pose {
        if matches!(self, Self::Blink | Self::TalkBlink) {
            source.set(Channel::BlinkL, 1.);
            source.set(Channel::BlinkR, 1.);
        }
        source.set(
            Channel::MouthOpen,
            if matches!(self, Self::Talk | Self::TalkBlink) {
                1.
            } else {
                0.
            },
        );
        source
    }
}

impl Studio {
    /// Effective output dimensions. A zero edge selects the application default.
    /// For Mini, expressions counts saved states beyond the current pose.
    #[must_use]
    pub fn output_size(&self, format: Format, edge: u32, expressions: usize) -> [u32; 2] {
        let limit = if edge == 0 { u32::MAX } else { edge };
        match format {
            Format::Mini => self.mini_size(limit, expressions.saturating_add(1)),
            Format::Plus => self.fitted(if edge == 0 { 648 } else { limit.min(2048) }),
            Format::Remix => self.fitted(limit.min(2048)),
            Format::States => self.fitted(limit.min(4096)),
            Format::Png => self.fitted(limit),
            Format::Item => self.fitted(if edge == 0 {
                super::Item::DEFAULT_EDGE
            } else {
                limit.min(super::Item::MAX_EDGE)
            }),
            _ => self.size(),
        }
    }

    /// Encode a player file. For Mini and PNG states, the displayed pose
    /// controls the initial expression. Include saved expressions for extra
    /// Mini states if requested. Browser exports carry the full expression list.
    /// A zero edge uses the original dimensions where the target supports them.
    ///
    /// # Errors
    /// Player constraints or invalid data prevented writing a complete file.
    pub fn export(
        &mut self,
        rig: &Rig,
        format: Format,
        edge: u32,
        include_expressions: bool,
    ) -> Result<Vec<u8>, String> {
        let size = self.output_size(
            format,
            edge,
            if include_expressions {
                rig.expressions.len()
            } else {
                0
            },
        );
        match format {
            Format::Inochi => inp::with_performance(self, rig),
            Format::Browser => {
                stream::encode_with_take(self.encoded()?, &rig.expressions, &rig.take)
            }
            Format::Item => super::Item::new(self, rig, edge).encode(self, |_| true),
            Format::Cubism => cubism::encode(self.encoded()?),
            Format::Png => self.png(rig.pose, size),
            Format::Plus | Format::Remix => {
                let mut pixels = Vec::new();
                for state in State::ALL {
                    pixels.push(self.render(state.pose(rig.pose), size)?);
                }
                let images = std::array::from_fn(|i| pixels[i].as_slice());
                if format == Format::Plus {
                    super::pngtuber::plus(&self.puppet.name, size, images)
                } else {
                    super::pngtuber::remix(&self.puppet.name, size, images)
                }
            }
            Format::States => {
                let mut zip = sue_io::zip::ZipWriter::new();
                for state in State::ALL {
                    zip.add(
                        state.filename(),
                        &self.png(state.pose(rig.pose), size)?,
                        true,
                    );
                }
                Ok(zip.finish())
            }
            Format::Mini => {
                let extra = if include_expressions {
                    &rig.expressions[..]
                } else {
                    &[]
                };
                if extra.len() > 15 {
                    return Err(tr!("avatar-mini-count"));
                }
                let mut images = Vec::new();
                let name = tr!("avatar-current-pose");
                for (_, pose) in
                    std::iter::once((&name, rig.pose)).chain(extra.iter().map(|(n, p)| (n, *p)))
                {
                    let mut state = Vec::new();
                    for option in State::ALL {
                        state.push(self.render(option.pose(pose), size)?);
                    }
                    images.push(state);
                }
                let states: Vec<_> = images
                    .iter()
                    .enumerate()
                    .map(|(i, frame)| mini::State {
                        name: if i == 0 { &name } else { &extra[i - 1].0 },
                        images: std::array::from_fn(|j| frame[j].as_slice()),
                    })
                    .collect();
                mini::encode(size, &states)
            }
        }
    }
    /// Output size for veadotube mini, keeping the image set within the
    /// aggregate decoding budget. The first state counts toward the total.
    #[must_use]
    pub fn mini_size(&self, edge: u32, count: usize) -> [u32; 2] {
        let count = count.clamp(1, 16) as u64;
        let max = if edge == 0 { 2048 } else { edge.min(2048) };
        let mut lo = 1;
        let mut hi = max;
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let [w, h] = self.fitted(mid);
            if u64::from(w) * u64::from(h) * count > 16 * 1024 * 1024 {
                hi = mid - 1;
            } else {
                lo = mid;
            }
        }
        self.fitted(lo)
    }
    pub(super) fn png(&self, pose: Pose, size: [u32; 2]) -> Result<Vec<u8>, String> {
        let rgba = self.render(pose, size)?;
        sue_io::encode_png_rgba(size[0], size[1], &rgba)
    }
}

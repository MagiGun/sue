//! Aseprite files (`.aseprite`, `.ase`): pixel art with layers, frames
//! and tags.
//!
//! Written from the public description of the format, the page
//! "Aseprite File Format (.ase/.aseprite) Specifications"
//! (`ase-file-specs`) that the Aseprite project publishes for other
//! programs, and from nothing else. What that page leaves open is decided
//! here and said where it is decided.
//!
//! [`read`] gives an [`Ase`]: every drawing as straight RGBA whatever the
//! file's color depth, tiles laid out as pixels, linked cels as the same
//! [`Drawing`] again. What a file holds beyond that is named in
//! [`Lost`], so a studio can say it. [`Ase::write`] makes a file of it.
//! Sue Paint opens these files through `sue-picture`'s `ase_io`; the
//! [`FormatRegistry`](sue_core::FormatRegistry) shows the first frame
//! ([`Ase::still`]).
//!
//! Two other formats use the extension `.ase`: Adobe's swatches (they
//! start with `ASEF`, see [`crate::palettes`]) and a text format for 3D
//! scenes. An Aseprite file is told by the mark after its length
//! ([`sniff`]).

mod read;
mod still;
#[doc(hidden)]
pub mod testkit;
#[cfg(test)]
mod tests;
mod write;

use std::sync::Arc;

use sue_model::BlendMode;

pub use read::read;

/// The mark of a file, after its length.
const MAGIC: u16 = 0xA5E0;
/// The mark of each frame, after its length.
const FRAME_MAGIC: u16 = 0xF1FA;
/// The length of the header.
const HEADER: usize = 128;
/// The length of a frame's header.
const FRAME_HEADER: usize = 16;
/// The most pixels' bytes one file may unpack to. Sizes are checked
/// against it before memory is taken.
const MOST_BYTES: usize = 1 << 30;
/// How long a frame shows when the file gives no time at all.
const PLAIN_MS: u16 = 100;

mod chunk {
    //! The chunks Sue reads or writes, by number.
    pub const OLD_PALETTE: u16 = 0x0004;
    pub const OLDER_PALETTE: u16 = 0x0011;
    pub const LAYER: u16 = 0x2004;
    pub const CEL: u16 = 0x2005;
    pub const CEL_EXTRA: u16 = 0x2006;
    pub const PROFILE: u16 = 0x2007;
    pub const EXTERNAL: u16 = 0x2008;
    pub const MASK: u16 = 0x2016;
    pub const TAGS: u16 = 0x2018;
    pub const PALETTE: u16 = 0x2019;
    pub const USER_DATA: u16 = 0x2020;
    pub const SLICE: u16 = 0x2022;
    pub const TILESET: u16 = 0x2023;
}

/// Whether `head` starts an Aseprite file.
#[must_use]
pub fn sniff(head: &[u8]) -> bool {
    head.get(4..6) == Some(&MAGIC.to_le_bytes())
        && head
            .get(12..14)
            .is_some_and(|depth| matches!(depth, [8 | 16 | 32, 0]))
}

/// How a file keeps its colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Red, green, blue and alpha.
    #[default]
    Rgba,
    /// A gray and alpha.
    Gray,
    /// A place in the palette.
    Indexed,
}

impl Mode {
    fn bits(self) -> u16 {
        match self {
            Self::Rgba => 32,
            Self::Gray => 16,
            Self::Indexed => 8,
        }
    }

    fn bytes(self) -> usize {
        usize::from(self.bits() / 8)
    }
}

/// A color of the palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Swatch {
    /// The color, straight alpha.
    pub rgba: [u8; 4],
    /// Its name (empty for none).
    pub name: String,
}

/// What people can write beside a layer, a cel or a tag.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// Its text.
    pub text: String,
    /// Its color, shown on the timeline.
    pub color: Option<[u8; 4]>,
}

impl Note {
    fn is_empty(&self) -> bool {
        self.text.is_empty() && self.color.is_none()
    }
}

/// A layer or a group, in the order of the file: bottom first, a group
/// right before what is in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layer {
    /// Its name.
    pub name: String,
    /// A group of the layers after it that are deeper than it.
    pub group: bool,
    /// How many groups it is in.
    pub depth: u16,
    /// It shows.
    pub visible: bool,
    /// It can be drawn on.
    pub editable: bool,
    /// It cannot be moved.
    pub still: bool,
    /// The background: it fills the canvas and has no clear pixels.
    pub background: bool,
    /// New cels of it are linked ones.
    pub linked: bool,
    /// The group is open in the list.
    pub open: bool,
    /// A picture to draw after, not part of the work.
    pub reference: bool,
    /// How it mixes with what is below ([`BlendMode::Through`] for a
    /// group that does nothing of its own).
    pub blend: BlendMode,
    /// 0 to 255.
    pub opacity: u8,
    /// What is written beside it.
    pub note: Note,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            name: String::new(),
            group: false,
            depth: 0,
            visible: true,
            editable: true,
            still: false,
            background: false,
            linked: false,
            open: true,
            reference: false,
            blend: BlendMode::Normal,
            opacity: 255,
            note: Note::default(),
        }
    }
}

/// Pixels that one or more cels show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawing {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Straight RGBA, `width * height * 4` bytes.
    pub rgba: Arc<[u8]>,
}

/// What a layer shows in a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cel {
    /// The layer, by its place in [`Ase::layers`].
    pub layer: usize,
    /// The drawing, by its place in [`Ase::drawings`]. Linked cels name
    /// the same one.
    pub drawing: usize,
    /// Where the drawing's top left corner sits.
    pub at: [i32; 2],
    /// 0 to 255.
    pub opacity: u8,
    /// What is written beside it.
    pub note: Note,
}

/// A frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// How long it shows, in 1/1000 s.
    pub ms: u16,
    /// What it shows.
    pub cels: Vec<Cel>,
}

/// Which way a tag's frames play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Play {
    /// First to last.
    #[default]
    Forward,
    /// Last to first.
    Reverse,
    /// There and back.
    PingPong,
    /// Back and there.
    PingPongReverse,
}

impl Play {
    /// Every way, in the order of their numbers in a file.
    pub const ALL: [Self; 4] = [
        Self::Forward,
        Self::Reverse,
        Self::PingPong,
        Self::PingPongReverse,
    ];

    /// The name sprite sheets and Sue's own files use.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Reverse => "reverse",
            Self::PingPong => "pingpong",
            Self::PingPongReverse => "pingpong_reverse",
        }
    }

    /// The way of a [`Self::name`]; forward for one it does not know.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|way| way.name() == name)
            .unwrap_or_default()
    }
}

/// A named run of frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// Its name.
    pub name: String,
    /// Its first frame.
    pub from: u16,
    /// Its last frame.
    pub to: u16,
    /// Which way it plays.
    pub play: Play,
    /// How often it plays (0: on and on).
    pub repeat: u16,
    /// Its color, and the text written beside it.
    pub note: Note,
}

/// What a file holds that an [`Ase`] does not, or not as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Lost {
    /// Tile layers, which became pixels.
    pub tiles: bool,
    /// Tiles kept in another file, which are missing.
    pub tiles_elsewhere: bool,
    /// Cels drawn in another order than their layers.
    pub order: bool,
    /// Cels placed or scaled by less than a pixel (reference layers).
    pub scaled: bool,
    /// A palette that changes along the frames. The colors are right, the
    /// palette is the first one.
    pub palettes: bool,
    /// Properties that extensions keep.
    pub properties: bool,
    /// Pixels that are not square.
    pub wide_pixels: bool,
    /// A color profile Sue does not convert.
    pub profile: bool,
    /// An old saved selection.
    pub mask: bool,
}

/// An Aseprite file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ase {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How it keeps its colors.
    pub mode: Mode,
    /// The place in the palette that is clear (indexed files).
    pub clear: u8,
    /// The grid: where it starts, and the size of its cells.
    pub grid: [i32; 4],
    /// The palette.
    pub palette: Vec<Swatch>,
    /// The layers, bottom first.
    pub layers: Vec<Layer>,
    /// The frames.
    pub frames: Vec<Frame>,
    /// The pixels the cels show.
    pub drawings: Vec<Drawing>,
    /// The tags.
    pub tags: Vec<Tag>,
    /// The slices and what is written beside them, as the file had them:
    /// Sue has nothing like them and writes them back.
    pub slices: Vec<u8>,
    /// What else the file had.
    pub lost: Lost,
}

impl Ase {
    /// Adds pixels for cels to show.
    pub fn add(&mut self, width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> usize {
        self.drawings.push(Drawing {
            width,
            height,
            rgba: rgba.into(),
        });
        self.drawings.len() - 1
    }

    /// Whether every pixel is a color of the palette or clear, so that the
    /// file can keep places in the palette. A half transparent pixel fits
    /// only a color of the palette that is so too.
    #[must_use]
    pub fn fits_palette(&self) -> bool {
        let places = write::Places::new(self);
        self.palette.len() <= 256
            && self
                .drawings
                .iter()
                .all(|drawing| places.fit(&drawing.rgba))
    }
}

/// A mode's number in a file. `None` for a mode the format lacks.
fn blend_number(mode: BlendMode) -> Option<u16> {
    Some(match mode {
        BlendMode::Normal | BlendMode::Through => 0,
        BlendMode::Multiply => 1,
        BlendMode::Screen => 2,
        BlendMode::Overlay => 3,
        BlendMode::Darken => 4,
        BlendMode::Lighten => 5,
        BlendMode::ColorDodge => 6,
        BlendMode::ColorBurn => 7,
        BlendMode::HardLight => 8,
        BlendMode::SoftLight => 9,
        BlendMode::Difference => 10,
        BlendMode::Exclusion => 11,
        BlendMode::Hue => 12,
        BlendMode::Saturation => 13,
        BlendMode::Color => 14,
        BlendMode::Luminosity => 15,
        BlendMode::Add => 16,
        BlendMode::Subtract => 17,
        BlendMode::Divide => 18,
        _ => return None,
    })
}

/// Whether the format has the blend mode `mode`.
#[must_use]
pub fn has_blend(mode: BlendMode) -> bool {
    blend_number(mode).is_some()
}

/// The mode of a number (Normal for one the format does not know).
fn blend_of(number: u16) -> BlendMode {
    BlendMode::ALL
        .into_iter()
        .find(|mode| blend_number(*mode) == Some(number))
        .unwrap_or_default()
}

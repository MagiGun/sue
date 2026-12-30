//! Clip Studio Paint files: opened as a canvas, and exported from one.
//!
//! Sue Paint keeps a picture in a Sue project (`.sue`); a `.clip` is a
//! conversion both ways, through the neutral [`ClipDocument`] of
//! `sue_io::clip`:
//!
//! - Opening ([`open`]) makes a picture of the file's canvas and a layer
//!   or folder of each of its layers, with their style, pixels (off the
//!   canvas too), masks, paper, draft and reference marks. On every
//!   entity it made, a `clip.foreign` component keeps what the file held
//!   for it, Sue's terms or not, with a fingerprint of the entity
//!   ([`to_sue`], [`keep`], [`print`]).
//! - Exporting ([`encode`]) writes each layer back: one not changed since
//!   it was opened goes back exactly as it was read, everything Sue does
//!   not understand included; a changed one is written from Sue's model
//!   ([`to_clip`]).
//! - Both say per layer what they did in a [`Report`].

mod extras;
mod keep;
mod layers;
pub mod lettering;
mod print;
mod relight;
mod report;
mod timing;
mod to_clip;
mod to_sue;

#[cfg(test)]
mod boxes_tests;
#[cfg(test)]
mod interoperability;
#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod tests;

use sue_core::ReversibleTransaction;
use sue_core::{Arena, EntityId};
use sue_model::BlendMode;
use sue_wm::AppletContext;

pub use report::{Line, Outcome, Report};
pub use to_clip::document;
pub use to_sue::{into_picture, new_picture};

use crate::doc::Edit;

/// The format name the `clip.foreign` components of this converter carry.
pub const FORMAT: &str = "clip";

/// The two LayerLock bits observed in Clip Studio files.
const LOCK_EDIT: i64 = 1;
const LOCK_ALPHA: i64 = 16;

/// The Settings key that picks how Sue Paint saves a new picture: `sue`
/// (a Sue project, the default) or `clip`.
pub const SAVE_FORMAT_KEY: &str = "sue_paint.save_format";

/// `true` when Sue Paint is set to save new pictures as `.clip`.
#[must_use]
pub fn saves_clip(cx: &AppletContext<'_>) -> bool {
    cx.rice().get_str(SAVE_FORMAT_KEY) == Some("clip")
}

/// Clip Studio's blend numbers and Sue's modes. Every mode of Sue's has
/// one, Glow Dodge and Add (Glow) included; Through is folders' only.
const BLENDS: [(i64, BlendMode); 29] = [
    (0, BlendMode::Normal),
    (1, BlendMode::Darken),
    (2, BlendMode::Multiply),
    (3, BlendMode::ColorBurn),
    (4, BlendMode::LinearBurn),
    (5, BlendMode::Subtract),
    (6, BlendMode::DarkerColor),
    (7, BlendMode::Lighten),
    (8, BlendMode::Screen),
    (9, BlendMode::ColorDodge),
    (10, BlendMode::GlowDodge),
    (11, BlendMode::Add),
    (12, BlendMode::AddGlow),
    (13, BlendMode::LighterColor),
    (14, BlendMode::Overlay),
    (15, BlendMode::SoftLight),
    (16, BlendMode::HardLight),
    (17, BlendMode::VividLight),
    (18, BlendMode::LinearLight),
    (19, BlendMode::PinLight),
    (20, BlendMode::HardMix),
    (21, BlendMode::Difference),
    (22, BlendMode::Exclusion),
    (23, BlendMode::Hue),
    (24, BlendMode::Saturation),
    (25, BlendMode::Color),
    (26, BlendMode::Luminosity),
    (30, BlendMode::Through),
    (36, BlendMode::Divide),
];

/// Sue's mode for Clip Studio's blend number `composite`, if Sue has it.
#[must_use]
pub fn blend_of(composite: i64) -> Option<BlendMode> {
    BLENDS
        .iter()
        .find(|(number, _)| *number == composite)
        .map(|(_, mode)| *mode)
}

/// Clip Studio's blend number for `mode`.
#[must_use]
pub fn composite_of(mode: BlendMode) -> i64 {
    BLENDS
        .iter()
        .find(|(_, of)| *of == mode)
        .map_or(0, |(number, _)| *number)
}

/// `picture` as a `.clip`, and what became of each layer.
///
/// # Errors
/// When the picture has no size, contains a World Space camera or is too large for Clip Studio.
pub fn encode_with_report(arena: &Arena, picture: EntityId) -> Result<(Vec<u8>, Report), String> {
    encode_with_report_at(arena, picture, None)
}

/// Like [`encode_with_report`], with a zero-based preview frame.
///
/// # Errors
/// As with [`encode_with_report`].
pub fn encode_with_report_at(
    arena: &Arena,
    picture: EntityId,
    playhead: Option<u32>,
) -> Result<(Vec<u8>, Report), String> {
    let (doc, report) = to_clip::document_at(arena, picture, playhead)?;
    Ok((sue_io::clip::write(&doc)?, report))
}

/// `picture` as a `.clip`.
///
/// # Errors
/// When the picture has no size, contains a World Space camera or is too large for Clip Studio.
pub fn encode(arena: &Arena, picture: EntityId) -> Result<Vec<u8>, String> {
    encode_with_report(arena, picture).map(|(bytes, _)| bytes)
}

/// Opens `.clip` `bytes` as a picture named `name`, with `label` for the
/// edit, and says what became of each layer.
///
/// # Errors
/// When `bytes` is not a `.clip`, or its database or bitmaps are broken.
pub fn open(bytes: &[u8], name: &str, label: &str) -> Result<(Edit, EntityId, Report), String> {
    let doc = read_for_editing(bytes)?;
    new_picture(&doc, name, label)
}

/// Resolve native exposures only for an editor import. Low-level
/// inspection and untouched file conversions keep the source as-is.
pub(crate) fn read_for_editing(bytes: &[u8]) -> Result<sue_io::clip::ClipDocument, String> {
    let mut doc = sue_io::clip::read(bytes)?;
    doc.import_native_timeline();
    Ok(doc)
}

/// The picture in `.clip` `bytes` on its own, as [`open`] makes it. For
/// thumbnails.
#[must_use]
pub fn picture_arena(bytes: &[u8]) -> Option<(Arena, EntityId)> {
    let mut arena = Arena::new();
    let (mut edit, picture, _) = open(bytes, "", "").ok()?;
    edit.apply(&mut arena).ok()?;
    Some((arena, picture))
}

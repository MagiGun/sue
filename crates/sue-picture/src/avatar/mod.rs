//! Layer-based 2D avatars, editable rigging and player exports.
//!
//! Picture layers remain the source of the textures. Only the light-weight
//! rig settings are saved with the picture. Preview and export use one set
//! of generated vertices, parameter axes and artist-authored keyforms.

mod build;
mod controls;
/// Layered artwork for rigging in Cubism Editor.
pub mod cubism;
/// Inochi2D model with Inochi Session tracking assignments.
pub mod inp;
mod item;
/// Local streaming host for OBS, browser screens and VMC receivers.
pub mod live;
/// veadotube mini image states.
pub mod mini;
/// Data shared with the supported players.
pub mod model;
mod motion;
mod output;
mod pick;
/// Native speaking and blinking sprite projects.
pub mod pngtuber;
mod pose;
mod rig;
mod skin;
mod starter;
mod take;
mod vrm;
pub use item::Item;
pub use starter::template;
pub use take::Take;
pub use vrm::{VrmFile, VrmOptions, VrmUser};
/// Self-contained transparent browser source.
pub mod stream;

pub use build::{PartInfo, Studio};
pub use controls::{Channel, Role};
pub use output::{Format, State};
pub use pose::{Expression, Pose};
pub use rig::{Keyform, MAX_EXPRESSIONS, MAX_FORMS, MAX_PARTS, MAX_PINS, Pin, Rig, Setup};

#[cfg(test)]
mod tests;

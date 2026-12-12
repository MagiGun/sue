//! # sue-ve: Sue's video engine
//!
//! What is left of Sue VE, which is no longer a studio of its own: the
//! parts Sue's animation timeline will use to edit video, with no
//! interface of their own. The timeline and clip model ([`model`],
//! [`edit`], [`keys`]), the playback clock ([`playback`]), media decoding
//! ([`media`]), audio and its mix ([`audio`], [`mix`]), effects, grades,
//! masks and layers ([`fx`], [`grade`], [`layers`], [`compose`],
//! [`render`]), the render cache ([`preview`]), scopes ([`scopes`]) and
//! export ([`export`]).

/// Text from the language database's `ve` namespace (Sue VE).
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("ve", $($arg)*) };
}

pub mod audio;
pub mod compose;
pub mod edit;
pub mod export;
pub mod fx;
pub mod grade;
pub mod keys;
pub mod layers;
pub mod media;
pub mod mix;
pub mod model;
pub mod playback;
pub mod preview;
pub mod render;
pub mod sample;
pub mod scopes;

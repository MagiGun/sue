//! Local motion clips for Sue's drawing figures: Biovision Hierarchy
//! text, and the first take of an FBX file.
//!
//! Parse once, then sample whichever frame the artist scrubs to. A clip
//! owns only its hierarchy, a mapping to Sue's body and the source channel
//! values. It never replaces the scene's figure, placement or pose library.
//! See [Sequence::sample] for the parts a clip can drive.

use std::fmt;
use std::sync::Arc;

use super::{Body, Kind, Mat3, Pose};

mod names;
mod reader;
mod retarget;
mod take;
#[cfg(test)]
mod tests;

/// Limit a file read to this many bytes plus one to detect oversize files.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

/// Limit reading any motion file to this many bytes plus one.
pub const MAX_FILE: usize = crate::model3d::MAX_FBX;

/// Why a file could not be used. Messages never include file contents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The file, hierarchy or motion exceeds a reader limit.
    Limit(&'static str),
    /// The file cannot be read as UTF-8 text.
    Encoding,
    /// A missing, invalid or unexpected field, with its byte offset.
    Syntax { byte: usize, expected: &'static str },
    /// No named part of the figure can be posed.
    NoBody,
    /// More than one branch claims the same part.
    Ambiguous,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Limit(limit) => write!(f, "The motion exceeds the limit of {limit}"),
            Self::Encoding => f.write_str("BVH must be UTF-8 or ASCII text"),
            Self::Syntax { byte, expected } => {
                write!(f, "Invalid BVH near byte {byte}, expected {expected}")
            }
            Self::NoBody => f.write_str("No recognized body joints that turn"),
            Self::Ambiguous => f.write_str("Conflicting body joint names"),
        }
    }
}

impl std::error::Error for Error {}

type Point = [f32; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channel {
    Position(usize),
    Rotation(usize),
}

struct Joint {
    name: String,
    parent: Option<usize>,
    offset: Point,
    end: Option<Point>,
    first: usize,
    channels: Vec<Channel>,
}

struct Clip {
    joints: Vec<Joint>,
    binding: retarget::Binding,
    width: usize,
    time: f64,
    motion: Vec<f32>,
}

/// A cheaply cloned, seekable clip. Frame and time indices start at zero.
#[derive(Clone)]
pub struct Sequence(Arc<Clip>);

impl fmt::Debug for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sequence")
            .field("frames", &self.frame_count())
            .field("fps", &self.fps())
            .field("joints", &self.joint_count())
            .field("mapped", &self.mapped_joints())
            .finish_non_exhaustive()
    }
}

/// Read a single BVH hierarchy with one root and its complete motion.
/// ASCII and UTF-8 text, optional BOM, all six axis orders and interleaved
/// position channels are supported. Malformed or truncated frames, oversized
/// clips and hierarchies with no recognizable moving body part are errors.
pub fn parse(bytes: &[u8]) -> Result<Sequence, Error> {
    reader::read(bytes).map(|clip| Sequence(Arc::new(clip)))
}

/// Read a motion file, whichever kind it is, or say why it cannot be.
pub fn open(bytes: &[u8]) -> Result<Sequence, String> {
    let clip = if crate::model3d::is_fbx(bytes) {
        take::read(&crate::model3d::take(bytes)?)
    } else {
        reader::read(bytes)
    };
    clip.map(|clip| Sequence(Arc::new(clip)))
        .map_err(|error| error.to_string())
}

impl Sequence {
    /// Total frames, always at least one.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.0.motion.len() / self.0.width
    }

    /// Seconds per frame, as specified in the file.
    #[must_use]
    pub fn frame_time(&self) -> f64 {
        self.0.time
    }

    /// Frames per second.
    #[must_use]
    pub fn fps(&self) -> f64 {
        1.0 / self.frame_time()
    }

    /// Playback length in seconds including the final frame's exposure.
    #[must_use]
    pub fn duration(&self) -> f64 {
        self.frame_count() as f64 * self.frame_time()
    }

    /// The frame displayed at this time, clamped to the clip. Negative
    /// times and NaN display the first frame. Frame boundaries calculated
    /// as `index * frame_time` always select the new frame.
    #[must_use]
    pub fn frame_at(&self, seconds: f64) -> usize {
        let mut index = ((seconds / self.frame_time()) as usize).min(self.frame_count() - 1);
        if index + 1 < self.frame_count() && seconds >= (index + 1) as f64 * self.frame_time() {
            index += 1;
        } else if index > 0 && seconds < index as f64 * self.frame_time() {
            index -= 1;
        }
        index
    }

    /// Source joints including the root, excluding End Sites.
    #[must_use]
    pub fn joint_count(&self) -> usize {
        self.0.joints.len()
    }

    /// Distinct parts driven on the drawing figure. Multiple source spine
    /// segments can contribute to one turn.
    #[must_use]
    pub fn mapped_joints(&self) -> usize {
        self.0.binding.count()
    }

    fn frame(&self, index: usize) -> Option<&[f32]> {
        (index < self.frame_count()).then(|| {
            let start = index * self.0.width;
            &self.0.motion[start..start + self.0.width]
        })
    }

    /// Pose a standard full drawing body at `frame`, optionally keeping
    /// joint limits. Returns None for other rig types or an invalid frame.
    /// The major body joints, wrists and toes can move. Fingers, face and
    /// unmapped joints keep `base` exactly, even when limits are on.
    ///
    /// Use the same base throughout a preview. The clip contributes turns
    /// only, preserving Sue's proportions, scene placement and ground setting.
    /// Optional travel is available separately from [Self::root_delta].
    #[must_use]
    pub fn sample(&self, frame: usize, base: &Pose, body: &Body, keep: bool) -> Option<Pose> {
        if body.kind != Kind::Body {
            return None;
        }
        let values = self.frame(frame)?;
        Some(
            self.0
                .binding
                .pose(&self.0.joints, values, base, body, keep),
        )
    }

    /// Optional travel from frame zero, in placed scene units. Add this
    /// once to the *starting* placement. Returns None without a translating
    /// root, a measurable thigh and shin, a full body or a valid frame.
    #[must_use]
    pub fn root_delta(&self, frame: usize, body: &Body) -> Option<Point> {
        if body.kind != Kind::Body {
            return None;
        }
        self.0
            .binding
            .travel(&self.0.joints, self.frame(0)?, self.frame(frame)?, body)
    }
}

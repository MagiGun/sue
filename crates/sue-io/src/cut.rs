//! Edit lists: the shots of a film in their order, its sounds and the
//! files both play, exchanged with editing programs as OpenTimelineIO
//! (`.otio`) and CMX3600 (`.edl`).
//!
//! One plain model, [`Cut`], stands between the storyboard and the two
//! formats. All its times are frames of the edit ([`Cut::rate`]). Reading
//! never drops anything quietly: what the model cannot hold is kept as an
//! [`Unread`], for the reader to list.

use sue_core::Rate;

mod edl;
mod otio;
#[cfg(test)]
mod tests;

pub use edl::{EDL_SOUNDS, read_edl, write_edl};
pub use otio::{read_otio, write_otio};

/// The longest edit list Sue reads.
pub const MAX_CUT_BYTES: usize = 32 * 1024 * 1024;
/// The most clips, on all tracks together, that a list may have.
const MAX_CLIPS: usize = 8192;
/// The most frames a list may run (more than a day at 60 a second).
const MAX_LENGTH: f64 = 10_000_000.0;

/// A film as an edit list has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    /// What the edit is called.
    pub name: String,
    /// Its exact frame rate. Every time below counts in its frames.
    pub rate: Rate,
    /// The number of the first frame on the timecode clock. Edits start
    /// at one hour by custom.
    pub start: i64,
    /// The shots, each one starting where the one before ends.
    pub shots: Vec<Shot>,
    /// The sounds, by track.
    pub tracks: Vec<SoundTrack>,
}

/// One shot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shot {
    /// The storyboard panel's own id, or nothing in a list that has none.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The movie or the pictures it plays.
    pub media: Option<Media>,
    /// The first frame of the media that is seen, the frames shared with
    /// the shot before included.
    pub first: f64,
    /// How long it is seen, the frames shared on either side included.
    pub length: u32,
    /// Frames shared with the end of the shot before. None is a hard cut.
    pub overlap: u32,
    /// The shared frames are a wipe instead of a dissolve.
    pub wipe: bool,
    /// Media frames played for each frame of the edit. 0 holds one
    /// picture, a negative one plays backwards.
    pub speed: f64,
    /// Direction or dialogue.
    pub notes: String,
    /// What the media shows, for a shot written by Sue.
    pub origin: Option<Origin>,
}

/// The part of a timeline that a shot's media was made from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origin {
    /// The timeline's id.
    pub timeline: String,
    /// The first and last timeline frame, the first being the later one
    /// in a shot that plays backwards.
    pub first: u32,
    /// See [`Origin::first`].
    pub last: u32,
    /// How many frames of the storyboard they were spread over.
    pub frames: u32,
}

/// The file a clip plays.
#[derive(Clone, Debug, PartialEq)]
pub enum Media {
    /// A movie, a sound or a single picture.
    File {
        /// Where it is.
        path: String,
        /// How long it is, in frames of the edit (0 when not known).
        length: f64,
    },
    /// Numbered pictures, one a frame, from number 1.
    Pictures {
        /// The folder they are in.
        folder: String,
        /// The file name up to the number.
        prefix: String,
        /// How many digits the number has.
        digits: u8,
        /// The file name after the number, with its extension.
        suffix: String,
        /// How many there are.
        count: u32,
    },
}

impl Media {
    /// The file's own name, without its folder. Pictures are named by
    /// their folder.
    #[must_use]
    pub fn name(&self) -> &str {
        let path = match self {
            Self::File { path, .. } => path,
            Self::Pictures { folder, .. } => folder,
        };
        let path = path.trim_end_matches(['/', '\\']);
        path.rsplit(['/', '\\']).next().unwrap_or(path)
    }
}

/// A row of sounds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoundTrack {
    /// What the track is called.
    pub name: String,
    /// Its sounds, in order and never two at once.
    pub sounds: Vec<Sound>,
}

/// One sound on its track. Times may fall between two frames.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sound {
    /// Its name.
    pub name: String,
    /// The sound file.
    pub media: Option<Media>,
    /// Where it starts on the edit.
    pub start: f64,
    /// How long it is heard.
    pub length: f64,
    /// Where in its file the part that is heard starts.
    pub first: f64,
    /// How fast it runs, 1 being as recorded. A negative one is heard
    /// backwards.
    pub speed: f64,
}

/// Something in a list that a [`Cut`], or the format it is written in,
/// has no place for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unread {
    /// Nothing is shown for this many frames after the named shot (or at
    /// the start, with no name).
    Gap {
        /// The shot before.
        after: String,
        /// How long.
        frames: u32,
    },
    /// A clip or a track that is switched off.
    Off(String),
    /// An edit inside the edit (a compound or nested clip).
    Nested(String),
    /// An unknown clip on a track above other shots, such as a title.
    Over(String),
    /// An effect on a clip.
    Effect {
        /// The clip.
        clip: String,
        /// The effect's name.
        effect: String,
    },
    /// A fade that does not join two shots, before the named one.
    Fade(String),
    /// A transition that is neither a dissolve nor a wipe, before the
    /// named shot. It becomes a dissolve.
    Kind {
        /// The shot.
        clip: String,
        /// What it was.
        kind: String,
    },
    /// Crossfades between sounds.
    SoundFades(u32),
    /// Markers.
    Markers(u32),
    /// A second edit in the same file.
    Edit(String),
    /// A sound for which the format has no free track.
    Track(String),
}

/// Why a list could not be read or written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutError {
    /// It is larger than Sue reads.
    TooLarge,
    /// It is not a list of this format.
    NotAList,
    /// It breaks off or has values that make no sense.
    Damaged,
    /// It has no shots.
    Empty,
    /// The format has no timecode for this many frames a second.
    Rate,
}

/// A clip on a track as both readers see it: from cut to cut, a fade
/// reaching over the cut from either side.
#[derive(Clone, Debug, Default)]
struct Piece {
    /// The how-manieth clip of the list it is.
    serial: u32,
    /// The tape an edit decision list names.
    reel: String,
    start: f64,
    end: f64,
    shot: Shot,
    /// How far the fade with the clip before reaches back over the cut,
    /// and how far past it.
    fade: Option<Fade>,
}

#[derive(Clone, Copy, Debug, Default)]
struct Fade {
    /// The clip before, by [`Piece::serial`].
    from: u32,
    before: f64,
    after: f64,
    wipe: bool,
}

impl Piece {
    /// Its media, played backwards, starts at the end of the part it
    /// shows.
    fn turned(mut self) -> Self {
        if self.shot.speed < 0.0 {
            self.shot.first += (self.end - self.start - 1.0).max(0.0) * -self.shot.speed;
        }
        self
    }

    fn sound(self) -> Sound {
        Sound {
            name: self.shot.name,
            media: self.shot.media,
            start: self.start,
            length: self.end - self.start,
            first: self.shot.first,
            speed: self.shot.speed,
        }
    }

    /// Its first frame moves to `start`.
    fn start_at(&mut self, start: f64) {
        self.shot.first += (start - self.start) * self.shot.speed;
        self.start = start;
    }
}

/// For a reader that knows none of the shots: every one counts.
#[must_use]
pub fn any(_: &Shot) -> bool {
    true
}

/// The picture tracks as one, an upper clip hiding the lower ones under
/// it, as shots. One that is not `known` may be a title that lets them
/// show, so it hides nothing.
fn shots(
    tracks: Vec<Vec<Piece>>,
    known: &dyn Fn(&Shot) -> bool,
    unread: &mut Vec<Unread>,
) -> Vec<Shot> {
    let mut all: Vec<Piece> = Vec::new();
    for piece in tracks.into_iter().flatten() {
        let mut piece = piece.turned();
        piece.start_at(piece.start.round());
        piece.end = piece.end.round();
        if piece.end <= piece.start {
            continue;
        }
        let (start, end) = (piece.start, piece.end);
        if all.last().is_none_or(|last| last.end <= start) {
            all.push(piece);
            continue;
        }
        let covers = |under: &Piece| under.end > start && under.start < end;
        if all.iter().any(covers) && !known(&piece.shot) {
            unread.push(Unread::Over(piece.shot.name));
            continue;
        }
        let mut next = Vec::with_capacity(all.len() + 2);
        for mut under in all {
            if covers(&under) {
                if under.end > end {
                    let mut rest = under.clone();
                    rest.start_at(end);
                    rest.fade = None;
                    next.push(rest);
                }
                if under.start >= start {
                    continue;
                }
                under.end = start;
            }
            next.push(under);
        }
        next.push(piece);
        next.sort_by(|a, b| a.start.total_cmp(&b.start));
        all = next;
    }
    // A fade needs its own two shots, side by side.
    for i in 0..all.len() {
        let Some(fade) = all[i].fade else { continue };
        let joined = i.checked_sub(1).is_some_and(|before| {
            all[before].serial == fade.from && all[before].end == all[i].start
        });
        if !joined {
            unread.push(Unread::Fade(all[i].shot.name.clone()));
            all[i].fade = None;
        }
    }
    let mut out: Vec<Shot> = Vec::with_capacity(all.len());
    let mut at = 0.0;
    for (i, piece) in all.iter().enumerate() {
        if piece.start > at {
            unread.push(Unread::Gap {
                after: out.last().map_or_else(String::new, |s| s.name.clone()),
                frames: (piece.start - at) as u32,
            });
        }
        at = piece.end;
        let reach = |fade: Option<Fade>| {
            fade.map_or((0.0, 0.0), |fade| (fade.before.round(), fade.after.round()))
        };
        let (lead, tail) = (
            reach(piece.fade),
            reach(all.get(i + 1).and_then(|next| next.fade)),
        );
        let mut shot = piece.shot.clone();
        shot.first -= lead.0 * shot.speed;
        shot.length = (piece.end - piece.start + lead.0 + tail.1) as u32;
        shot.overlap = (lead.0 + lead.1) as u32;
        shot.wipe = piece.fade.is_some_and(|fade| fade.wipe);
        out.push(shot);
    }
    out
}

/// The exact rate that a program wrote as a decimal number: 23.98 and
/// 23.976 are both 24000/1001.
fn exact_rate(rate: f64) -> Option<Rate> {
    if !rate.is_finite() || !(0.01..=1000.0).contains(&rate) {
        return None;
    }
    let whole = rate.round();
    if (rate - whole).abs() < 0.001 && whole >= 1.0 {
        return Some(Rate::new(whole as u32, 1));
    }
    let ntsc = [24_u32, 30, 48, 60, 120]
        .into_iter()
        .find(|base| (rate - f64::from(*base) * 1000.0 / 1001.0).abs() < 0.005);
    Some(ntsc.map_or_else(
        || Rate::new(((rate * 1000.0).round() as u32).max(1), 1000),
        |base| Rate::new(base * 1000, 1001),
    ))
}

/// A name on one line, for the formats that end one there.
fn line(text: &str) -> String {
    let text = text.replace(char::is_control, " ");
    text.trim().to_owned()
}

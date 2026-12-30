//! Movies as layers: an MP4 or QuickTime file on the timeline that shows
//! the picture of the frame the playhead is on.
//!
//! A movie layer is an image material layer
//! ([`MATERIAL_LAYER`](crate::doc::MATERIAL_LAYER)) whose image entity
//! carries the movie file as well ([`Encoded`]), so it is placed, masked,
//! faded, copied and saved as any placed picture. The image itself is the
//! movie's first picture: what the layer shows with the timeline off, and
//! in the Layer palette. Where the movie starts on the timeline is where
//! the layer's clip starts ([`crate::anim::movie`]).
//!
//! The movie is never decoded whole. A [`FrameView`] names the frame each
//! movie shows and the picture comes from here:
//!
//! - the canvas calls [`resolve`]. It gives each movie the picture there
//!   is now and has its worker decode the right one and a few after it,
//!   within one memory budget for every movie;
//! - everything else (an export, a flattened copy, Rasterize) leaves the
//!   frame unresolved, and the compositor waits for the exact one
//!   ([`exact`]), decoded apart from the canvas.
//!
//! Where the system has no decoder, or a file will not decode, the layer
//! shows nothing and [`take_trouble`] says why, once a layer.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak};

use sue_core::{Arena, Entity, EntityId, PCMFloat1D, PixelFormat, RasterTile2D, Rate, Value};
use sue_model::Encoded;
use sue_model::picture::LayerStyle;
use sue_platform::video;

use crate::composite::FrameView;

pub mod frames;
pub mod kept;

use frames::{Exact, FrameCache, Movie, SharedCache, Variant, VideoFrame, Want, Worker};
use kept::Kept;

/// A movie's frames a second, as numerator and denominator (`Int`s, on
/// the image entity that carries it).
pub const RATE_NUMERATOR: &str = "movie.rate_numerator";
/// See [`RATE_NUMERATOR`].
pub const RATE_DENOMINATOR: &str = "movie.rate_denominator";
/// How many frames a movie has (`Int`).
pub const FRAMES: &str = "movie.frames";

/// The files that become one movie layer.
pub const EXTENSIONS: &[&str] = &["mp4", "mov", "m4v"];

/// The largest file taken in. It travels in the project and stays in
/// memory while that is open.
pub const LARGEST: u64 = 1 << 30;

/// What the decoded pictures of every movie on the canvas may take: a
/// dozen and a half at 1920 by 1080.
const LIVE: usize = 128 << 20;

/// Pictures an export keeps of one movie.
const EXPORT_PICTURES: usize = 4;

/// Every movie is decoded at the one size its layer has.
const VARIANT: Variant = Variant {
    size: 0,
    proxy: false,
};

/// `true` if `path` names a movie that becomes one layer.
#[must_use]
pub fn is_movie(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

/// How fast a movie runs and how long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// Its frames a second.
    pub rate: Rate,
    /// How many frames it has.
    pub frames: i64,
}

impl Facts {
    /// The facts `image` carries, if it carries a movie.
    #[must_use]
    pub fn of(image: &Entity) -> Option<Self> {
        let number = |key: &str| {
            image
                .property(key)
                .and_then(Value::as_i64)
                .filter(|value| *value > 0)
        };
        let part = |key: &str| number(key).and_then(|value| u32::try_from(value).ok());
        image.ext::<Encoded>()?;
        Some(Self {
            rate: Rate::new(part(RATE_NUMERATOR)?, part(RATE_DENOMINATOR)?),
            frames: number(FRAMES)?,
        })
    }

    /// How many frames of a timeline at `rate` the movie lasts.
    #[must_use]
    pub fn length_at(self, rate: Rate) -> u32 {
        let over = i128::from(self.frames)
            * i128::from(rate.numerator())
            * i128::from(self.rate.denominator());
        let under = i128::from(rate.denominator()) * i128::from(self.rate.numerator());
        u32::try_from(over.div_euclid(under) + i128::from(over % under != 0))
            .unwrap_or(u32::MAX)
            .max(1)
    }
}

/// The movie `layer` shows: the entity that carries it, the file and its
/// facts.
#[must_use]
pub fn of_layer(arena: &Arena, layer: EntityId) -> Option<(EntityId, &Encoded, Facts)> {
    if arena.get_by_id(layer).ok()?.class() != crate::doc::MATERIAL_LAYER
        || crate::doc::linked::source(arena, layer).is_some()
    {
        return None;
    }
    let image = crate::doc::linked::embedded(arena, layer)?;
    let entity = arena.get_by_id(image).ok()?;
    Some((image, entity.ext::<Encoded>()?, Facts::of(entity)?))
}

// ----- What a frame shows of a movie ------------------------------------------

/// A movie layer on one frame of the timeline.
#[derive(Clone, Debug)]
pub struct Shown {
    /// The layer.
    pub layer: EntityId,
    /// The movie's frame there. `None` before it starts and after it ends:
    /// nothing shows.
    pub frame: Option<i64>,
    /// The picture the canvas has for it now. `None`: whoever draws the
    /// frame waits for the exact one.
    pub picture: Option<Picture>,
}

/// What the canvas shows of a movie.
#[derive(Clone, Debug)]
pub enum Picture {
    /// The very frame.
    Exact(Arc<VideoFrame>),
    /// Another frame, until the right one is decoded. `None`: the first
    /// picture, which the layer carries.
    Nearby(Option<Arc<VideoFrame>>),
    /// Nothing: it cannot be decoded here.
    Nothing,
}

impl Shown {
    /// `layer` at its movie's frame `frame`, to be drawn exactly.
    #[must_use]
    pub fn new(layer: EntityId, frame: Option<i64>) -> Self {
        Self {
            layer,
            frame,
            picture: None,
        }
    }

    /// The frame that is really seen: what tells two views apart.
    fn seen(&self) -> Option<i64> {
        let frame = self.frame?;
        match &self.picture {
            None | Some(Picture::Exact(_)) => Some(frame),
            Some(Picture::Nearby(Some(other))) => Some(other.index),
            Some(Picture::Nearby(None)) => Some(-1),
            Some(Picture::Nothing) => None,
        }
    }
}

/// The same picture on the same layer. A frame decoded twice is still the
/// same picture, and so is one still to be decoded.
impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        self.layer == other.layer && self.seen() == other.seen()
    }
}

/// What movie layer `layer` shows in `view`: a decoded picture, or `None`
/// for nothing. The outer `None`: no movie, or its first picture, so the
/// layer's own image is drawn.
pub(crate) fn drawn(
    arena: &Arena,
    layer: EntityId,
    view: Option<&FrameView>,
) -> Option<Option<RasterTile2D>> {
    let shown = view?.movies.iter().find(|movie| movie.layer == layer)?;
    let Some(frame) = shown.frame else {
        return Some(None);
    };
    match &shown.picture {
        Some(Picture::Exact(picture) | Picture::Nearby(Some(picture))) => {
            Some(picture.tile().cloned())
        }
        Some(Picture::Nearby(None)) => None,
        Some(Picture::Nothing) => Some(None),
        None => Some(exact(arena, layer, frame).and_then(|picture| picture.tile().cloned())),
    }
}

// ----- Decoding ----------------------------------------------------------------

/// A movie being decoded.
struct Open {
    movie: Movie,
    kept: Arc<Kept>,
    live: Option<Worker>,
    exact: Option<Exact>,
    /// The picture the canvas had last, and the frame it stood for. The
    /// canvas's own view keeps it alive.
    last: Option<(i64, Weak<VideoFrame>)>,
}

struct Room {
    cache: SharedCache,
    open: HashMap<EntityId, Open>,
    told: HashSet<EntityId>,
    trouble: Vec<String>,
}

fn room() -> MutexGuard<'static, Room> {
    static ROOM: LazyLock<Mutex<Room>> = LazyLock::new(|| {
        Mutex::new(Room {
            cache: Arc::new(Mutex::new(FrameCache::new(LIVE))),
            open: HashMap::new(),
            told: HashSet::new(),
            trouble: Vec::new(),
        })
    });
    ROOM.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Room {
    /// The decoders of `layer`'s movie, new ones when there are none.
    fn open(&mut self, arena: &Arena, layer: EntityId) -> Option<&mut Open> {
        let (image, encoded, facts) = of_layer(arena, layer)?;
        let raster = crate::doc::raster(arena, image)?;
        let size = (raster.width(), raster.height());
        let cache = &self.cache;
        // Projects closed since, or another file under the same id.
        self.open.retain(|id, open| {
            let keep = !open.kept.gone()
                && (*id != image || (open.kept.reads(encoded) && open.movie.size == size));
            if !keep {
                frames::lock(cache).forget(*id);
            }
            keep
        });
        Some(self.open.entry(image).or_insert_with(|| {
            let kept = Kept::of(encoded);
            Open {
                movie: Movie {
                    id: image,
                    path: kept.path().to_path_buf(),
                    rate: (facts.rate.numerator(), facts.rate.denominator()),
                    size,
                    variant: VARIANT,
                    hardware: true,
                    kept: Some(Arc::clone(&kept)),
                },
                kept,
                live: None,
                exact: None,
                last: None,
            }
        }))
    }

    /// Says once why `layer` stays empty.
    fn tell(&mut self, arena: &Arena, layer: EntityId, why: &str) {
        if self.told.insert(layer) {
            let name = arena.get_by_id(layer).map_or("", Entity::name);
            self.trouble
                .push(tr!("movie-layer-empty", name = name, why = why));
        }
    }
}

/// Why movie layers stay empty, each said once.
#[must_use]
pub fn take_trouble() -> Vec<String> {
    std::mem::take(&mut room().trouble)
}

/// `true` when `layer` shows with every folder it is in.
fn visible(arena: &Arena, layer: EntityId) -> bool {
    std::iter::once(layer)
        .chain(crate::doc::folders_around(arena, layer))
        .all(|id| {
            arena
                .get_by_id(id)
                .is_ok_and(|entity| LayerStyle::of(entity).visible)
        })
}

/// Gives each movie in `view` the picture there is now, without waiting,
/// and asks for the right one and up to `ahead` frames after it. `true`
/// while a picture is still on its way: look again soon.
pub fn resolve(arena: &Arena, view: &mut FrameView, ahead: u32) -> bool {
    let FrameView {
        hidden,
        onion,
        movies,
        ..
    } = view;
    let mut showing: Vec<&mut Shown> = movies
        .iter_mut()
        .filter(|movie| {
            let id = movie.layer;
            movie.frame.is_some()
                && (!hidden.contains(&id) || onion.iter().any(|skin| skin.cel == id))
                && visible(arena, id)
        })
        .collect();
    if showing.is_empty() {
        return false;
    }
    let count = showing.len();
    let mut waiting = false;
    let mut room = room();
    for movie in &mut showing {
        let (layer, Some(index)) = (movie.layer, movie.frame) else {
            continue;
        };
        if !video::available() {
            movie.picture = Some(Picture::Nothing);
            room.tell(arena, layer, &tr!("movie-no-decoder"));
            continue;
        }
        let cache = Arc::clone(&room.cache);
        let Some(open) = room.open(arena, layer) else {
            continue;
        };
        // All that is asked for has to fit in the memory they share.
        let bytes = open.movie.size.0 as usize * open.movie.size.1 as usize * 4;
        let fits = (LIVE / count / bytes.max(1)).saturating_sub(2);
        let want = Want {
            index,
            exact: true,
            ahead: ahead.min(fits as u32),
        };
        let live = open
            .live
            .get_or_insert_with(|| Worker::start(open.movie.clone(), Arc::clone(&cache)));
        live.want(want);
        let last = open
            .last
            .as_ref()
            .and_then(|(at, picture)| Some((*at, picture.upgrade()?)));
        let found = frames::lock(&cache)
            .get(open.movie.id, VARIANT, index)
            .or_else(|| last.clone().filter(|(at, _)| *at == index).map(|(_, p)| p));
        if let Some(picture) = found {
            open.last = Some((index, Arc::downgrade(&picture)));
            movie.picture = Some(Picture::Exact(picture));
            continue;
        }
        if !live.busy() && !live.lacks(index) {
            if let Some(why) = live.error() {
                movie.picture = Some(Picture::Nothing);
                room.tell(arena, layer, &why);
                continue;
            }
            // Decoded once and dropped since.
            live.again(want);
        }
        waiting |= live.busy();
        // The last picture stays until the right one is there, or one
        // nearer to it on the way.
        let near = frames::lock(&cache).nearest(open.movie.id, VARIANT, index);
        let far = |picture: &Arc<VideoFrame>| picture.index.abs_diff(index);
        let picture = match (last.map(|(_, picture)| picture), near) {
            (Some(last), Some(near)) => Some(if far(&near) < far(&last) { near } else { last }),
            (last, near) => last.or(near),
        };
        if let Some(picture) = &picture {
            open.last = Some((picture.index, Arc::downgrade(picture)));
        }
        movie.picture = Some(Picture::Nearby(picture));
    }
    waiting
}

/// Frame `index` of `layer`'s movie, however long it takes: from what the
/// canvas has, else from a decoder of its own. `None` when it cannot be
/// decoded.
fn exact(arena: &Arena, layer: EntityId, index: i64) -> Option<Arc<VideoFrame>> {
    if !video::available() {
        room().tell(arena, layer, &tr!("movie-no-decoder"));
        return None;
    }
    // Its thread ends when idle: then another is started.
    for _ in 0..2 {
        let asked = {
            let mut room = room();
            let cache = Arc::clone(&room.cache);
            let open = room.open(arena, layer)?;
            if let Some(picture) = frames::lock(&cache).get(open.movie.id, VARIANT, index) {
                return Some(picture);
            }
            let bytes = open.movie.size.0 as usize * open.movie.size.1 as usize * 4;
            open.exact
                .get_or_insert_with(|| Exact::start(open.movie.clone(), bytes * EXPORT_PICTURES))
                .clone()
        };
        // Nothing is locked while it decodes: the canvas goes on.
        match asked.frame(index) {
            Some(Ok(picture)) => return Some(picture),
            Some(Err(why)) => {
                room().tell(arena, layer, &why);
                return None;
            }
            None => {
                if let Some(open) = room().open(arena, layer) {
                    open.exact = None;
                }
            }
        }
    }
    None
}

/// Stops every decoder and takes away the files they read, for when Sue
/// quits. Waits a moment for one that is at work. A movie looked at
/// afterwards is opened again.
pub fn close() {
    let open = std::mem::take(&mut room().open);
    let files: Vec<_> = open
        .values()
        .map(|open| open.kept.path().to_path_buf())
        .collect();
    drop(open);
    let started = sue_platform::time::Instant::now();
    while started.elapsed() < std::time::Duration::from_secs(1)
        && files
            .iter()
            .any(|file| sue_platform::fs::metadata(file).is_ok())
    {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

// ----- Taking a file in --------------------------------------------------------

/// A movie file as it is taken in.
#[derive(Clone, Debug)]
pub struct Found {
    /// The file.
    pub movie: Encoded,
    /// How fast and how long.
    pub facts: Facts,
    /// Its first picture, at the size the layer decodes at.
    pub first: RasterTile2D,
    /// Its sound.
    pub sound: Sound,
}

/// The sound of a movie as it is taken in.
#[derive(Clone, Debug, Default)]
pub enum Sound {
    /// It has none.
    #[default]
    None,
    /// From the movie's first picture on, no longer than the movie.
    Kept(PCMFloat1D),
    /// It has one that was left out: longer than [`LONGEST_SOUND`], or
    /// one the system cannot decode.
    Left,
}

/// The longest movie whose sound comes along, in seconds. Sound is kept
/// decoded, 23 MB a minute, so a long movie's would weigh far more than
/// the movie.
const LONGEST_SOUND: f64 = 600.0;

/// Reads the movie at `path`: its facts and its first picture, made
/// smaller to fit `within` when it is larger, and the sound of a short
/// one. Takes about as long as reading the file.
///
/// # Errors
/// In words for the person: no decoder on this system, a file too large,
/// one that has no pictures or will not decode.
pub fn read(path: &Path, within: Option<[u32; 2]>) -> Result<Found, String> {
    if !video::available() {
        return Err(tr!("movie-no-decoder"));
    }
    let length = sue_platform::fs::metadata(path)
        .map_err(|error| error.to_string())?
        .len();
    if length > LARGEST {
        return Err(tr!(
            "movie-too-large",
            size = length.div_ceil(1 << 20),
            most = LARGEST >> 20
        ));
    }
    let bytes = sue_platform::fs::read(path).map_err(|error| error.to_string())?;
    let turned = turned(&bytes);
    // A decoder keeps to the thread that opened it, which must not be
    // the window's.
    let looked = std::thread::scope(|scope| {
        scope
            .spawn(|| look(path, within, turned))
            .join()
            .unwrap_or_else(|_| Err(tr!("the-movie-has-no-frames")))
    });
    let (facts, first, sound) = looked?;
    let format = path.extension().map_or_else(
        || "mp4".to_owned(),
        |extension| extension.to_string_lossy().to_ascii_lowercase(),
    );
    Ok(Found {
        movie: Encoded::new(format, bytes),
        facts,
        first,
        sound,
    })
}

fn look(
    path: &Path,
    within: Option<[u32; 2]>,
    turned: bool,
) -> Result<(Facts, RasterTile2D, Sound), String> {
    let words = |error: video::VideoError| match error {
        video::VideoError::NoStream => tr!("the-movie-has-no-frames"),
        other => other.to_string(),
    };
    let found = video::probe(path).map_err(words)?;
    if found.width == 0 || found.height == 0 {
        return Err(tr!("the-movie-has-no-frames"));
    }
    let mut size = [found.width, found.height];
    if turned {
        size.reverse();
    }
    let size = fit(size, within);
    let mut decoder = video::VideoDecoder::open(path, Some(size), true).map_err(words)?;
    let mut rgba = Vec::new();
    if decoder.next_frame(&mut rgba).map_err(words)?.is_none() {
        return Err(tr!("the-movie-has-no-frames"));
    }
    let (width, height) = decoder.size();
    let first = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, rgba)
        .map_err(|error| error.to_string())?;
    let rate = match found.rate {
        (over, under) if under > 0 && over >= under && over / under <= 1000 => {
            Rate::new(over, under)
        }
        _ => Rate::new(30, 1),
    };
    let seconds = found.duration as f64 / 10_000_000.0;
    let frames = ((seconds * rate.as_f64()).round() as i64).max(1);
    let facts = Facts { rate, frames };
    let sound = match found.audio {
        None => Sound::None,
        Some(_) if seconds > LONGEST_SOUND => Sound::Left,
        Some(format) => sound(path, format, facts).map_or(Sound::Left, Sound::Kept),
    };
    Ok((facts, first, sound))
}

/// The sound of the movie at `path`, whose own rate and channels are
/// `format`, for as long as its pictures run.
fn sound(path: &Path, format: (u32, u16), facts: Facts) -> Option<PCMFloat1D> {
    let mut decoder =
        video::SoundDecoder::open(path, format.0.min(48_000), format.1.min(2)).ok()?;
    let (rate, channels) = decoder.format();
    let samples =
        |seconds: f64| (seconds * f64::from(rate)).round() as usize * usize::from(channels);
    let most = samples(facts.frames as f64 / facts.rate.as_f64());
    let mut out = Vec::new();
    let begins = decoder.next(&mut out).ok()??;
    while out.len() < most && decoder.next(&mut out).ok()?.is_some() {}
    // Sound that starts after the pictures waits as long.
    let wait = samples(begins.max(0) as f64 / 10_000_000.0).min(most);
    out.splice(0..0, std::iter::repeat_n(0.0, wait));
    out.truncate(most);
    PCMFloat1D::new(rate, channels, out).ok()
}

/// The boxes (kind and contents) one after another in a stretch of an MP4
/// or QuickTime file.
fn boxes(mut bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (length, rest) = bytes.split_first_chunk::<4>()?;
        let (kind, rest) = rest.split_first_chunk::<4>()?;
        let (contents, after) = match u32::from_be_bytes(*length) {
            // To the end of the file.
            0 => (rest, &[][..]),
            // The length is too large for its field.
            1 => {
                let (length, rest) = rest.split_first_chunk::<8>()?;
                let length = usize::try_from(u64::from_be_bytes(*length)).ok()?;
                rest.split_at_checked(length.checked_sub(16)?)?
            }
            length => rest.split_at_checked((length as usize).checked_sub(8)?)?,
        };
        bytes = after;
        Some((*kind, contents))
    })
}

/// `true` when the pictures of an MP4 or QuickTime file are stored on
/// their side, as phones held upright do. The decoder turns them upright
/// inside whatever size it is asked for, so the sides must be swapped.
fn turned(bytes: &[u8]) -> bool {
    let within = |bytes, kind: &[u8; 4]| boxes(bytes).find(|(found, _)| found == kind);
    let Some((_, movie)) = within(bytes, b"moov") else {
        return false;
    };
    let pictures = boxes(movie)
        .filter(|(kind, _)| kind == b"trak")
        .find(|(_, track)| {
            within(track, b"mdia")
                .and_then(|(_, media)| within(media, b"hdlr"))
                .is_some_and(|(_, handler)| handler.get(8..12) == Some(b"vide"))
        });
    let Some((_, head)) = pictures.and_then(|(_, track)| within(track, b"tkhd")) else {
        return false;
    };
    // The 3 by 3 matrix that places the track: across the diagonal for a
    // quarter turn.
    let matrix = if head.first() == Some(&1) { 52 } else { 40 };
    let still = |at: usize| {
        head.get(matrix + at * 4..matrix + at * 4 + 4)
            .is_none_or(|value| value == [0; 4])
    };
    still(0) && still(4) && !still(1) && !still(3)
}

/// `size` made to fit in `within`, never larger than it is. Even sides,
/// which the decoders need.
fn fit(size: [u32; 2], within: Option<[u32; 2]>) -> (u32, u32) {
    let scale = within.map_or(1.0, |room| {
        (f64::from(room[0]) / f64::from(size[0]))
            .min(f64::from(room[1]) / f64::from(size[1]))
            .min(1.0)
    });
    let even = |side: u32| ((f64::from(side) * scale / 2.0).round() as u32).max(1) * 2;
    (even(size[0]), even(size[1]))
}

#[cfg(test)]
mod tests;

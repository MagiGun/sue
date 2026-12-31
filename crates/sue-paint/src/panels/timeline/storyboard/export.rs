//! Cancellable exports from a shared raster snapshot. Held movie frames
//! reuse the compressed JPEG. A contact sheet samples just its panels.

mod sheet;
#[cfg(test)]
mod tests;

use super::*;
use crate::anim::storyboard::Frame;
use crate::panels::timeline::export::movie_error;
use crate::studio::exports::{Done, Steps, What, before_writing};
use std::io::ErrorKind;
use std::path::Path;
use std::time::SystemTime;
use sue_core::{PixelFormat, RasterTile2D};
use sue_io::{MjpegAvi, MovieSettings};
use sue_wm::{FilePick, FileType, ShellRequest};

pub(super) struct Pending {
    picture: EntityId,
    revision: u64,
    movie: bool,
    full: bool,
    sound: bool,
}

fn unavailable() -> String {
    tr!("board-render-failed")
}

/// Draws the pictures of an animatic.
type Draw<'a> = Box<dyn FnMut(Frame) -> Result<RasterTile2D, String> + 'a>;

/// At the size of the output frame or the canvas when `full`, else small.
fn drawing<'a>(arena: &'a Arena, board: &Board, full: bool) -> Result<Draw<'a>, String> {
    if !full {
        return Ok(Box::new(|frame| {
            let drawn = frame.render(arena, [640, 360]);
            let (pixels, [width, height]) = drawn.ok_or_else(unavailable)?;
            RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
                .map_err(|_| unavailable())
        }));
    }
    let (_, mut render) = board
        .full_renderer(arena)
        .ok_or_else(|| tr!("board-movie-size"))?;
    Ok(Box::new(move |frame| render(frame).ok_or_else(unavailable)))
}

/// The pictures in the order they play, each with how many frames it
/// stays. The next panel owns the pictures of a transition.
fn held(board: &Board) -> impl Iterator<Item = Result<(Frame, u32), String>> + '_ {
    board
        .panels
        .iter()
        .enumerate()
        .flat_map(move |(index, panel)| {
            let span = board.start(index + 1) - board.start(index);
            let mut local = 0;
            std::iter::from_fn(move || {
                (local < span).then(|| {
                    let frame = board.frame(index, local).ok_or_else(unavailable)?;
                    let run = if panel.first == panel.last && local >= panel.overlap {
                        span - local
                    } else {
                        1
                    };
                    local += run;
                    Ok((frame, run))
                })
            })
        })
}

/// The first picture of a board that can be a movie.
fn opening(board: &Board) -> Result<Frame, String> {
    board.validate()?;
    let first = board.frame(0, 0).ok_or_else(|| tr!("board-empty"))?;
    if !(1.0..=240.0).contains(&board.rate().as_f64()) {
        return Err(tr!("board-movie-rate"));
    }
    Ok(first)
}

fn settings(board: &Board, [width, height]: [u32; 2], sound: bool) -> MovieSettings {
    let mut settings = MovieSettings::new(width, height, 1);
    settings.rate = (board.rate().numerator(), board.rate().denominator());
    settings.sound = sound.then_some(sue_io::MovieSound {
        rate: anim::MIX_RATE,
        channels: 2,
    });
    settings
}

/// What plays under output frame `at`.
fn sound_under(
    score: &anim::storyboard::Score,
    settings: MovieSettings,
    at: usize,
    samples: &mut Vec<f32>,
) {
    let first = settings.sound_frames(at);
    let next = settings.sound_frames(at + 1);
    samples.resize((next - first) as usize * 2, 0.0);
    score.render(first, samples);
}

/// Whether an animatic can be an MP4 here. A browser's encoder works
/// between frames of the page, not in one go.
fn makes_mp4(sound: bool) -> bool {
    use sue_platform::movie;
    !cfg!(target_arch = "wasm32")
        && movie::mp4_available()
        && (!sound || movie::mp4_sound_available())
}

fn is_mp4(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
}

/// The animatic as a whole MP4, and whether it has sound.
async fn mp4(
    arena: &Arena,
    board: &Board,
    full: bool,
    sound: bool,
    steps: Steps<'_>,
) -> Result<(Vec<u8>, bool), String> {
    let mut previous = opening(board)?;
    let mut draw = drawing(arena, board, full)?;
    let mut tile = draw(previous)?;
    let score = if sound { board.score(arena) } else { None };
    let settings = settings(board, [tile.width(), tile.height()], score.is_some());
    let mut movie = sue_platform::movie::Mp4::begin(settings)
        .await
        .map_err(movie_error)?;
    let total = board.frames() as usize;
    let mut samples = Vec::new();
    let mut at = 0;
    for picture in held(board) {
        let (frame, run) = picture?;
        if frame != previous {
            steps.go_on()?;
            tile = draw(frame)?;
            previous = frame;
        }
        for _ in 0..run {
            steps.go_on()?;
            if let Some(score) = &score {
                sound_under(score, settings, at, &mut samples);
            }
            movie.add(&tile, &samples).await.map_err(movie_error)?;
            at += 1;
            steps.part(at, total, 0.94);
        }
    }
    steps.go_on()?;
    let bytes = movie.finish().await.map_err(movie_error)?;
    Ok((bytes, score.is_some()))
}

// Native exports stream into a temporary file. The web filesystem keeps
// the complete seekable output in memory, so it needs its own bound.
#[derive(Clone, Copy)]
enum Budget {
    Review,
    Web,
    Avi,
}

impl Budget {
    fn check(self, bytes: u64) -> Result<(), String> {
        match self {
            Self::Review if bytes > 48 * 1024 * 1024 => Err(tr!("board-movie-full")),
            Self::Web if bytes > 128 * 1024 * 1024 => Err(tr!("board-movie-web-limit")),
            Self::Avi if bytes > u64::from(u32::MAX) => Err(tr!("board-movie-avi-limit")),
            _ => Ok(()),
        }
    }
}

/// The animatic as an AVI, written as it is made.
fn avi(
    arena: &Arena,
    board: &Board,
    full: bool,
    sound: bool,
    steps: Steps<'_>,
    out: &mut dyn sue_platform::fs::SeekWriter,
) -> Result<(usize, bool), String> {
    steps.go_on()?;
    let mut previous = opening(board)?;
    let budget = if !full {
        Budget::Review
    } else if sue_platform::OsFamily::current() == sue_platform::OsFamily::Web {
        Budget::Web
    } else {
        Budget::Avi
    };
    let total = board.frames() as usize;
    let score = if sound { board.score(arena) } else { None };
    // Exact PCM, padding-independent headers and seek index. Check before
    // the first render, then charge each JPEG including its alignment.
    let mut encoded = if let Some(score) = &score {
        332 + score.samples() * 4 + 48 * total as u64
    } else {
        232 + 24 * total as u64
    };
    budget.check(encoded)?;
    let mut draw = drawing(arena, board, full)?;
    let quality = if full {
        sue_io::MovieQuality::High.jpeg_quality()
    } else {
        84
    };
    let mut jpeg = |frame| {
        let tile = draw(frame)?;
        let size = [tile.width(), tile.height()];
        Ok::<_, String>((sue_io::encode_jpeg(&tile, quality)?, size))
    };
    let (mut bytes, size) = jpeg(previous)?;
    let settings = settings(board, size, score.is_some());
    let error = |error: sue_io::MovieError| match error {
        sue_io::MovieError::AviFull => tr!("board-movie-avi-limit"),
        _ => error.to_string(),
    };
    let mut avi = MjpegAvi::stream(settings, out).map_err(error)?;
    let mut samples = Vec::new();
    for picture in held(board) {
        steps.go_on()?;
        let (frame, run) = picture?;
        if frame != previous {
            // The old JPEG can be large on a detailed 8K canvas.
            drop(bytes);
            let (next, own) = jpeg(frame)?;
            if own != size {
                return Err(unavailable());
            }
            bytes = next;
            previous = frame;
        }
        encoded += (bytes.len() + bytes.len() % 2) as u64 * u64::from(run);
        budget.check(encoded)?;
        for _ in 0..run {
            steps.go_on()?;
            if let Some(score) = &score {
                sound_under(score, settings, avi.frames(), &mut samples);
                avi.write_sound(&samples).map_err(error)?;
            }
            avi.push_jpeg(&bytes).map_err(error)?;
            steps.part(avi.frames(), total, 0.94);
        }
    }
    steps.go_on()?;
    let size = avi.finish_stream().map_err(error)?;
    debug_assert_eq!(size as u64, encoded);
    Ok((size, score.is_some()))
}

/// The animatic into `out`, as an MP4 or an AVI: its bytes, and whether it
/// has sound.
fn movie(
    arena: &Arena,
    board: &Board,
    [full, sound]: [bool; 2],
    as_mp4: bool,
    steps: Steps<'_>,
    out: &mut dyn sue_platform::fs::SeekWriter,
) -> Result<(usize, bool), String> {
    if !as_mp4 {
        return avi(arena, board, full, sound, steps, out);
    }
    let made = sue_platform::movie::now(mp4(arena, board, full, sound, steps));
    let (bytes, sound) = made.unwrap_or_else(|| Err(movie_error(sue_io::MovieError::NoEncoder)))?;
    out.write_all(&bytes).map_err(|error| error.to_string())?;
    Ok((bytes.len(), sound))
}

/// An export may finish long after the file was picked. Refuse to
/// replace a file that has been changed or created in the meantime.
fn stamp(path: &Path) -> Result<Option<(u64, Option<SystemTime>)>, String> {
    match sue_platform::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some((metadata.len(), metadata.modified()))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        _ => Err(tr!("board-file-changed")),
    }
}

impl SuePaint {
    /// Export a saved board on this thread, as an MP4 or a seekable AVI by
    /// the name of `target`. Full size uses the animation output frame or
    /// canvas. Review uses a 640 by 360 bounding box. Returns frames, bytes
    /// and whether the movie has audio.
    ///
    /// # Errors
    /// An invalid board, unsupported frame dimensions or rate, container
    /// or review limits, no MP4 encoder, a render failure or an output
    /// error.
    pub fn write_animatic(
        arena: &Arena,
        picture: EntityId,
        full: bool,
        sound: bool,
        target: &Path,
    ) -> Result<(usize, usize, bool), String> {
        let board = Board::open(arena, picture)?;
        let mut result = (0, false);
        sue_platform::fs::write_atomic_seekable(target, |out| {
            result = movie(
                arena,
                &board,
                [full, sound],
                is_mp4(target),
                Steps::NOW,
                out,
            )
            .map_err(std::io::Error::other)?;
            Ok(())
        })
        .map_err(|error| error.to_string())?;
        Ok((board.frames() as usize, result.0, result.1))
    }

    pub(super) fn pick_board_export(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        movie: bool,
        full: bool,
    ) {
        let Ok(page) = cx.world.arena.get_by_id(picture) else {
            return;
        };
        self.anim_ui.board.pending = Some(Pending {
            picture,
            revision: page.revision(),
            movie,
            full,
            sound: !self.anim_ui.board.silent,
        });
        let (purpose, title, name) = if movie && full {
            (
                "anim-board-movie",
                tr!("board-movie-full-size"),
                "animatic-full",
            )
        } else if movie {
            ("anim-board-movie", tr!("board-movie"), "animatic")
        } else {
            ("anim-board-pdf", tr!("board-sheet"), "storyboard")
        };
        // The first one is what a name without an ending becomes.
        let endings: &[&str] = if !movie {
            &["pdf"]
        } else if makes_mp4(!self.anim_ui.board.silent) {
            &["mp4", "avi"]
        } else {
            &["avi"]
        };
        let types = endings
            .iter()
            .map(|ending| FileType::new(&ending.to_uppercase(), &[ending]));
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(sue_wm::AppletId::new(crate::ID).expect("valid applet id")),
                purpose,
                &title,
                &format!("{name}.{}", endings[0]),
            )
            .types(types.collect())
            .starting_in(self.last_dir.clone()),
        ));
    }

    pub(crate) fn write_board(&mut self, cx: &mut AppletContext<'_>, path: &Path, is_movie: bool) {
        let Some(pending) = self.anim_ui.board.pending.take() else {
            return;
        };
        let arena = &cx.world.arena;
        if self.picture() != Some(pending.picture)
            || pending.movie != is_movie
            || !arena
                .get_by_id(pending.picture)
                .is_ok_and(|page| page.revision() == pending.revision)
        {
            cx.fail(tr!("board-changed"));
            return;
        }
        let expected: &[&str] = if !is_movie {
            &["pdf"]
        } else if makes_mp4(pending.sound) {
            &["mp4", "avi"]
        } else {
            &["avi"]
        };
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| expected.iter().any(|e| ext.eq_ignore_ascii_case(e)))
        {
            cx.fail(tr!("board-extension", extension = expected.join(", .")));
            return;
        }
        let snapshot = match stamp(path) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let board = match Board::open(arena, pending.picture) {
            Ok(board) if !board.panels.is_empty() => board,
            _ => {
                cx.fail(tr!("board-empty"));
                return;
            }
        };
        // Raster storage is shared until the artist changes it.
        let arena = arena.clone();
        let target = path.to_path_buf();
        let kind = if is_movie { What::Movie } else { What::Book };
        self.run_export(cx, kind, path, move |steps| {
            let mut count = 0;
            let mut size = 0;
            sue_platform::fs::write_atomic_seekable(&target, |out| {
                let error = std::io::Error::other;
                if is_movie {
                    count = board.frames() as usize;
                    let how = [pending.full, pending.sound];
                    size = movie(&arena, &board, how, is_mp4(&target), steps, out)
                        .map_err(error)?
                        .0;
                } else {
                    count = board.panels.len().div_ceil(sheet::CARDS);
                    size = sheet::pdf(&arena, &board, steps, out).map_err(error)?;
                }
                steps.set(0.99);
                before_writing(&target, steps).map_err(error)?;
                if stamp(&target).map_err(error)? != snapshot {
                    return Err(error(tr!("board-file-changed")));
                }
                steps.go_on().map_err(error)
            })
            .map_err(|error| error.to_string())?;
            Ok(Done {
                frames: count,
                bytes: size,
                files: 1,
            })
        });
    }
}

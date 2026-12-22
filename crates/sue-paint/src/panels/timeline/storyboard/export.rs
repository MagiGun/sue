//! Cancellable exports from a shared raster snapshot. Held movie frames
//! reuse the compressed JPEG. A contact sheet samples just its panels.

mod sheet;

use super::*;
use crate::anim::storyboard::Frame;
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
    sound: bool,
}

fn unavailable() -> String {
    tr!("board-render-failed")
}

fn jpeg(arena: &Arena, frame: Frame) -> Result<(Vec<u8>, [u32; 2]), String> {
    let (pixels, [width, height]) = frame.render(arena, [640, 360]).ok_or_else(unavailable)?;
    let tile = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
        .map_err(|_| unavailable())?;
    Ok((sue_io::encode_as(&tile, "jpg", 84, 1)?, [width, height]))
}

fn movie(
    arena: &Arena,
    board: &Board,
    sound: bool,
    steps: Steps<'_>,
    out: &mut dyn sue_platform::fs::SeekWriter,
) -> Result<usize, String> {
    board.validate()?;
    steps.go_on()?;
    let mut previous = board.frame(0, 0).ok_or_else(unavailable)?;
    let (mut bytes, [width, height]) = jpeg(arena, previous)?;
    let mut settings = MovieSettings::new(width, height, 1);
    settings.rate = (board.rate().numerator(), board.rate().denominator());
    let score = if sound { board.score(arena) } else { None };
    if score.is_some() {
        settings.sound = Some(sue_io::MovieSound {
            rate: anim::MIX_RATE,
            channels: 2,
        });
    }
    let error = |error: sue_io::MovieError| error.to_string();
    let mut avi = MjpegAvi::stream(settings, out).map_err(error)?;
    let total = board.frames() as usize;
    // Review files have their own small budget. Include the audio stream,
    // the per-chunk framing, index entries and the container headers.
    const LIMIT: u64 = 48 * 1024 * 1024;
    let mut encoded = if let Some(score) = &score {
        332 + score.samples().saturating_mul(4) + 48 * total as u64
    } else {
        232 + 24 * total as u64
    };
    if encoded > LIMIT {
        return Err(tr!("board-movie-full"));
    }
    let mut samples = Vec::new();
    for (index, panel) in board.panels.iter().enumerate() {
        for local in 0..panel.duration {
            steps.go_on()?;
            let frame = board.frame(index, local).ok_or_else(unavailable)?;
            if frame != previous {
                let (next, size) = jpeg(arena, frame)?;
                if size != [width, height] {
                    return Err(unavailable());
                }
                bytes = next;
                previous = frame;
            }
            encoded += (bytes.len() + bytes.len() % 2) as u64;
            if encoded > LIMIT {
                return Err(tr!("board-movie-full"));
            }
            if let Some(score) = &score {
                let first = settings.sound_frames(avi.frames());
                let next = settings.sound_frames(avi.frames() + 1);
                samples.resize((next - first) as usize * 2, 0.0);
                score.render(first, &mut samples);
                avi.write_sound(&samples).map_err(error)?;
            }
            avi.push_jpeg(&bytes).map_err(error)?;
            steps.part(avi.frames(), total, 0.94);
        }
    }
    steps.go_on()?;
    avi.finish_stream().map_err(error)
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
    pub(super) fn pick_board_export(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        movie: bool,
    ) {
        let Ok(page) = cx.world.arena.get_by_id(picture) else {
            return;
        };
        self.anim_ui.board.pending = Some(Pending {
            picture,
            revision: page.revision(),
            movie,
            sound: !self.anim_ui.board.silent,
        });
        let (purpose, title, extension, name) = if movie {
            ("anim-board-avi", tr!("board-movie"), "avi", "animatic.avi")
        } else {
            (
                "anim-board-pdf",
                tr!("board-sheet"),
                "pdf",
                "storyboard.pdf",
            )
        };
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(sue_wm::AppletId::new(crate::ID).expect("valid applet id")),
                purpose,
                &title,
                name,
            )
            .types(vec![FileType::new(&extension.to_uppercase(), &[extension])])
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
        let expected = if is_movie { "avi" } else { "pdf" };
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
        {
            cx.fail(tr!("board-extension", extension = expected));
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
                    size = movie(&arena, &board, pending.sound, steps, out).map_err(error)?;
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

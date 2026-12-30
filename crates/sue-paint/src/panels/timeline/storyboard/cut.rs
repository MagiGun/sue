//! The storyboard to an editing program and back: Export Edit List writes
//! the shots, the sounds and a list of them, Import Edit List shows what
//! a revised list would change before it is one undo step.

use std::io::Error;
use std::path::{Path, PathBuf};

use sue_core::{ComponentKind, RasterTile2D};
use sue_io::cut::{self, CutError, MAX_CUT_BYTES, Media};
use sue_io::zip::ZipWriter;
use sue_io::{MovieFormat, MovieSettings, SampleDepth};
use sue_platform::fs;
use sue_wm::ui::{self as wm_ui, TextRole};
use sue_wm::{FilePick, FileType, ShellRequest, Theme};

use super::*;
use crate::anim::storyboard::exchange::{self, Revision, Sent};
use crate::dialogs::Outcome;
use crate::panels::timeline::forms::archive_required;
use crate::studio::exports::{Done, Staged, Steps, What, before_writing, cannot, write_whole};

#[cfg(test)]
mod tests;

/// What the shots are written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shots {
    Movie(MovieFormat),
    Pictures,
    /// Only the list, without any files.
    None,
}

impl Shots {
    fn choices() -> Vec<Self> {
        // A browser's own encoder answers later than the list is written.
        let late =
            |format: &MovieFormat| cfg!(target_arch = "wasm32") && *format == MovieFormat::Mp4H264;
        let movies = sue_platform::movie::formats().into_iter();
        let movies = movies.filter(|format| !late(format)).map(Self::Movie);
        movies.chain([Self::Pictures, Self::None]).collect()
    }

    fn name(self) -> String {
        match self {
            Self::Movie(format) => tr!(
                "cut-media-movies",
                format = sue_lang::translate("io", format.name())
            ),
            Self::Pictures => tr!("cut-media-png"),
            Self::None => tr!("cut-media-none"),
        }
    }
}

/// What the last export was, to begin the next one with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Choice {
    edl: bool,
    shots: Option<Shots>,
}

impl Choice {
    const FIRST: Self = Self {
        edl: false,
        shots: None,
    };

    fn shots(self) -> Shots {
        self.shots.unwrap_or_else(|| Shots::choices()[0])
    }

    /// The extension of the file that is picked.
    fn extension(self) -> &'static str {
        if self.shots() != Shots::None && archive_required() {
            "zip"
        } else if self.edl {
            "edl"
        } else {
            "otio"
        }
    }
}

/// The lists' part of the storyboard's state.
#[derive(Default)]
pub(super) struct Lists {
    last: Option<Choice>,
    /// The picture and its revision when the file was asked for.
    pending: Option<(EntityId, u64, Choice)>,
}

fn told(error: CutError, board: &Board) -> String {
    match error {
        CutError::TooLarge => tr!("cut-too-large"),
        CutError::NotAList => tr!("cut-not-a-list"),
        CutError::Damaged => tr!("cut-damaged"),
        CutError::Empty => tr!("cut-empty"),
        CutError::Rate => tr!(
            "cut-bad-rate",
            rate = exchange::shown_rate(board.list_rate().0)
        ),
    }
}

fn heading(ui: &mut egui::Ui, theme: &Theme, text: &str) {
    ui.add_space(theme.space(wm_ui::Space::P8));
    ui.label(
        egui::RichText::new(text)
            .font(theme.text_font(TextRole::BodyStrong))
            .color(theme.text),
    );
}

fn lines(ui: &mut egui::Ui, theme: &Theme, lines: &[String]) {
    for line in lines {
        ui.add(
            egui::Label::new(
                egui::RichText::new(line)
                    .font(theme.text_font(TextRole::Body))
                    .color(theme.text_muted()),
            )
            .wrap(),
        );
    }
}

/// Export Edit List.
#[derive(Clone, Debug)]
pub(crate) struct ExportForm {
    choice: Choice,
    counts: String,
    /// That the list runs at a multiple of the board's rate.
    held: Option<String>,
    /// The picture has no storyboard: its timeline is sent.
    from_timeline: bool,
    lost: Vec<String>,
    /// What an EDL leaves out besides, or why there can be none.
    edl: Result<Vec<String>, String>,
}

impl ExportForm {
    fn new(board: &Board, sent: &Sent, from_timeline: bool, choice: Choice) -> Self {
        let sounds: usize = sent.cut.tracks.iter().map(|track| track.sounds.len()).sum();
        let edl = match cut::write_edl(&sent.cut) {
            Ok((_, unread)) => Ok(unread.iter().map(exchange::told).collect()),
            Err(_) => Err(tr!(
                "cut-edl-rate",
                rate = exchange::shown_rate(board.rate())
            )),
        };
        Self {
            choice,
            counts: tr!(
                "cut-counts",
                shots = board.panels.len(),
                sounds = sounds,
                frames = board.frames() * sent.held,
                rate = exchange::shown_rate(sent.cut.rate)
            ),
            held: (sent.held > 1).then(|| {
                tr!(
                    "cut-held",
                    rate = exchange::shown_rate(board.rate()),
                    count = sent.held
                )
            }),
            from_timeline,
            lost: sent.lost.clone(),
            edl,
        }
    }

    pub(crate) fn ui(&mut self, ui: &mut egui::Ui, theme: &Theme) -> Outcome {
        wm_ui::form_grid(ui, "cut-export", theme, |grid| {
            grid.row(&tr!("cut-format"), |ui| {
                let names = [tr!("cut-otio"), tr!("cut-edl")];
                let mut index = usize::from(self.choice.edl);
                wm_ui::dropdown("cut-format", &mut index, &names)
                    .width(ui.available_width())
                    .show(ui, theme);
                self.choice.edl = index == 1;
            });
            grid.row(&tr!("cut-media"), |ui| {
                let choices = Shots::choices();
                let names: Vec<String> = choices.iter().map(|shots| shots.name()).collect();
                let now = self.choice.shots();
                let mut index = choices.iter().position(|shots| *shots == now).unwrap_or(0);
                wm_ui::dropdown("cut-media", &mut index, &names)
                    .width(ui.available_width())
                    .show(ui, theme);
                self.choice.shots = Some(choices[index]);
            });
        });
        view::caption(ui, theme, &self.counts);
        if let Some(held) = &self.held {
            view::caption(ui, theme, held);
        }
        if self.from_timeline {
            view::caption(ui, theme, &tr!("cut-from-timeline"));
        }
        if self.choice.shots() == Shots::None {
            view::caption(ui, theme, &tr!("cut-media-names"));
        } else if archive_required() {
            view::caption(ui, theme, &tr!("cut-media-zip"));
        } else {
            view::caption(ui, theme, &tr!("cut-media-folder"));
        }
        let mut lost = self.lost.clone();
        if self.choice.edl {
            match &self.edl {
                Ok(more) => lost.extend(more.iter().cloned()),
                Err(why) => {
                    ui.label(egui::RichText::new(why).color(theme.warning()));
                    return Outcome::Invalid;
                }
            }
        }
        if !lost.is_empty() {
            heading(ui, theme, &tr!("cut-stays"));
            lines(ui, theme, &lost);
        }
        Outcome::Open
    }
}

/// Import Edit List: what a list would change.
#[derive(Clone, Debug)]
pub(crate) struct Review {
    file: String,
    revision: Revision,
}

impl Review {
    /// Whether there is anything to accept.
    pub(crate) fn changes(&self) -> bool {
        !self.revision.changes.is_empty()
    }

    pub(crate) fn ui(&self, ui: &mut egui::Ui, theme: &Theme) {
        view::caption(ui, theme, &self.file);
        if self.changes() {
            heading(ui, theme, &tr!("cut-review"));
            lines(ui, theme, &self.revision.changes);
        } else {
            heading(ui, theme, &tr!("cut-review-none"));
        }
        if !self.revision.lost.is_empty() {
            heading(ui, theme, &tr!("cut-review-lost"));
            lines(ui, theme, &self.revision.lost);
        }
    }
}

/// Where the files of an export go: into a folder beside the list, or
/// with the list into one ZIP where the system hands out a single file.
enum Place<'a> {
    Folder(PathBuf, Staged),
    Zip(&'a mut dyn std::io::Write, ZipWriter, usize),
}

impl Place<'_> {
    /// Writes `media`, named with `/` between folders.
    fn put(&mut self, media: &str, bytes: &[u8]) -> Result<(), String> {
        match self {
            Self::Folder(folder, staged) => {
                let path = folder.join(media);
                if let Some(folder) = path.parent() {
                    staged.folder(folder)?;
                }
                staged.write_new(&path, bytes)
            }
            Self::Zip(out, zip, total) => {
                let limit = if sue_platform::OsFamily::current() == sue_platform::OsFamily::Web {
                    128 << 20
                } else {
                    u32::MAX as usize - 1
                };
                *total = total
                    .saturating_add(76 + 2 * media.len())
                    .saturating_add(bytes.len());
                if *total > limit {
                    return Err(tr!("animation-zip-limit"));
                }
                zip.add(media, bytes, true);
                zip.drain_to(*out)?;
                Ok(())
            }
        }
    }
}

/// How the list names the files.
struct Named {
    /// The folder of the media as the list has it.
    base: String,
}

impl Named {
    fn file(&self, media: &str, length: f64) -> Option<Media> {
        Some(Media::File {
            path: format!("{}/{media}", self.base),
            length,
        })
    }
}

fn unavailable() -> String {
    tr!("board-render-failed")
}

/// Takes a file of the media under its name.
type Put<'a> = &'a mut dyn FnMut(&str, &[u8]) -> Result<(), String>;

/// Every shot, then every recording, through `put`. The list names them.
fn write_media(
    arena: &Arena,
    board: &Board,
    sent: &mut Sent,
    shots: Shots,
    named: &Named,
    steps: Steps<'_>,
    put: Put<'_>,
) -> Result<usize, String> {
    let (size, mut render) = board
        .full_renderer(arena)
        .ok_or_else(|| tr!("board-movie-size"))?;
    let mut files = 0;
    let total: usize = board.panels.iter().map(|p| p.duration as usize).sum();
    let mut made = 0;
    for (index, panel) in board.panels.iter().enumerate() {
        let stem = board.file_stem(index);
        // A held drawing is drawn once.
        let mut last: Option<(anim::storyboard::Frame, RasterTile2D)> = None;
        let mut each = |use_it: &mut dyn FnMut(&RasterTile2D, bool) -> Result<(), String>| {
            for local in 0..panel.duration {
                steps.go_on()?;
                steps.part(made, total, 0.9);
                made += 1;
                let frame = board.own_frame(index, local).ok_or_else(unavailable)?;
                let same = last.as_ref().is_some_and(|(was, _)| *was == frame);
                if !same {
                    last = Some((frame, render(frame).ok_or_else(unavailable)?));
                }
                if let Some((_, tile)) = &last {
                    use_it(tile, same)?;
                }
            }
            Ok::<(), String>(())
        };
        let held = sent.held;
        let rate = sent.cut.rate;
        let length = sent.cut.shots[index].length;
        sent.cut.shots[index].media = match shots {
            Shots::Movie(format) => {
                let mut settings = MovieSettings::new(size[0], size[1], 1);
                settings.rate = (rate.numerator(), rate.denominator());
                let error = |error: sue_io::MovieError| match error {
                    sue_io::MovieError::Encoder(detail) => detail,
                    _ => sue_lang::translate("io", error.text()),
                };
                let mut movie = sue_platform::movie::open(format, settings).map_err(error)?;
                each(&mut |tile, _| {
                    (0..held).try_for_each(|_| movie.push_frame(tile).map_err(error))
                })?;
                let name = format!("{stem}.{}", format.extension());
                put(&name, &movie.finish().map_err(error)?)?;
                files += 1;
                named.file(&name, f64::from(length))
            }
            Shots::Pictures => {
                let digits = length.to_string().len().max(4);
                let prefix = format!("{}_", board.picture_stem(index));
                let mut number = 0;
                let mut bytes = Vec::new();
                each(&mut |tile, same| {
                    if !same {
                        bytes = sue_io::encode_png(tile)?;
                    }
                    for _ in 0..held {
                        number += 1;
                        put(&format!("{stem}/{prefix}{number:0digits$}.png"), &bytes)?;
                    }
                    Ok(())
                })?;
                files += number;
                Some(Media::Pictures {
                    folder: format!("{}/{stem}", named.base),
                    prefix,
                    digits: digits as u8,
                    suffix: ".png".to_owned(),
                    count: length,
                })
            }
            Shots::None => None,
        };
    }
    for (id, name) in &sent.recordings {
        steps.go_on()?;
        let pcm = arena
            .get_by_id(*id)
            .ok()
            .and_then(|entity| entity.component(ComponentKind::PCMFloat1D))
            .and_then(|component| component.as_pcm())
            .ok_or_else(unavailable)?;
        // Whole numbers end at full scale.
        let loud = pcm.samples().iter().any(|sample| sample.abs() > 1.0);
        let depth = if loud {
            SampleDepth::Float32
        } else {
            SampleDepth::Int24
        };
        put(name, &sue_io::encode_wav_as(pcm, depth))?;
        files += 1;
    }
    for sound in sent.cut.tracks.iter_mut().flat_map(|row| &mut row.sounds) {
        if let Some(Media::File { path, length }) = &sound.media {
            sound.media = named.file(path, *length);
        }
    }
    Ok(files)
}

fn list(sent: &Sent, edl: bool, board: &Board) -> Result<String, String> {
    if edl {
        cut::write_edl(&sent.cut)
            .map(|(text, _)| text)
            .map_err(|error| told(error, board))
    } else {
        Ok(cut::write_otio(&sent.cut))
    }
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
}

/// The folder for the media of the list at `path`: a new one, so that a
/// later export never writes over the files of an earlier one.
fn media_folder(path: &Path) -> PathBuf {
    let stem = stem_of(path);
    let mut folder = path.with_file_name(format!("{stem} Media"));
    let mut number = 2;
    while fs::exists(&folder) {
        folder = path.with_file_name(format!("{stem} Media {number}"));
        number += 1;
    }
    folder
}

/// Writes the board's list to `path`, and its media with it.
fn write(
    arena: &Arena,
    board: &Board,
    choice: Choice,
    path: &Path,
    steps: Steps<'_>,
) -> Result<Done, String> {
    let mut sent = board.to_cut(arena, &stem_of(path))?;
    let shots = choice.shots();
    if shots == Shots::None {
        for sound in sent.cut.tracks.iter_mut().flat_map(|row| &mut row.sounds) {
            sound.media = None;
        }
        write_whole(path, list(&sent, choice.edl, board)?.as_bytes(), steps)?;
        return Ok(Done {
            files: 1,
            ..Done::default()
        });
    }
    if archive_required() {
        return write_zip(arena, board, sent, choice, path, steps);
    }
    let folder = media_folder(path);
    let named = Named {
        base: folder.to_string_lossy().replace('\\', "/"),
    };
    let mut place = Place::Folder(folder.clone(), Staged::default());
    let files = write_media(
        arena,
        board,
        &mut sent,
        shots,
        &named,
        steps,
        &mut |name, bytes| place.put(name, bytes),
    )?;
    let text = list(&sent, choice.edl, board)?;
    if let Place::Folder(_, staged) = place {
        staged.finish_new(path, steps)?;
    }
    if let Err(error) = write_whole(path, text.as_bytes(), steps) {
        // The folder is this export's own.
        let _ = fs::remove_dir_all(&folder);
        return Err(error);
    }
    Ok(Done {
        files: files + 1,
        ..Done::default()
    })
}

/// The list and its media in one file.
fn write_zip(
    arena: &Arena,
    board: &Board,
    mut sent: Sent,
    choice: Choice,
    path: &Path,
    steps: Steps<'_>,
) -> Result<Done, String> {
    let stem = stem_of(path);
    let named = Named {
        base: format!("{stem} Media"),
    };
    let mut bytes = 0;
    fs::write_atomic_with(path, |out| {
        let mut place = Place::Zip(out, ZipWriter::new(), 22);
        let base = named.base.clone();
        write_media(
            arena,
            board,
            &mut sent,
            choice.shots(),
            &named,
            steps,
            &mut |name, bytes| place.put(&format!("{base}/{name}"), bytes),
        )
        .map_err(Error::other)?;
        let text = list(&sent, choice.edl, board).map_err(Error::other)?;
        let ending = if choice.edl { "edl" } else { "otio" };
        place
            .put(&format!("{stem}.{ending}"), text.as_bytes())
            .map_err(Error::other)?;
        if let Place::Zip(out, zip, _) = place {
            bytes = zip.finish_to(out).map_err(Error::other)?;
        }
        before_writing(path, steps).map_err(Error::other)
    })
    .map_err(|error| cannot(&error.to_string()))?;
    Ok(Done {
        files: 1,
        bytes,
        ..Done::default()
    })
}

/// A list of either format, told apart by what is in it.
fn read(bytes: &[u8], board: &Board) -> Result<(cut::Cut, Vec<cut::Unread>), String> {
    let text = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let json = text.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{');
    if json {
        cut::read_otio(bytes, &board.knows())
    } else {
        cut::read_edl(bytes, board.list_rate().0, &board.knows())
    }
    .map_err(|error| told(error, board))
}

impl SuePaint {
    /// Writes a picture's storyboard, or its timeline, as an edit list
    /// with its shots and sounds beside it, on this thread. `movie` is
    /// how the shots are written, pictures without one.
    ///
    /// # Errors
    /// A storyboard that needs repair, frames that cannot be drawn or
    /// files that cannot be written.
    pub fn write_edit_list(
        arena: &Arena,
        picture: EntityId,
        edl: bool,
        movie: Option<MovieFormat>,
        path: &Path,
    ) -> Result<usize, String> {
        let choice = Choice {
            edl,
            shots: Some(movie.map_or(Shots::Pictures, Shots::Movie)),
        };
        let board = Board::of_film(arena, picture)?;
        write(arena, &board, choice, path, Steps::NOW).map(|done| done.files)
    }

    /// Export Edit List: asks for the format.
    pub(super) fn ask_cut_export(&mut self, cx: &AppletContext<'_>) -> Result<(), String> {
        let picture = self.picture().ok_or_else(|| tr!("board-changed"))?;
        let arena = &cx.world.arena;
        let from_timeline = Board::open(arena, picture)?.panels.is_empty();
        let board = Board::of_film(arena, picture)?;
        let sent = board.to_cut(arena, "")?;
        let choice = self.anim_ui.board.lists.last.unwrap_or(Choice::FIRST);
        let form = ExportForm::new(&board, &sent, from_timeline, choice);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::CutExport(Box::new(
            form,
        )))));
        Ok(())
    }

    /// Export: asks for the file.
    pub(crate) fn cut_export_ok(&mut self, cx: &mut AppletContext<'_>, form: &ExportForm) {
        let choice = form.choice;
        let Some(picture) = self.picture() else {
            return;
        };
        let Ok(page) = cx.world.arena.get_by_id(picture) else {
            return;
        };
        self.anim_ui.board.lists = Lists {
            last: Some(choice),
            pending: Some((picture, page.revision(), choice)),
        };
        let extension = choice.extension();
        let name = format!("{}.{extension}", page.name());
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                Some(sue_wm::AppletId::new(crate::ID).expect("valid applet id")),
                "anim-cut-write",
                &tr!("cut-export-title"),
                &name,
            )
            .types(vec![FileType::new(&extension.to_uppercase(), &[extension])])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Writes the list to the file picked, in the background.
    pub(crate) fn write_cut(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((picture, revision, choice)) = self.anim_ui.board.lists.pending.take() else {
            return;
        };
        let arena = &cx.world.arena;
        if self.picture() != Some(picture)
            || !arena
                .get_by_id(picture)
                .is_ok_and(|page| page.revision() == revision)
        {
            cx.fail(tr!("board-changed"));
            return;
        }
        let expected = choice.extension();
        if !path
            .extension()
            .is_some_and(|ending| ending.eq_ignore_ascii_case(expected))
        {
            cx.fail(tr!("board-extension", extension = expected));
            return;
        }
        let board = match Board::of_film(arena, picture) {
            Ok(board) => board,
            Err(error) => {
                cx.fail(error);
                return;
            }
        };
        let arena = arena.clone();
        let target = path.to_path_buf();
        self.run_export(cx, What::Sequence, path, move |steps| {
            write(&arena, &board, choice, &target, steps)
        });
    }

    /// Import Edit List: asks for the file.
    pub(super) fn ask_cut_import(&self, cx: &mut AppletContext<'_>) {
        cx.request(ShellRequest::PickFile(
            FilePick::open(
                Some(sue_wm::AppletId::new(crate::ID).expect("valid applet id")),
                "anim-cut-read",
                &tr!("cut-import-title"),
            )
            .types(vec![FileType::new(&tr!("cut-file"), &["otio", "edl"])])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Shows what the list in the file picked would change.
    pub(crate) fn read_cut(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        match self.review_cut(&cx.world.arena, path) {
            Ok(review) => {
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::CutReview(Box::new(
                    review,
                )))));
            }
            Err(error) => cx.fail(error),
        }
    }

    fn review_cut(&mut self, arena: &Arena, path: &Path) -> Result<Review, String> {
        let picture = self.picture().ok_or_else(|| tr!("board-changed"))?;
        if let Some(folder) = path.parent() {
            self.last_dir = Some(folder.to_path_buf());
        }
        let board = Board::of_film(arena, picture)?;
        let size = fs::metadata(path).map_err(|error| error.to_string())?.len();
        if size > MAX_CUT_BYTES as u64 {
            return Err(tr!("cut-too-large"));
        }
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        let (cut, unread) = read(&bytes, &board)?;
        Ok(Review {
            file: path
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            revision: board.revise(arena, &cut, &unread)?,
        })
    }

    /// Change Storyboard: one undo step, then the storyboard as it is now.
    pub(crate) fn cut_review_ok(&mut self, cx: &mut AppletContext<'_>, review: &Review) {
        if !review.changes() {
            return;
        }
        let board = &review.revision.board;
        if self.picture() != Some(board.picture()) {
            cx.fail(tr!("board-changed"));
            return;
        }
        match board.edit(&cx.world.arena, None) {
            Ok(Some(edit)) => {
                if Self::apply(cx, edit) {
                    self.anim_ui.board.visited = Some((board.picture(), 0));
                    self.storyboard_command(cx, "anim.storyboard");
                }
            }
            Ok(None) => {}
            Err(error) => cx.fail(error),
        }
    }
}

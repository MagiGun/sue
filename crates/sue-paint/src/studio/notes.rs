//! Review notes in the studio: the note picked, drawing on it, sending a
//! copy for review and taking in one that came back. The notes themselves
//! are [`crate::review`]'s, the list is `panels/review.rs`.

use std::path::Path;

use sue_core::{Arena, EntityId, NodeId, ReversibleTransaction, SueFile};
use sue_model::picture::{self, LayerKind, LayerStyle};
use sue_wm::{AppletContext, AppletId, FilePick, FileType, ShellRequest};

use super::exports::{Done, Staged, What};
use super::{ID, SuePaint};
use crate::dock::Palette;
use crate::review::{self, By, Limits, Note};
use crate::tools::Tool;
use crate::{doc, story};

/// The pick that says where the copy for review goes.
pub(crate) const SEND: &str = "review-out";

/// What the Review palette keeps between frames. Nothing of it is in the
/// document.
#[derive(Debug, Default)]
pub(crate) struct ReviewNotes {
    /// The note picked: its drawing shows over the canvas.
    pub picked: Option<EntityId>,
    /// The note being drawn on.
    marking: Option<Marking>,
    /// The picked note's text while it is typed.
    pub text: Option<(EntityId, String)>,
    /// The answer being typed.
    pub reply: String,
    /// The picked note's text takes the keyboard in the next frame.
    pub focus: bool,
}

/// A note being drawn on: until Done, the pen goes to its sheet.
#[derive(Clone, Copy, Debug)]
struct Marking {
    note: EntityId,
    sheet: EntityId,
    picture: EntityId,
    /// The undo history before its sheet was opened.
    from: NodeId,
}

/// The tools that draw on a note.
const fn marks(tool: Tool) -> bool {
    matches!(
        tool,
        Tool::Pen | Tool::Pencil | Tool::Brush | Tool::Airbrush | Tool::Eraser | Tool::Decoration
    )
}

/// `true` for a project file that is a copy made for review.
fn is_review_file(path: &Path) -> Option<Vec<EntityId>> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sue"))
    {
        return None;
    }
    let mut file = std::io::BufReader::new(sue_platform::fs::open(path).ok()?);
    let directory = SueFile::scan(&mut file).ok()?;
    let meta = directory.chunk(sue_core::file::META)?;
    let chunk = sue_core::file::Directory::read(&mut file, meta).ok()?;
    let mut only = SueFile::new();
    only.set(chunk);
    let pictures = review::copied_pictures(&only.meta().ok()?);
    (!pictures.is_empty()).then_some(pictures)
}

impl SuePaint {
    /// The pages whose notes the palette lists, in order: a story's, else
    /// the picture.
    pub(crate) fn review_pages(&self, arena: &Arena) -> Vec<EntityId> {
        self.story_here(arena).map_or_else(
            || self.picture().into_iter().collect(),
            |(_, pages, _)| pages,
        )
    }

    /// `true` while the pen draws on a note.
    pub(crate) fn marking(&self) -> bool {
        self.notes
            .marking
            .is_some_and(|marking| self.picture() == Some(marking.picture))
    }

    /// The note drawn on as the layer a pen draws on, while it is.
    pub(crate) fn marked_sheet(&self, arena: &Arena) -> Option<doc::LayerInfo> {
        let marking = self.notes.marking.filter(|_| self.marking())?;
        let sheet = arena.get_by_id(marking.sheet).ok()?;
        Some(doc::LayerInfo {
            id: marking.sheet,
            name: sheet.name().to_owned(),
            kind: LayerKind::Raster,
            style: LayerStyle::of(sheet),
            locked: false,
            alpha_locked: false,
            revision: sheet.revision(),
            order: sue_core::OrderKey::default(),
        })
    }

    /// Whether `tool` may not be used now, as a note is being drawn on;
    /// says so.
    pub(crate) fn refuse_marking(&self, tool: Tool, cx: &mut AppletContext<'_>) -> bool {
        let refused = self.marking()
            && !marks(tool)
            && !matches!(tool, Tool::Hand | Tool::Zoom | Tool::Eyedropper);
        if refused {
            cx.fail(tr!("review-finish-drawing"));
        }
        refused
    }

    /// The drawing the canvas shows now: the picked note's, on the frames
    /// its drawing is held for, while nothing plays.
    pub(crate) fn review_shown(&self, arena: &Arena) -> Option<EntityId> {
        let id = self.notes.picked?;
        let doc = self.doc()?;
        if doc.playing.is_some()
            || review::picture_of(arena, id) != Some(doc.picture)
            || !review::shows_at(arena, doc.picture, id, doc.frame)
        {
            return None;
        }
        review::sheet_of(arena, id)
    }

    /// Each frame: lets go of a note that is gone, and of the pen on one
    /// that no longer shows.
    pub(crate) fn follow_notes(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let gone = |id: EntityId| review::picture_of(arena, id).is_none();
        if self.notes.picked.is_some_and(gone) {
            self.notes.picked = None;
            self.notes.reply.clear();
        }
        if self.notes.text.as_ref().is_some_and(|(id, _)| gone(*id)) {
            self.notes.text = None;
        }
        let Some(marking) = self.notes.marking else {
            return;
        };
        // Undone past its beginning, or the canvas got another size.
        let size = arena
            .get_by_id(marking.picture)
            .ok()
            .and_then(picture::size);
        let whole = doc::raster(arena, marking.sheet)
            .is_some_and(|sheet| Some([sheet.width(), sheet.height()]) == size);
        if !whole {
            self.engine_settle(cx);
            self.notes.marking = None;
            return;
        }
        if self.notes.picked != Some(marking.note)
            || self.review_shown(arena) != Some(marking.sheet)
        {
            self.finish_marks(cx);
        }
    }

    /// The person at this Sue and the day, for what they write.
    fn signed(cx: &AppletContext<'_>) -> (String, String) {
        (
            sue_wm::person(cx.rice()),
            sue_wm::date_of(sue_wm::unix_now()),
        )
    }

    /// Every change of the notes is one of its picture: it wants saving.
    fn notes_changed(&mut self, picture: EntityId) {
        self.clean.insert(picture, u64::MAX);
    }

    /// Puts a note on the frame or page shown, ready to be written.
    pub(crate) fn add_note(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_notes(cx);
        let Some(doc) = self.doc() else {
            return;
        };
        let (picture, frame, layer) = (doc.picture, doc.frame, doc.layer);
        let (author, date) = Self::signed(cx);
        let by = By {
            author: &author,
            date: &date,
        };
        let (edit, id) = review::add(&cx.world.arena, picture, frame, layer, by, "");
        if Self::apply(cx, edit) {
            self.notes_changed(picture);
            self.notes.picked = Some(id);
            self.notes.focus = true;
        }
    }

    /// Picks `note` and goes to its page and frame; picked already, lets
    /// it go.
    pub(crate) fn pick_note(&mut self, note: &Note, cx: &mut AppletContext<'_>) {
        self.finish_notes(cx);
        if self.notes.picked == Some(note.id) {
            self.notes.picked = None;
            return;
        }
        self.notes.picked = Some(note.id);
        if self.picture() != Some(note.picture) {
            self.go_to_page(cx, note.picture);
        }
        if let Some(frame) = note.frame {
            self.timeline_on = true;
            if let Some(doc) = self.doc_mut() {
                doc.playing = None;
            }
            self.go_to_frame(&cx.world.arena, i64::from(frame));
        }
    }

    /// Puts what was typed in a note into it, as one undo step.
    pub(crate) fn keep_note_text(&mut self, cx: &mut AppletContext<'_>) {
        let Some((id, text)) = self.notes.text.take() else {
            return;
        };
        let arena = &cx.world.arena;
        let Some(picture) = review::picture_of(arena, id) else {
            return;
        };
        if let Some(edit) = review::set_text(arena, id, text.trim_end())
            && Self::apply(cx, edit)
        {
            self.notes_changed(picture);
        }
    }

    /// Everything of the notes under way ends: the text typed is kept, the
    /// pen goes back to the picture.
    fn finish_notes(&mut self, cx: &mut AppletContext<'_>) {
        self.keep_note_text(cx);
        self.finish_marks(cx);
        self.notes.reply.clear();
    }

    /// Ticks a note off, or on again.
    pub(crate) fn set_note_done(&mut self, note: &Note, cx: &mut AppletContext<'_>) {
        if Self::apply(cx, review::set_done(&cx.world.arena, note.id, !note.done)) {
            self.notes_changed(note.picture);
        }
    }

    /// Takes a note away, with its drawing and answers.
    pub(crate) fn delete_note(&mut self, note: &Note, cx: &mut AppletContext<'_>) {
        self.finish_notes(cx);
        let edit = review::remove(&cx.world.arena, note.picture, note.id);
        if Self::apply(cx, edit) {
            self.notes_changed(note.picture);
            self.notes.picked = None;
        }
    }

    /// Adds the answer typed to the picked note.
    pub(crate) fn answer_note(&mut self, cx: &mut AppletContext<'_>) {
        let text = std::mem::take(&mut self.notes.reply);
        let text = text.trim();
        let Some(id) = self.notes.picked.filter(|_| !text.is_empty()) else {
            return;
        };
        let Some(picture) = review::picture_of(&cx.world.arena, id) else {
            return;
        };
        let (author, date) = Self::signed(cx);
        let by = By {
            author: &author,
            date: &date,
        };
        if Self::apply(cx, review::reply(&cx.world.arena, id, by, text)) {
            self.notes_changed(picture);
        }
    }

    /// Draw: the pen goes to the picked note's sheet from now on.
    pub(crate) fn start_marks(&mut self, cx: &mut AppletContext<'_>) {
        self.keep_note_text(cx);
        self.engine_settle(cx);
        let (Some(note), Some(picture)) = (self.notes.picked, self.picture()) else {
            return;
        };
        let from = cx.history.cursor();
        match review::open_sheet(&cx.world.arena, picture, note) {
            Ok((edit, sheet)) => {
                if Self::apply(cx, edit) {
                    self.notes.marking = Some(Marking {
                        note,
                        sheet,
                        picture,
                        from,
                    });
                    if !marks(self.toolbox.tool()) {
                        self.toolbox.pick(Tool::Pen);
                    }
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Done: the sheet is cut to what was drawn, together with the last
    /// stroke, so each undo takes one stroke back. With nothing drawn the
    /// history is as it was.
    pub(crate) fn finish_marks(&mut self, cx: &mut AppletContext<'_>) {
        if self.notes.marking.is_none() {
            return;
        }
        self.engine_settle(cx);
        let Some(marking) = self.notes.marking.take() else {
            return;
        };
        // Each canvas has a history of its own, and this one's is no
        // longer in hand: the sheet stays as it is, whole.
        if self.picture() != Some(marking.picture) {
            return;
        }
        let last = cx.history.cursor();
        let opened = cx.history.parent(last) == Some(marking.from);
        if opened {
            // Only the sheet was opened.
            for mut step in cx.history.take_since(marking.from).into_iter().rev() {
                if let Err(error) = step.revert(cx.world) {
                    cx.fail(crate::why(&error));
                }
            }
            return;
        }
        self.notes_changed(marking.picture);
        let Some(mut close) = review::close_sheet(&cx.world.arena, marking.note) else {
            return;
        };
        if let Err(error) = close.apply(&mut cx.world.arena) {
            cx.fail(crate::why(&error));
            return;
        }
        let close = sue_wm::ArenaEdit(close);
        let before = cx.history.parent(last).filter(|_| last != marking.from);
        let steps = before.map(|before| cx.history.take_since(before));
        match steps.filter(|steps| !steps.is_empty()) {
            Some(steps) => {
                let label = steps.first().map_or_else(String::new, |step| step.label());
                let mut batch = sue_wm::Batch::new(label);
                for step in steps {
                    batch.push(step);
                }
                batch.push(Box::new(close));
                cx.history.record(batch);
            }
            None => {
                cx.history.record(close);
            }
        }
    }

    /// Asks where the copy for review goes.
    pub(crate) fn ask_send_review(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_notes(cx);
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        let named = story::story_of(arena, picture).unwrap_or(picture);
        let name = arena
            .get_by_id(named)
            .map(|entity| entity.name().trim().to_owned())
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| tr!("picture"));
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                AppletId::new(ID).ok(),
                SEND,
                &tr!("review-send"),
                &format!("{}.sue", tr!("review-file-name", name = name)),
            )
            .types(vec![FileType::new(&tr!("review-file"), &["sue"])])
            .starting_in(self.last_dir.clone()),
        ));
    }

    /// Writes the copy for review to `path`: flat pictures and the notes.
    pub(crate) fn send_review(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(picture) = self.picture() else {
            return;
        };
        // The copy holds no layers: over a project it would be the end of
        // the drawing.
        if sue_platform::fs::exists(path) && is_review_file(path).is_none() {
            cx.fail(tr!("review-over-project"));
            return;
        }
        self.finish_notes(cx);
        let arena = cx.world.arena.clone();
        let start = path.to_path_buf();
        self.run_export(cx, What::Review, path, move |steps| {
            let file = review::copy(&arena, picture, Limits::default(), &mut |done, of| {
                steps.go_on()?;
                steps.part(done, of, 0.9);
                Ok(())
            })?;
            let bytes = file.to_bytes();
            let mut pending = Staged::default();
            pending.write(&start, &bytes)?;
            Ok(Done {
                bytes: bytes.len(),
                files: pending.finish(&start, steps)?,
                ..Done::default()
            })
        });
    }

    /// `true` for a copy for review of what is open here: opening it
    /// brings its notes in, instead of opening it in place of the project.
    pub(crate) fn is_our_review(&self, path: &Path) -> bool {
        let open = |id: &EntityId| {
            self.closed.contains(id) || self.docs.iter().any(|doc| doc.picture == *id)
        };
        !self.docs.is_empty()
            && is_review_file(path).is_some_and(|pictures| pictures.iter().any(open))
    }

    /// Brings the notes of the review copy at `path` in, as one undo step.
    pub(crate) fn take_review(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        self.finish_notes(cx);
        let read = sue_platform::fs::read(path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| SueFile::from_bytes(&bytes).map_err(|error| error.to_string()))
            .and_then(|file| {
                file.arena(&sue_model::registry())
                    .map_err(|error| error.to_string())
            });
        let from = match read {
            Ok(from) => from,
            Err(error) => {
                cx.fail(tr!(
                    "cannot-read",
                    path = path.display(),
                    error = crate::why(&error)
                ));
                return;
            }
        };
        let Some((edit, _)) = review::merge(&cx.world.arena, &from) else {
            cx.fail(tr!("review-not-of-this"));
            return;
        };
        if edit.is_empty() {
            cx.notify(tr!("review-nothing-new"));
        } else {
            let pages: Vec<EntityId> = from
                .iter()
                .map(|(_, entity)| entity.id())
                .filter(|id| cx.world.arena.get_by_id(*id).is_ok_and(picture::is_picture))
                .collect();
            if !Self::apply(cx, edit) {
                return;
            }
            for page in pages {
                self.notes_changed(page);
            }
        }
        self.show_palette(Palette::Review);
    }
}

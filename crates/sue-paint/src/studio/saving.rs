//! File, Save: where it writes each canvas and what it asks before writing.
//!
//! A canvas belongs to the Sue project and Save writes the project
//! (through the shell), unless it was opened from a file of another
//! format:
//!
//! - From a `.clip`: the first Save asks once whether to export back to
//!   that `.clip` or to keep working in a Sue project beside it, and
//!   never writes a file the person did not choose. Once answered, Save
//!   does that without asking about the path again. A conversion that
//!   changes the picture in Clip Studio still gets a review before writing.
//! - From a flat picture Sue writes (PNG, JPEG, ...): Save writes it back
//!   in its format, as Clip Studio Paint does. When the canvas has more
//!   than one layer by then, the first Save says the layers will be
//!   merged into the picture (the canvas keeps them) and asks.
//! - From an `.aseprite`, or saved as one: Save writes it back with its
//!   layers and frames. When something would not be in it as it is on the
//!   canvas, Save says what and asks, once for each answer.
//!
//! The window title names the file Save writes ([`SuePaint::save_title`]).

use std::path::{Path, PathBuf};

use sue_core::{Arena, EntityId, NodeId, PixelFormat};
use sue_model::picture::LayerKind;
use sue_wm::ui::{Answer, Dialog as UiDialog, Tone, confirm};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use super::SuePaint;
use crate::composite::RenderOptions;
use crate::doc;

/// The destination explicitly chosen for a canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SaveTarget {
    /// A canvas moved from an external file into the project.
    Project(PathBuf),
    /// The `.clip` it was opened from; Save has not asked yet.
    ClipAsk(PathBuf),
    /// That `.clip`: the person chose to export back to it.
    Clip(PathBuf),
    /// The flat picture it was opened from, in its format; `merge_ok`
    /// once the person said its layers may be merged into it.
    Picture { path: PathBuf, merge_ok: bool },
    /// An Aseprite file; `told` is what the person knows is not in it as
    /// it is on the canvas.
    Sprite { path: PathBuf, told: String },
}

impl SaveTarget {
    /// The file Save writes, or asks about.
    pub(crate) fn path(&self) -> &Path {
        match self {
            Self::Project(path)
            | Self::ClipAsk(path)
            | Self::Clip(path)
            | Self::Picture { path, .. }
            | Self::Sprite { path, .. } => path,
        }
    }
}

/// A project save captures each picture once, even with several views.
/// Clearing its history may invalidate the old node before the write ends.
#[derive(Debug)]
pub(super) struct ProjectMark {
    scope: EntityId,
    point: super::stroke_marks::Point,
    node: Option<NodeId>,
    display: u64,
    revision: u64,
    adopt: bool,
}

fn scope_of(arena: &Arena, picture: EntityId) -> EntityId {
    crate::story::story_of(arena, picture).unwrap_or(picture)
}

/// The question Save asks about one canvas.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SaveAsk {
    /// The canvas.
    pub(crate) picture: EntityId,
    /// What it was opened from.
    pub(crate) target: SaveTarget,
}

/// The picture formats Save writes back over the file a canvas was opened
/// from. GIF and ICO are left out: they hold more than one picture, and
/// Sue reads only the first.
const WRITES_BACK: &[&str] = &[
    "png", "jpg", "jpeg", "jxl", "webp", "tif", "tiff", "bmp", "tga", "qoi", "ppm",
];

/// Whether `bytes` hold more than one picture (an animated PNG or WebP),
/// which writing one back would lose.
fn animated(bytes: &[u8]) -> bool {
    if bytes.starts_with(b"\x89PNG") {
        // Chunks before the first IDAT: an acTL makes it an APNG.
        let mut at = 8;
        while at + 8 <= bytes.len() {
            let len = u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
            let kind = &bytes[at + 4..at + 8];
            if kind == b"acTL" {
                return true;
            }
            if kind == b"IDAT" {
                return false;
            }
            at = at.saturating_add(12).saturating_add(len as usize);
        }
        return false;
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        return bytes.windows(4).any(|window| window == b"ANIM");
    }
    false
}

/// Whether the TIFF `bytes` hold more than one picture of `most` bits:
/// more bits or float samples, a second page, or a layout this reading
/// does not follow (then it is not risked).
fn tiff_holds_more(bytes: &[u8], most: u16) -> bool {
    let little = match bytes.get(..4) {
        Some(b"II*\0") => true,
        Some(b"MM\0*") => false,
        // BigTIFF, or not a TIFF at all.
        _ => return true,
    };
    let word = |at: usize| {
        bytes.get(at..at + 2).map(|b| {
            if little {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                u16::from_be_bytes([b[0], b[1]])
            }
        })
    };
    let long = |at: usize| {
        bytes.get(at..at + 4).map(|b| {
            let b = [b[0], b[1], b[2], b[3]];
            if little {
                u32::from_le_bytes(b)
            } else {
                u32::from_be_bytes(b)
            }
        })
    };
    let Some(ifd) = long(4).map(|at| at as usize) else {
        return true;
    };
    let Some(count) = word(ifd).map(usize::from) else {
        return true;
    };
    for entry in 0..count {
        let at = ifd + 2 + entry * 12;
        let (Some(tag), Some(values)) = (word(at), long(at + 4)) else {
            return true;
        };
        let values = values as usize;
        match tag {
            // Saving writes RGB, and these are inks.
            262 if word(at + 8) == Some(5) => return true,
            // BitsPerSample: short values, in the entry when they fit.
            258 => {
                let from = if values <= 2 {
                    at + 8
                } else {
                    match long(at + 8) {
                        Some(from) => from as usize,
                        None => return true,
                    }
                };
                for sample in 0..values.min(16) {
                    match word(from + sample * 2) {
                        Some(bits) if bits <= most => {}
                        _ => return true,
                    }
                }
            }
            // SampleFormat: 3 is floating point.
            339 if word(at + 8) == Some(3) => return true,
            _ => {}
        }
    }
    // A next page.
    long(ifd + 2 + count * 12).is_none_or(|next| next != 0)
}

/// Whether the PNM `bytes` hold samples of more than `most` bits.
fn pnm_holds_more(bytes: &[u8], most: u16) -> bool {
    if !matches!(bytes.get(..2), Some(b"P2" | b"P3" | b"P5" | b"P6")) {
        return false;
    }
    // Width, height and the largest sample, between blanks and comments.
    let mut numbers = Vec::new();
    let mut at = 2;
    while numbers.len() < 3 && at < bytes.len() {
        match bytes[at] {
            b'#' => {
                while at < bytes.len() && bytes[at] != b'\n' {
                    at += 1;
                }
            }
            byte if byte.is_ascii_digit() => {
                let mut number = 0_u64;
                while at < bytes.len() && bytes[at].is_ascii_digit() {
                    number = number
                        .saturating_mul(10)
                        .saturating_add(u64::from(bytes[at] - b'0'));
                    at += 1;
                }
                numbers.push(number);
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    numbers.get(2).is_none_or(|max| *max >= 1_u64 << most)
}

/// Whether writing one picture of `most` bits a channel over the file
/// `bytes` of type `ext` would lose some of it: frames, pages, or samples
/// of more bits.
fn holds_more(ext: &str, bytes: &[u8], most: u16) -> bool {
    match ext {
        // The bit depth in the header chunk.
        "png" => animated(bytes) || bytes.get(24).is_none_or(|bits| u16::from(*bits) > most),
        "webp" => animated(bytes),
        "tif" | "tiff" => tiff_holds_more(bytes, most),
        "ppm" => pnm_holds_more(bytes, most),
        "jxl" => {
            use sue_io::JxlPipeline;
            sue_io::NativeJxlPipeline
                .decode(bytes, sue_io::ProgressiveTarget::DcPreview)
                .map_or(true, |decoded| {
                    decoded.info.bits_per_sample > u32::from(most) || decoded.info.frames > 1
                })
        }
        _ => false,
    }
}

/// The extension of `path`, in lower case.
fn extension(path: &Path) -> String {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether Save may write a canvas made of `format` pixels (`deep`: of 16
/// bits a channel) read from `bytes` back over `path`: only when that
/// loses nothing of the file.
#[must_use]
pub(crate) fn writes_back(path: &Path, bytes: &[u8], format: PixelFormat, deep: bool) -> bool {
    let ext = extension(path);
    let most = if deep { 16 } else { 8 };
    format != PixelFormat::RgbaF32
        && WRITES_BACK.contains(&ext.as_str())
        && !holds_more(&ext, bytes, most)
}

/// Re-encoding a photo can lose its source tags or introduce compression
/// artifacts, even with no additional layers. Likewise for a hidden,
/// masked, cropped or offset layer. Offer a project copy before replacing.
fn flat_review(arena: &Arena, picture: EntityId, path: &Path) -> bool {
    if matches!(
        extension(path).as_str(),
        "jpg" | "jpeg" | "jxl" | "tif" | "tiff" | "webp" | "ppm"
    ) {
        return true;
    }
    let Ok(image) = arena.get_by_id(picture) else {
        return true;
    };
    if image.property(sue_model::picture::SOURCE_ICC).is_some()
        || image
            .property(sue_model::picture::DPI)
            .and_then(sue_core::Value::as_f64)
            .is_some_and(|dpi| (dpi - 72.).abs() > 0.01)
    {
        return true;
    }
    let layers = doc::layers(arena, picture);
    let [layer] = layers.as_slice() else {
        return true;
    };
    let style = &layer.style;
    layer.kind != LayerKind::Raster
        || !style.visible
        || style.draft
        || style.clip
        || style.opacity < 1.
        || style.offset != [0, 0]
        || doc::mask_of(arena, layer.id).is_some()
        || doc::raster(arena, layer.id)
            .is_none_or(|r| Some([r.width(), r.height()]) != sue_model::picture::size(image))
}

impl SuePaint {
    /// File, Save on the canvas in front.
    pub(crate) fn save(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            self.save_project(cx);
            return;
        };
        // Only a project holds a 3D world, or a canvas without an edge.
        let world = sue_picture::endless::is_endless(cx.arena(), picture)
            || sue_model::picture::layers(cx.arena(), picture)
                .into_iter()
                .any(|id| crate::three::world::is_world(cx.arena(), id));
        // A new scene needs a native destination of its own. Save As
        // keeps the previously open project intact and preserves the
        // world even if the picture came from a .clip.
        let clip = matches!(
            self.save_targets.get(&picture),
            Some(SaveTarget::Clip(_) | SaveTarget::ClipAsk(_))
        );
        if world && clip {
            cx.request(ShellRequest::Command("file.save_as".to_owned()));
            return;
        }
        match self.save_targets.get(&picture).cloned() {
            Some(SaveTarget::Project(_)) => self.save_project(cx),
            Some(SaveTarget::Clip(path)) => self.write_clip(cx, picture, &path),
            Some(SaveTarget::Sprite { path, told }) => self.write_ase(cx, picture, &path, &told),
            Some(target @ SaveTarget::ClipAsk(_)) => {
                self.save_ask = Some(SaveAsk { picture, target });
            }
            Some(SaveTarget::Picture { path, merge_ok }) => {
                if merge_ok || !flat_review(&cx.world.arena, picture, &path) {
                    self.write_picture(cx, picture, &path, false);
                } else {
                    self.save_ask = Some(SaveAsk {
                        picture,
                        target: SaveTarget::Picture { path, merge_ok },
                    });
                }
            }
            None if world && !self.saved_at.contains_key(&picture) => {
                cx.request(ShellRequest::Command("file.save_as".to_owned()));
            }
            None if world => self.save_project(cx),
            None if crate::clip_io::saves_clip(cx) => match self.clip_paths.get(&picture) {
                Some(path) => {
                    let path = path.clone();
                    self.write_clip(cx, picture, &path);
                }
                None => self.save_as(cx),
            },
            None => self.save_project(cx),
        }
    }

    /// Save through the shell: the whole project, to its file (asking
    /// where when it has none).
    fn save_project(&mut self, cx: &mut AppletContext<'_>) {
        cx.request(ShellRequest::Command("file.save".to_owned()));
    }

    pub(super) fn capture_project_marks(
        &mut self,
        arena: &Arena,
        document: Option<EntityId>,
        cursor: &dyn Fn(EntityId) -> NodeId,
    ) {
        self.files.project_marks.clear();
        for doc in self.docs.iter().filter(|doc| !doc.secondary) {
            let picture = doc.picture;
            if arena.get_by_id(picture).is_err() {
                continue;
            }
            self.files.project_marks.entry(picture).or_insert_with(|| {
                let scope = scope_of(arena, picture);
                ProjectMark {
                    scope,
                    point: self.stroke_marks.checkpoint(picture, arena),
                    node: Some(cursor(scope)),
                    display: doc.compositor.display().2,
                    revision: arena.revision(),
                    adopt: document == Some(picture)
                        || matches!(
                            self.save_targets.get(&picture),
                            Some(SaveTarget::Project(_))
                        ),
                }
            });
        }
    }

    pub(super) fn finish_project_marks(
        &mut self,
        arena: &Arena,
        path: Option<&Path>,
        cursor: &dyn Fn(EntityId) -> NodeId,
    ) {
        let marks = std::mem::take(&mut self.files.project_marks);
        let Some(path) = path else { return };
        for (picture, mark) in marks {
            if arena.get_by_id(picture).is_err() {
                continue;
            }
            if mark.adopt {
                self.save_targets
                    .insert(picture, SaveTarget::Project(path.to_owned()));
                self.files.written.insert(picture, path.to_owned());
            }
            self.stroke_marks
                .saved(picture, mark.point, mark.revision, arena);
            let node = mark.node.filter(|_| scope_of(arena, picture) == mark.scope);
            match node {
                Some(at) => {
                    self.saved_at.insert(picture, at);
                }
                None => {
                    self.saved_at.remove(&picture);
                }
            }
            let Some(doc) = self
                .docs
                .iter()
                .find(|doc| !doc.secondary && doc.picture == picture)
            else {
                continue;
            };
            let display = doc.compositor.display().2;
            if node == Some(cursor(mark.scope))
                && (arena.revision() == mark.revision || display == mark.display)
            {
                self.mark_display_saved(picture, display);
            } else {
                // A later edit can precede its first repaint. A hidden
                // view can still carry an older display generation.
                // Only a successful save or verified return can clear it.
                self.clean.insert(picture, u64::MAX);
            }
        }
    }

    fn mark_display_saved(&mut self, picture: EntityId, display: u64) {
        if display == 0 {
            // The first composite will establish the initial clean version.
            self.clean.remove(&picture);
        } else {
            self.clean.insert(picture, display);
        }
    }

    /// The new root represents only the current state. Never accidentally
    /// match a node number that a future edit reuses in the new tree.
    pub(crate) fn clear_saved_history(&mut self, arena: &Arena, current: NodeId) {
        self.history_tips.clear();
        let Some(picture) = self.picture() else {
            return;
        };
        let scope = scope_of(arena, picture);
        self.saved_at.retain(|&id, at| {
            if scope_of(arena, id) != scope {
                return true;
            }
            if *at != current {
                return false;
            }
            *at = NodeId::ROOT;
            true
        });
        for mark in self
            .files
            .project_marks
            .values_mut()
            .filter(|mark| mark.scope == scope)
        {
            mark.node = (mark.node == Some(current)).then_some(NodeId::ROOT);
        }
    }

    pub(super) fn finish_revert(&mut self, arena: &Arena) {
        if let Some((picture, revision)) = self.files.reverted.take()
            && revision == arena.revision()
            && let Some(doc) = self
                .docs
                .iter()
                .find(|doc| !doc.secondary && doc.picture == picture)
        {
            self.stroke_marks.saved_now(picture, arena);
            self.mark_display_saved(picture, doc.compositor.display().2);
        }
    }

    /// Remembers that `picture` was opened from `target`'s file, so Save
    /// goes there (or asks about it).
    pub(crate) fn opened_from(&mut self, picture: EntityId, target: SaveTarget) {
        if let SaveTarget::ClipAsk(path) | SaveTarget::Clip(path) = &target {
            self.clip_paths.insert(picture, path.clone());
        }
        self.save_targets.insert(picture, target);
    }

    /// Remembers the flat picture file `layer` was read from (if Sue
    /// writes that format and the file holds one 8-bit picture) as where
    /// Save writes `picture`, the canvas made around it.
    pub(crate) fn came_from_picture(
        &mut self,
        cx: &AppletContext<'_>,
        layer: EntityId,
        picture: EntityId,
    ) {
        let Ok(entity) = cx.world.arena.get_by_id(layer) else {
            return;
        };
        let Some(source) = entity.meta(sue_io::meta::SOURCE).map(PathBuf::from) else {
            return;
        };
        let kept = doc::raster(&cx.world.arena, layer).map(|r| (r.format(), r.is_deep()));
        let Ok(bytes) = sue_platform::fs::read(&source) else {
            return;
        };
        if let Some((format, deep)) = kept
            && writes_back(&source, &bytes, format, deep)
        {
            self.opened_from(
                picture,
                SaveTarget::Picture {
                    path: source,
                    merge_ok: false,
                },
            );
        }
    }

    /// Save writes RGB, so it no longer goes to `path` once the `bytes`
    /// written there are a TIFF in CMYK.
    pub(super) fn keep_inks_of(&mut self, path: &Path, bytes: &[u8]) {
        if matches!(extension(path).as_str(), "tif" | "tiff") && tiff_holds_more(bytes, u16::MAX) {
            self.save_targets.retain(|_, target| target.path() != path);
        }
    }

    /// The file name shown when a canvas has an explicit Save target.
    #[must_use]
    pub(crate) fn save_title(&self, picture: EntityId) -> Option<String> {
        let target = self.save_targets.get(&picture)?;
        Some(target.path().file_name()?.to_string_lossy().into_owned())
    }

    /// Marks `picture` saved now: its tab loses the modified dot and
    /// Revert comes back here.
    pub(super) fn saved_now(&mut self, cx: &AppletContext<'_>, picture: EntityId) {
        // A later successful export-to-source wins over an earlier
        // project snapshot that might still be in flight.
        self.files.project_marks.remove(&picture);
        self.saved_at.insert(picture, cx.history.cursor());
        self.stroke_marks.saved_now(picture, cx.arena());
        if let Some(doc) = self
            .docs
            .iter()
            .find(|doc| !doc.secondary && doc.picture == picture)
        {
            self.mark_display_saved(picture, doc.compositor.display().2);
        }
    }

    /// Writes `picture` flattened over the picture file at `path`, in the
    /// format of its extension.
    fn write_picture(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        path: &Path,
        confirmed_merge: bool,
    ) {
        let options = RenderOptions {
            paper: true,
            drafts: false,
        };
        let Some(flat) = self.flatten_picture_export(&cx.world.arena, picture, options) else {
            cx.fail(tr!("this-picture-has-no-size"));
            return;
        };
        let ext = extension(path);
        let bytes = sue_io::encode_as(
            &flat,
            &ext,
            super::files::jpeg_quality(cx),
            super::JXL_EFFORT,
        );
        match bytes {
            Ok(bytes) => {
                if self.write_export(cx, path, &bytes, true) {
                    if confirmed_merge
                        && let Some(SaveTarget::Picture { merge_ok, .. }) =
                            self.save_targets.get_mut(&picture)
                    {
                        *merge_ok = true;
                    }
                    self.saved_now(cx, picture);
                    cx.request(ShellRequest::Remember {
                        path: path.to_path_buf(),
                        saved: true,
                    });
                }
            }
            Err(error) => super::files::fail_save(
                cx,
                &tr!(
                    "cannot-save-as",
                    extension = ext,
                    error = crate::why(&error)
                ),
            ),
        }
    }

    /// Asks where to keep `picture` as a Sue project, offering a `.sue`
    /// named after `beside` in its folder.
    fn keep_in_project(&mut self, cx: &mut AppletContext<'_>, picture: EntityId, beside: &Path) {
        let name = beside.file_stem().map_or_else(
            || tr!("picture"),
            |stem| stem.to_string_lossy().into_owned(),
        );
        cx.request(ShellRequest::PickFile(
            FilePick::save(
                None,
                "save-project",
                &tr!("save-project"),
                &format!("{name}.sue"),
            )
            .for_document(picture)
            .types(vec![FileType::new(&tr!("sue-project"), &["sue"])])
            .starting_in(beside.parent().map(Path::to_path_buf)),
        ));
    }

    /// What answering the question does.
    pub(crate) fn answer_save(&mut self, cx: &mut AppletContext<'_>, ask: SaveAsk, answer: Answer) {
        let SaveAsk { picture, target } = ask;
        if self.picture() != Some(picture) || cx.world.arena.get_by_id(picture).is_err() {
            return;
        }
        match (answer, target) {
            (Answer::Accept, SaveTarget::ClipAsk(path)) => {
                self.write_clip(cx, picture, &path);
            }
            (Answer::Accept, SaveTarget::Picture { path, .. }) => {
                self.write_picture(cx, picture, &path, true);
            }
            (Answer::Accept, SaveTarget::Sprite { path, told }) => {
                self.write_ase(cx, picture, &path, &told);
            }
            (Answer::Alternate, target) => self.keep_in_project(cx, picture, target.path()),
            _ => {}
        }
    }

    /// Edits belong to the picture shared by all its views. Keep it open
    /// until the user discards explicitly or Save clears its modified mark.
    pub(crate) fn request_close(&mut self) {
        let Some(picture) = self.picture() else {
            return;
        };
        if self.modified(self.active) {
            self.files.close_question = Some(picture);
        } else {
            self.close_picture(picture);
        }
    }

    fn close_picture(&mut self, picture: EntityId) {
        let before = self.picture();
        if before == Some(picture) {
            self.companion_unlink();
        }
        self.files.close_question = None;
        self.closed.insert(picture);
        self.docs.retain(|doc| doc.picture != picture);
        self.active = self.active.min(self.docs.len().saturating_sub(1));
        if self.picture() != before {
            self.leave_trace();
        }
    }

    fn close_question_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(picture) = self.files.close_question else {
            return;
        };
        if self.picture() != Some(picture) {
            self.files.close_question = None;
            return;
        }
        let Ok(entity) = cx.world.arena.get_by_id(picture) else {
            self.files.close_question = None;
            return;
        };
        if self.files.project_marks.contains_key(&picture) {
            return;
        }
        if !self.modified(self.active) {
            self.close_picture(picture);
            ctx.request_repaint();
            return;
        }
        let name = self
            .save_title(picture)
            .unwrap_or_else(|| entity.name().to_owned());
        let title = tr!("close");
        let dialog = UiDialog::new("sue-paint-close", &title, theme)
            .accept(tr!("save"))
            .alternate(tr!("close-without-save"))
            .cancel();
        let message = tr!("close-save-changes", name = name.as_str());
        match confirm(ctx, dialog, Tone::Warning, &message) {
            // The existing save flow handles the file picker, conversion
            // review and background writes. A failure or cancellation
            // leaves the question open with the dirty picture intact.
            Some(Answer::Accept) => self.save(cx),
            Some(Answer::Alternate) => self.close_picture(picture),
            Some(Answer::Cancel | Answer::Extra) => self.files.close_question = None,
            None => {}
        }
    }

    /// Draws Save's question while it is asked.
    pub(crate) fn save_ask_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        if self.comic_ui(ctx, cx, theme) || self.clip_review_ui(ctx, cx, theme) {
            return;
        }
        let Some(ask) = self.save_ask.clone() else {
            self.close_question_ui(ctx, cx, theme);
            return;
        };
        let file = ask
            .target
            .path()
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        let (title, message, accept) = match &ask.target {
            SaveTarget::Picture { path, .. } => (
                tr!("save-merge-title"),
                tr!(
                    "save-flat-review",
                    file = file.as_str(),
                    format = extension(path).to_ascii_uppercase()
                ),
                tr!(
                    "save-merge-accept",
                    format = extension(path).to_ascii_uppercase()
                ),
            ),
            SaveTarget::Sprite { told, .. } => (
                tr!("ase-save-title"),
                tr!(
                    "ase-save-review",
                    file = file.as_str(),
                    told = told.as_str()
                ),
                tr!("save"),
            ),
            _ => (
                tr!("save-clip-title"),
                tr!("save-clip-message", file = file.as_str()),
                tr!("save-clip-accept"),
            ),
        };
        let dialog = UiDialog::new("sue-paint-save-ask", &title, theme)
            .accept(accept)
            .alternate(tr!("save-keep-in-project"))
            .cancel();
        let tone = if matches!(
            ask.target,
            SaveTarget::Picture { .. } | SaveTarget::Sprite { .. }
        ) {
            Tone::Warning
        } else {
            Tone::Info
        };
        if let Some(answer) = confirm(ctx, dialog, tone, &message) {
            self.save_ask = None;
            self.answer_save(cx, ask, answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animated_pictures_and_float_files_are_not_written_back() {
        let still =
            sue_io::encode_png(&sue_core::RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap())
                .unwrap();
        assert!(writes_back(
            Path::new("a.png"),
            &still,
            PixelFormat::Rgba8,
            false
        ));
        assert!(writes_back(
            Path::new("a.PNG"),
            &still,
            PixelFormat::Gray8,
            false
        ));
        assert!(!writes_back(
            Path::new("a.exr"),
            &still,
            PixelFormat::Rgba8,
            false
        ));
        assert!(!writes_back(
            Path::new("a.png"),
            &still,
            PixelFormat::RgbaF32,
            false
        ));
        assert!(!writes_back(
            Path::new("a.gif"),
            &still,
            PixelFormat::Rgba8,
            false
        ));
        let frame = sue_core::RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap();
        let apng = sue_io::encode_apng(&[frame.clone(), frame.clone()], 100).unwrap();
        assert!(!writes_back(
            Path::new("a.png"),
            &apng,
            PixelFormat::Rgba8,
            false
        ));
        let webp = sue_io::encode_webp_animation(&[frame.clone(), frame], 100).unwrap();
        assert!(!writes_back(
            Path::new("a.webp"),
            &webp,
            PixelFormat::Rgba8,
            false
        ));
    }

    #[test]
    fn pictures_deeper_than_8_bits_or_of_many_pages_are_not_written_back() {
        // PNG: the bit depth byte of the header chunk.
        let still =
            sue_io::encode_png(&sue_core::RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap())
                .unwrap();
        assert_eq!(still[24], 8);
        let mut deep = still.clone();
        deep[24] = 16;
        let png = |deep_picture| {
            let path = Path::new("a.png");
            writes_back(path, &deep, PixelFormat::Rgba8, deep_picture)
        };
        assert!(!png(false));
        assert!(png(true), "a picture of 16 bits writes all of it");
        // TIFF, little and big endian: one 8-bit page is written back;
        // 16-bit samples, float samples or a second page are not.
        let tiff = |little: bool, bits: u16, format: u16, next: u32| {
            let w16 = |v: u16| {
                if little {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                }
            };
            let w32 = |v: u32| {
                if little {
                    v.to_le_bytes()
                } else {
                    v.to_be_bytes()
                }
            };
            let mut out = if little {
                b"II*\0".to_vec()
            } else {
                b"MM\0*".to_vec()
            };
            out.extend(w32(8));
            out.extend(w16(2));
            for (tag, value) in [(258_u16, bits), (339, format)] {
                out.extend(w16(tag));
                out.extend(w16(3));
                out.extend(w32(1));
                out.extend(w16(value));
                out.extend([0, 0]);
            }
            out.extend(w32(next));
            out
        };
        let at = |bytes: &[u8]| writes_back(Path::new("a.tif"), bytes, PixelFormat::Rgba8, false);
        for little in [true, false] {
            assert!(at(&tiff(little, 8, 1, 0)), "one 8-bit page");
            assert!(!at(&tiff(little, 16, 1, 0)), "16-bit");
            assert!(!at(&tiff(little, 8, 3, 0)), "float");
            assert!(!at(&tiff(little, 8, 1, 400)), "a second page");
        }
        assert!(!at(b"II+\0"), "BigTIFF");
        let real = sue_io::encode_as(
            &sue_core::RasterTile2D::new(3, 2, PixelFormat::Rgba8).unwrap(),
            "tiff",
            90,
            1,
        )
        .unwrap();
        assert!(at(&real), "a TIFF Sue wrote");
        // PNM: the largest sample in the header.
        let ppm = |max: &str| format!("P6\n# made by hand\n2 1\n{max}\n").into_bytes();
        assert!(writes_back(
            Path::new("a.ppm"),
            &ppm("255"),
            PixelFormat::Rgba8,
            false
        ));
        assert!(!writes_back(
            Path::new("a.ppm"),
            &ppm("65535"),
            PixelFormat::Rgba8,
            false
        ));
        // JPEG XL: what its header says, read by the decoder.
        let jxl = sue_io::encode_as(
            &sue_core::RasterTile2D::new(2, 2, PixelFormat::Rgba8).unwrap(),
            "jxl",
            90,
            1,
        )
        .unwrap();
        assert!(writes_back(
            Path::new("a.jxl"),
            &jxl,
            PixelFormat::Rgba8,
            false
        ));
        assert!(!writes_back(
            Path::new("a.jxl"),
            b"not a picture",
            PixelFormat::Rgba8,
            false
        ));
    }
}

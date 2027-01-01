//! Aseprite files open as a canvas with their layers, frames and tags,
//! and their palette as a Color Set. What Sue has no place for is told
//! once, when the file is opened. Saving writes them back, and asks when
//! something would not be in the file as it is on the canvas.

use std::path::Path;

use sue_core::EntityId;
use sue_core::txn::SetProperty;
use sue_io::ase::{self, Ase, Swatch as AseSwatch};
use sue_io::psd::PsdFeatures;
use sue_wm::{AppletContext, FileType, ShellRequest};

use super::{SuePaint, fail_save, file_name, photoshop};
use crate::colorsets::{self, Cell, Swatch};
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::later;
use crate::studio::saving::{SaveAsk, SaveTarget};
use crate::{ase_io, doc};

/// A color and its name.
type Named = ([u8; 3], String);

/// The name of the Color Set that is the palette of a picture.
pub(crate) const COLOR_SET: &str = "sue.paint.color_set";

/// A palette as the cells of a Color Set. The `clear` place of an indexed
/// file is an empty cell, and the clear colors at the end are left out.
fn cells(palette: &[AseSwatch], clear: Option<u8>) -> Vec<Cell> {
    let mut cells: Vec<Cell> = palette
        .iter()
        .enumerate()
        .map(|(at, swatch)| {
            let [r, g, b, alpha] = swatch.rgba;
            let empty = alpha == 0 || clear.is_some_and(|clear| usize::from(clear) == at);
            (!empty).then(|| Swatch {
                rgb: [r, g, b],
                name: swatch.name.clone(),
            })
        })
        .collect();
    while cells.last() == Some(&None) {
        cells.pop();
    }
    cells
}

/// The pixels of a file's first frame, for a drop on the canvas.
pub(super) fn flat(ase: &Ase, name: &str) -> Option<sue_core::RasterTile2D> {
    let mut arena = sue_core::Arena::new();
    let mut opened = ase_io::open(ase, name, name).ok()?;
    sue_core::ReversibleTransaction::apply(&mut opened.edit, &mut arena).ok()?;
    let view = crate::anim::frame_view(&arena, opened.picture, 0, None, None);
    let options = crate::composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    crate::composite::flatten_view(&arena, opened.picture, options, view.as_ref())
}

impl SuePaint {
    /// File Open, Sue START and drag and drop all come through here.
    pub(super) fn open_ase(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        name: &str,
        bytes: &[u8],
        as_layer: bool,
    ) -> Result<(), String> {
        let file = &*file_name(path);
        let failed = |error: String| tr!("cannot-open", file = file, error = crate::why(&error));
        let ase = ase::read(bytes).map_err(failed)?;
        if as_layer && self.picture().is_some() {
            let source = photoshop::Source {
                document: &ase.still(0),
                dpi: 72.0,
                features: PsdFeatures::default(),
                rounded: false,
            };
            self.open_layers(cx, name, file, source, true)?;
            if ase.frames.len() > 1 {
                cx.notify(tr!("ase-first-frame", file = file));
            }
            return Ok(());
        }
        let opened = ase_io::open(&ase, name, &tr!("open-3", file = file)).map_err(failed)?;
        let clear = (ase.mode == ase::Mode::Indexed).then_some(ase.clear);
        let set = self.palette_as_set(cx, name, cells(&ase.palette, clear));
        let mut edit = opened.edit;
        if let Some(set) = set {
            edit = edit.then(SetProperty::new(opened.picture, COLOR_SET, set));
        }
        if !Self::apply(cx, edit) {
            return Ok(());
        }
        self.opened_canvas(cx, opened.picture);
        self.start_pixels();
        self.opened_from(
            opened.picture,
            SaveTarget::Sprite {
                path: path.to_owned(),
                told: String::new(),
            },
        );
        if !opened.lost.is_empty() {
            let lost = opened.lost.join(", ");
            cx.notify(tr!("ase-opened", file = file, lost = lost));
        }
        Ok(())
    }

    /// The sprite sheet picked in File, Import: asks how it is cut.
    pub(in crate::studio) fn sheet_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((name, bytes)) = self.read_import(cx, path) else {
            return;
        };
        match sue_io::picture_ops::read_picture(path, &bytes) {
            Ok(sheet) if sheet.format() == sue_core::PixelFormat::Rgba8 => {
                let dialog = AnimDialog::cells(name, sheet);
                self.dialog = Some(Dialog::Anim(Box::new(dialog)));
            }
            Ok(_) => cx.fail(tr!("cannot-import", name = name, error = tr!("cells-none"))),
            Err(error) => cx.fail(tr!(
                "cannot-import",
                name = name,
                error = crate::why(&error)
            )),
        }
    }

    /// Opens the cells of a sprite sheet as a new animation, which is in
    /// no file yet.
    pub(crate) fn open_cells(&mut self, cx: &mut AppletContext<'_>, name: &str, cells: &Ase) {
        let label = tr!("import-sprite-sheet");
        match ase_io::open(cells, name, &label) {
            Ok(opened) => {
                if Self::apply(cx, opened.edit) {
                    self.opened_canvas(cx, opened.picture);
                    if crate::panels::timeline::forms::is_small([cells.width, cells.height]) {
                        self.start_pixels();
                    }
                    self.saved_at.remove(&opened.picture);
                    // It is in no file yet.
                    self.clean.insert(opened.picture, u64::MAX);
                }
            }
            Err(error) => cx.fail(tr!(
                "cannot-import",
                name = name,
                error = crate::why(&error)
            )),
        }
    }

    /// The Color Set that is the palette of `picture`: the one it was
    /// opened with, or one that has its name.
    fn colors_of(
        &mut self,
        cx: &AppletContext<'_>,
        picture: EntityId,
    ) -> Option<Vec<Option<Named>>> {
        let entity = cx.world.arena.get_by_id(picture).ok()?;
        let name = entity
            .property(COLOR_SET)
            .and_then(sue_core::Value::as_str)
            .unwrap_or(entity.name());
        self.color_sets.load(colorsets::folder(cx).as_deref());
        let set = self.color_sets.sets.iter().find(|set| set.name == name)?;
        let used = set.cells.iter().rposition(Option::is_some)? + 1;
        let cells = set.cells[..used].iter().cloned();
        Some(
            cells
                .map(|cell| cell.map(|swatch| (swatch.rgb, swatch.name)))
                .collect(),
        )
    }

    /// Writes `picture` as the Aseprite file `path`, which Save writes
    /// from then on. Asks first when something would not be in it as it
    /// is on the canvas, unless that is what was `told` already.
    pub(in crate::studio) fn write_ase(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        path: &Path,
        told: &str,
    ) {
        let colors = self.colors_of(cx, picture);
        let long = later::takes_long(later::picture_pixels(&cx.world.arena, picture));
        let (path, told) = (path.to_owned(), told.to_owned());
        self.later(cx, &file_name(&path), long, move |arena, _| {
            let made = ase_io::encode(arena, picture, colors.as_deref());
            let (path, told) = (path.clone(), told.clone());
            Ok(Box::new(move |paint: &mut Self, cx| match made {
                Ok((bytes, saved)) => {
                    let words = words(&saved);
                    let known = words.is_empty() || words == told;
                    let target = SaveTarget::Sprite { path, told: words };
                    if known {
                        paint.ase_made(cx, picture, target, &bytes);
                    } else {
                        paint.save_ask = Some(SaveAsk { picture, target });
                    }
                }
                Err(error) => fail_save(
                    cx,
                    &tr!(
                        "cannot-save-as",
                        extension = "aseprite",
                        error = crate::why(&error)
                    ),
                ),
            }))
        });
    }

    fn ase_made(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        target: SaveTarget,
        bytes: &[u8],
    ) {
        let path = target.path().to_owned();
        if self.write_export(cx, &path, bytes, true) {
            self.opened_from(picture, target);
            self.saved_now(cx, picture);
            cx.request(ShellRequest::Remember { path, saved: true });
        }
    }

    /// Shows a canvas just read from a file, as it was saved there.
    fn opened_canvas(&mut self, cx: &mut AppletContext<'_>, picture: EntityId) {
        // The palettes as they were kept come first: loaded later, they
        // would fold the Timeline again.
        self.load_extras(cx);
        self.activate(&cx.world.arena, picture);
        self.show_imported_timeline(&cx.world.arena, picture, None);
        self.saved_at.insert(picture, cx.history.cursor());
        self.stroke_marks.saved_now(picture, cx.arena());
        let arena = &cx.world.arena;
        if let Some(top) = doc::layers(arena, picture)
            .iter()
            .rev()
            .find(|info| !doc::is_folder(arena, info.id))
            .map(|info| info.id)
            && let Some(doc) = self.doc_mut()
            && doc.layer.is_none()
        {
            doc.layer = Some(top);
        }
    }

    /// Shows `cells` as a Color Set called `name`: the one there is when
    /// it has the same colors, else a new one. Answers what it is called.
    pub(crate) fn palette_as_set(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        cells: Vec<Cell>,
    ) -> Option<String> {
        if cells.iter().all(Option::is_none) {
            return None;
        }
        self.color_sets.load(colorsets::folder(cx).as_deref());
        // "Hero" and the "Hero 2" it was called beside another "Hero".
        let same = |set: &colorsets::ColorSet| {
            set.cells == cells
                && set
                    .name
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.is_empty() || rest.trim_start().parse::<u32>().is_ok())
        };
        match self.color_sets.sets.iter().position(same) {
            Some(known) => {
                self.color_sets.current = known;
                self.color_sets.selected = None;
            }
            None => {
                self.color_sets.add_set(name, cells);
                self.save_color_sets(cx);
            }
        }
        self.set_tab = 0;
        self.project_colors.showing = false;
        let sets = &self.color_sets;
        sets.sets.get(sets.current).map(|set| set.name.clone())
    }
}

/// What is not in a file as it is on the canvas, as people read it.
fn words(saved: &ase_io::Saved) -> String {
    let mut lines = Vec::new();
    if !saved.drawn.is_empty() {
        lines.push(tr!("ase-drawn", what = saved.drawn.join(", ")));
    }
    if !saved.left.is_empty() {
        lines.push(tr!("ase-left", what = saved.left.join(", ")));
    }
    lines.join("\n")
}

/// Whether `kind` is what Save As offers Aseprite files as.
pub(super) fn is_type(kind: &FileType) -> bool {
    kind.extensions
        .iter()
        .any(|extension| extension == "aseprite")
}

/// Whether `bytes` are for this module.
pub(super) fn is(bytes: &[u8]) -> bool {
    ase::sniff(bytes)
}

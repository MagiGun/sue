//! Cel exports write one transparent picture per distinct exposure,
//! independent of the playhead, paper and other animation folders.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use sue_core::{Arena, EntityId, RasterTile2D};
use sue_platform::fs;
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest};

use super::{
    AnimDialog, CelsForm, Dialog, RenderOptions, SuePaint, What, cropped, files::Pictures,
};
use crate::{anim, composite, doc};

/// User-supplied names stay within one directory entry.
fn plain(text: &str) -> String {
    let name: String = text
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if name.is_empty() {
        "_".to_owned()
    } else {
        name
    }
}

/// Reserve distinct names after sanitizing, also on case-insensitive
/// volumes. Use a fresh subfolder on every run, never a pre-existing link.
fn available(
    dir: &Path,
    stem: &str,
    suffix: &str,
    used: &mut HashSet<String>,
    archive: bool,
) -> PathBuf {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{stem}{suffix}")
        } else {
            format!("{stem} ({n}){suffix}")
        };
        let path = dir.join(&name);
        if used.insert(name.to_lowercase()) && (archive || !fs::exists(&path)) {
            return path;
        }
        n += 1;
    }
}

/// A hidden animation folder can still have a complete sequence of
/// assignments. Skip those drawings instead of emitting empty files.
pub(super) fn printable(arena: &Arena, cel: EntityId) -> bool {
    std::iter::once(cel)
        .chain(doc::folders_around(arena, cel))
        .all(|id| {
            arena.get_by_id(id).is_ok_and(|entity| {
                let style = sue_model::picture::LayerStyle::of(entity);
                style.visible && !style.draft
            })
        })
}

/// Composite a folder cel with all its members. Leave its enclosing
/// folders in the stack for masks, but remove all unrelated layers.
fn render(
    arena: &Arena,
    picture: EntityId,
    cel: EntityId,
    rect: Option<[i64; 4]>,
) -> Option<RasterTile2D> {
    let mut keep = HashSet::from([cel]);
    keep.extend(doc::folders_around(arena, cel));
    if doc::is_folder(arena, cel) {
        keep.extend(doc::members(arena, picture, cel));
    }
    let hidden = sue_model::picture::layers(arena, picture)
        .into_iter()
        .filter(|id| !keep.contains(id));
    let mut view = composite::FrameView::default().hiding(hidden);
    if crate::three::world::owner(arena, cel).is_some() {
        view.world_edit = Some(cel);
    }
    let tile = composite::flatten_view(
        arena,
        picture,
        RenderOptions {
            paper: false,
            drafts: false,
        },
        Some(&view),
    )?;
    match rect {
        Some(rect) => cropped(&tile, rect),
        None => Some(tile),
    }
}

impl SuePaint {
    /// This command needs no movie settings, sound inspection or timeline
    /// conversion before showing the dialog.
    pub(crate) fn ask_export_cels(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let form = CelsForm::new(&cx.world.arena, picture);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Cels(form))));
    }

    pub(crate) fn ask_cels_file(&mut self, cx: &mut AppletContext<'_>, form: CelsForm) {
        if self.picture() != Some(form.picture) {
            cx.fail(sue_lang::text("wm", "that-is-gone"));
            return;
        }
        if anim::timeline(&cx.world.arena, form.picture).is_none() {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        }
        if self
            .cels_by_folder(&cx.world.arena)
            .iter()
            .all(|(_, ids)| ids.is_empty())
        {
            cx.fail(tr!("cel-export-empty"));
            return;
        }
        // Only ask for a filename when it will actually be used.
        if form.archive {
            self.pick_animation_zip(cx, "anim-cels");
        } else if form.per_folder || form.numbered {
            cx.request(ShellRequest::PickFile(
                FilePick::open(
                    Some(crate::studio::me_id()),
                    "anim-cels",
                    &tr!("export-animation-cels"),
                )
                .folder()
                .starting_in(self.last_dir.clone()),
            ));
        } else {
            let types = sue_io::PICTURE_SAVE_TYPES
                .get(form.format)
                .map(|(what, exts)| vec![FileType::new(what, exts)])
                .unwrap_or_default();
            self.pick_export(cx, "anim-cels", types, form.extension());
        }
        self.anim_ui.pending.cels = Some(form);
    }

    pub(crate) fn export_cels(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        folder_pick: bool,
    ) {
        let Some(form) = self.anim_ui.pending.cels.take() else {
            cx.fail(sue_lang::text("wm", "that-is-gone"));
            return;
        };
        let picture = form.picture;
        let arena = &cx.world.arena;
        if self.picture() != Some(picture)
            || anim::setup::OutputFrame::of(arena, picture) != form.output
        {
            cx.fail(sue_lang::text("wm", "that-is-gone"));
            return;
        }
        let (dir, extension) = if form.archive {
            (Path::new(""), form.extension().to_owned())
        } else if folder_pick {
            (path, form.extension().to_owned())
        } else {
            (
                path.parent().unwrap_or_else(|| Path::new("")),
                path.extension().map_or_else(
                    || form.extension().to_owned(),
                    |ext| ext.to_string_lossy().to_ascii_lowercase(),
                ),
            )
        };
        let stem = path
            .file_stem()
            .map_or_else(|| tr!("cel"), |name| name.to_string_lossy().into_owned());
        let rect = form.output.filter(|_| form.crop).map(|frame| frame.rect());
        let mut cels = Vec::new();
        let mut pictures = Pictures {
            archive: form.archive.then(|| path.to_owned()),
            targets: Vec::new(),
        };
        let mut folders = HashSet::new();
        let mut files = HashSet::new();
        for (folder, ids) in self.cels_by_folder(arena) {
            let folder = plain(&folder);
            let into = if form.per_folder {
                files.clear();
                available(dir, &folder, "", &mut folders, form.archive)
            } else {
                dir.to_owned()
            };
            for (index, cel) in ids.into_iter().enumerate() {
                let Ok(entity) = arena.get_by_id(cel) else {
                    cx.fail(sue_lang::text("wm", "that-is-gone"));
                    return;
                };
                let name = if form.numbered {
                    format!("{folder}-{:04}", index + 1)
                } else if form.per_folder {
                    plain(entity.name())
                } else {
                    format!("{stem}-{folder}-{}", plain(entity.name()))
                };
                cels.push(cel);
                pictures.targets.push(available(
                    &into,
                    &name,
                    &format!(".{extension}"),
                    &mut files,
                    form.archive,
                ));
            }
        }
        let Some(first) = pictures.first() else {
            cx.fail(tr!("cel-export-empty"));
            return;
        };
        let arena = arena.clone();
        self.run_export(cx, What::Cels, &first, move |steps| {
            pictures.write(steps, |send| {
                for (index, cel) in cels.iter().enumerate() {
                    let target = &pictures.targets[index];
                    steps.go_on()?;
                    steps.part(index, cels.len(), 0.95);
                    let tile = render(&arena, picture, *cel, rect)
                        .ok_or_else(|| tr!("cel-export-failed", name = target.display()))?;
                    let bytes = sue_io::encode_as(&tile, &extension, 92, 7).map_err(|error| {
                        tr!(
                            "cannot-export-2",
                            name = target.display(),
                            error = crate::why(&error)
                        )
                    })?;
                    send(index, &bytes)?;
                }
                Ok(())
            })
        });
        if !form.archive {
            self.last_dir = Some(dir.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::setup::{OutputFrame, Overflow};
    use crate::studio::exports::Staged;
    use sue_core::{Color, ReversibleTransaction};

    #[test]
    fn folder_cels_keep_transparency_and_the_selected_drawing_area() {
        let mut arena = Arena::new();
        let (mut made, picture) = doc::create(&doc::NewPicture {
            width: 8,
            height: 6,
            paper: Some(Color::srgb8(255, 255, 255)),
            ..doc::NewPicture::default()
        })
        .unwrap();
        made.apply(&mut arena).unwrap();
        let layer = doc::layers(&arena, picture).last().unwrap().id;
        let (mut make, folder) = doc::new_folder(&arena, picture, Some(layer), true);
        make.apply(&mut arena).unwrap();
        let pixels = doc::raster_mut(&mut arena, layer)
            .unwrap()
            .bytes_mut()
            .unwrap();
        pixels[..4].copy_from_slice(&[0, 255, 0, 255]);
        let at = (8 + 2) * 4;
        pixels[at..at + 4].copy_from_slice(&[255, 0, 0, 128]);
        let frame = OutputFrame {
            size: [4, 4],
            overflow: Some(Overflow {
                size: [8, 6],
                anchor: 4,
                offset: [0, 0],
            }),
            ..OutputFrame::filling([4, 4])
        };
        let outer = render(&arena, picture, folder, None).unwrap();
        assert_eq!([outer.width(), outer.height()], [8, 6]);
        assert_eq!(&outer.bytes().unwrap()[..8], &[0, 255, 0, 255, 0, 0, 0, 0]);
        let cropped = render(&arena, picture, folder, Some(frame.rect())).unwrap();
        assert_eq!([cropped.width(), cropped.height()], [4, 4]);
        assert_eq!(&cropped.bytes().unwrap()[..4], &[255, 0, 0, 128]);
        assert!(super::printable(&arena, layer));
        doc::set(layer, sue_model::picture::DRAFT, true)
            .apply(&mut arena)
            .unwrap();
        let clean = render(&arena, picture, folder, None).unwrap();
        assert!(clean.bytes().unwrap().iter().all(|b| *b == 0));
        doc::set(layer, sue_model::picture::DRAFT, false)
            .apply(&mut arena)
            .unwrap();
        doc::set(folder, sue_model::picture::VISIBLE, false)
            .apply(&mut arena)
            .unwrap();
        assert!(!super::printable(&arena, layer));
    }

    #[test]
    fn colliding_names_and_late_writers_do_not_overwrite_files() {
        let root = std::env::temp_dir().join(format!("sue-cel-test-{}", EntityId::new()));
        std::fs::create_dir(&root).unwrap();
        let mut used = HashSet::new();
        let one = available(&root, &plain("A/B"), ".png", &mut used, false);
        let two = available(&root, &plain("a:b"), ".png", &mut used, false);
        assert_eq!(one, root.join("A_B.png"));
        assert_eq!(two, root.join("a_b (2).png"));
        let mut staged = Staged::default();
        staged.write_new(&one, b"cel").unwrap();
        std::fs::write(&one, b"keep").unwrap();
        assert!(staged.finish_new(&one, super::super::Steps::NOW).is_err());
        assert_eq!(std::fs::read(&one).unwrap(), b"keep");
        std::fs::remove_file(one).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}

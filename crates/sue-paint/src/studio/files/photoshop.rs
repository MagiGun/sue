//! Photoshop files are layered copies. They never replace the target
//! of Save, even when made through Save As. Replacing a file deserves
//! a review since an existing file may hold more than Sue can write.

use std::path::{Path, PathBuf};

use sue_core::EntityId;
use sue_io::psd::{self, PsdFeatures};
use sue_platform::fs::{self, Metadata};
use sue_wm::ui::{Answer, Dialog};
use sue_wm::{AppletContext, FilePick, ShellRequest, Theme};

use super::{SuePaint, export_dir, fail_save, file_name, free_path, me_id};

#[derive(Debug)]
struct Output {
    picture: EntityId,
    revision: u64,
    path: PathBuf,
    bytes: Vec<u8>,
    save_as: bool,
}

#[derive(Debug)]
pub(super) struct Review {
    output: Output,
    adjustments: bool,
    previous: Option<Metadata>,
    sibling: Option<PathBuf>,
    details: Vec<String>,
}

fn destination(path: &Path) -> std::io::Result<Option<Metadata>> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => Err(std::io::Error::other(tr!("psd-not-file"))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn details(features: PsdFeatures) -> Vec<String> {
    let mut names = Vec::new();
    if features.text {
        names.push(tr!("psd-text"));
    }
    if features.effects {
        names.push(tr!("psd-effects"));
    }
    if features.shapes {
        names.push(tr!("psd-shapes"));
    }
    if features.objects {
        names.push(tr!("psd-objects"));
    }
    if features.adjustments {
        names.push(tr!("psd-adjustments"));
    }
    if features.other {
        names.push(tr!("psd-other"));
    }
    names
}

pub(super) struct Source<'a> {
    pub document: &'a psd::Psd,
    pub dpi: f64,
    pub features: PsdFeatures,
    pub deep: bool,
}

impl Source<'_> {
    pub(super) fn report(&self) -> sue_core::Value {
        use psd::PsdKind;
        use sue_core::Value;
        let mut rows = Vec::new();
        for layer in &self.document.layers {
            let kind = match layer.kind {
                PsdKind::FolderEnd => continue,
                PsdKind::FolderOpen { .. } => "folder",
                PsdKind::Pixels if layer.mask.is_some() => "masked",
                PsdKind::Pixels => "raster",
            };
            rows.push(Value::List(vec![
                layer.name.clone().into(),
                kind.into(),
                "ok".into(),
                false.into(),
            ]));
        }
        let f = self.features;
        for (set, key) in [
            (f.text, "ps-text"),
            (f.effects, "ps-effects"),
            (f.shapes, "ps-shapes"),
            (f.objects, "ps-objects"),
            (f.adjustments, "ps-adjustments"),
            (f.other, "ps-other"),
            (self.deep, "ps-depth"),
        ] {
            if set {
                rows.push(Value::List(vec![
                    "".into(),
                    key.into(),
                    "converted".into(),
                    true.into(),
                ]));
            }
        }
        Value::List(rows)
    }
}

impl SuePaint {
    /// File Open, the Hub and drag and drop all come through here.
    pub(super) fn open_psd(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        file: &str,
        bytes: &[u8],
        as_layer: bool,
    ) -> Result<(), String> {
        let failed = |error: String| tr!("cannot-open", file = file, error = crate::why(&error));
        let info = psd::psd_info(bytes).map_err(failed)?;
        let (psd, features) = psd::decode_psd_with_features(bytes).map_err(failed)?;
        let source = Source {
            document: &psd,
            dpi: info.dpi.unwrap_or(72.0),
            features,
            deep: info.depth == 16,
        };
        self.open_layers(cx, name, file, source, as_layer)?;
        let mut notes = details(features);
        if info.depth == 16 {
            notes.push(tr!("psd-depth"));
        }
        if !notes.is_empty() {
            cx.notify(tr!("psd-opened", file = file, features = notes.join(", ")));
        }
        Ok(())
    }

    /// Pick the destination before encoding; cancel leaves no pixel buffers.
    pub(crate) fn export_psd(&mut self, cx: &mut AppletContext<'_>, big: bool) {
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        let name = arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| Path::new(entity.name()).file_name())
            .map_or_else(
                || tr!("picture"),
                |name| name.to_string_lossy().into_owned(),
            );
        let ext = if big { "psb" } else { "psd" };
        let file = format!("{name}.{ext}");
        if super::ask_export_destination(cx) {
            self.files.photoshop_pick = Some((picture, arena.revision(), big));
            let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
            cx.request(ShellRequest::PickFile(
                FilePick::save(Some(me_id()), "photoshop-copy", &tr!("export"), &file)
                    .extensions(&[ext])
                    .starting_in(Some(start)),
            ));
        } else {
            let path = free_path(&export_dir(cx).join(file));
            self.photoshop_copy(cx, picture, &path, false);
        }
    }

    pub(in crate::studio) fn photoshop_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some((picture, revision, big)) = self.files.photoshop_pick.take() else {
            return;
        };
        if self.picture() != Some(picture) || cx.world.arena.revision() != revision {
            cx.fail(tr!("clip-review-stale"));
            return;
        }
        let ext = if big { "psb" } else { "psd" };
        if path.extension().is_none() {
            self.photoshop_copy(cx, picture, &path.with_extension(ext), false);
        } else if path
            .extension()
            .is_some_and(|value| value.eq_ignore_ascii_case(ext))
        {
            self.photoshop_copy(cx, picture, path, false);
        } else {
            cx.fail(tr!("psd-extension", extension = ext));
        }
    }

    pub(super) fn photoshop_copy(
        &mut self,
        cx: &mut AppletContext<'_>,
        picture: EntityId,
        path: &Path,
        save_as: bool,
    ) {
        if self.files.photoshop_review.is_some() {
            return;
        }
        let previous = match destination(path) {
            Ok(previous) => previous,
            Err(error) => {
                fail_save(
                    cx,
                    &tr!(
                        "cannot-write",
                        path = path.display(),
                        error = crate::why(&error)
                    ),
                );
                return;
            }
        };
        let big = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("psb"));
        let arena = &cx.world.arena;
        let playhead = self
            .doc()
            .filter(|doc| self.timeline_on && doc.picture == picture)
            .map(|doc| doc.frame);
        let (bytes, features) = match crate::psd_io::encode_at(arena, picture, big, playhead) {
            Ok(encoded) => encoded,
            Err(error) => {
                fail_save(
                    cx,
                    &tr!(
                        "cannot-save-as",
                        extension = if big { "psb" } else { "psd" },
                        error = crate::why(&error)
                    ),
                );
                return;
            }
        };
        let mut details = details(features);
        if crate::anim::timeline(arena, picture).is_some() {
            details.push(tr!("psd-timeline"));
        }
        if !crate::rulers::Rulers::stored(arena, picture).is_empty() {
            details.push(tr!("psd-rulers"));
        }
        let output = Output {
            picture,
            revision: arena.revision(),
            path: path.to_owned(),
            bytes,
            save_as,
        };
        if previous.is_none() && details.is_empty() {
            self.finish_photoshop(cx, output, true);
            return;
        }
        let sibling = previous
            .map(|_| free_path(path))
            .filter(|sibling| sibling != path);
        self.files.photoshop_review = Some(Review {
            output,
            adjustments: features.adjustments,
            previous,
            sibling,
            details,
        });
    }

    fn finish_photoshop(&mut self, cx: &mut AppletContext<'_>, output: Output, new_only: bool) {
        let Output {
            picture,
            path,
            bytes,
            save_as,
            ..
        } = output;
        let result = if new_only {
            fs::write_new(&path, &bytes)
        } else {
            fs::write_atomic(&path, &bytes)
        };
        if !self.export_result(cx, &path, bytes.len(), save_as, result) {
            return;
        }
        if save_as {
            cx.request(ShellRequest::Remember {
                path: path.clone(),
                saved: true,
            });
        }
        let destination = self.save_title(picture).map_or_else(
            || tr!("psd-save-unchanged"),
            |name| tr!("psd-save-target", name = name),
        );
        cx.notify(tr!(
            "psd-wrote-copy",
            file = file_name(&path),
            destination = destination
        ));
    }

    pub(super) fn photoshop_review_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> bool {
        let Some(review) = self.files.photoshop_review.take() else {
            return false;
        };
        if self.picture() != Some(review.output.picture)
            || cx.world.arena.revision() != review.output.revision
            || cx.world.arena.get_by_id(review.output.picture).is_err()
        {
            cx.fail(tr!("clip-review-stale"));
            return true;
        }
        match review.show(ctx, theme) {
            None => self.files.photoshop_review = Some(review),
            Some(Answer::Accept) => {
                if destination(&review.output.path).is_ok_and(|now| now == review.previous) {
                    self.finish_photoshop(cx, review.output, review.previous.is_none());
                } else {
                    cx.fail(tr!("clip-review-file-changed"));
                }
            }
            Some(Answer::Alternate) => {
                if let Some(path) = review.sibling {
                    self.finish_photoshop(
                        cx,
                        Output {
                            path,
                            save_as: false,
                            ..review.output
                        },
                        true,
                    );
                }
            }
            Some(Answer::Cancel | Answer::Extra) => {}
        }
        true
    }
}

impl Review {
    fn show(&self, ctx: &egui::Context, theme: &Theme) -> Option<Answer> {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) {
            return Some(Answer::Cancel);
        }
        let title = tr!("psd-review-title");
        let mut dialog = Dialog::new("sue-paint-photoshop-copy", &title, theme)
            .width(520.0)
            .cancel();
        if self.previous.is_some() {
            dialog = dialog.danger().accept(tr!("psd-replace"));
        } else {
            dialog = dialog.accept(tr!("psd-create"));
        }
        if self.sibling.is_some() {
            dialog = dialog.alternate(tr!("clip-review-copy"));
        }
        dialog
            .show(ctx, |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(self.output.path.display().to_string()).strong(),
                    )
                    .wrap(),
                );
                if self.previous.is_some() {
                    ui.add(egui::Label::new(tr!("psd-replace-details")).wrap());
                }
                if !self.details.is_empty() {
                    ui.add(
                        egui::Label::new(tr!(
                            "psd-review-details",
                            features = self.details.join(", ")
                        ))
                        .wrap(),
                    );
                }
                if self.adjustments {
                    ui.add(egui::Label::new(tr!("psd-adjustment-note")).wrap());
                }
                if let Some(sibling) = &self.sibling {
                    ui.add(
                        egui::Label::new(tr!("clip-review-copy-help", file = file_name(sibling)))
                            .wrap(),
                    );
                } else {
                    ui.add(egui::Label::new(tr!("psd-save-unchanged")).wrap());
                }
            })
            .answer
    }
}

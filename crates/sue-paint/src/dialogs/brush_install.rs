//! Portable brush sets. Read into a private preview first so cancelling
//! a drop cannot change a tool, save a default or register any material.

use super::{Dialog, Outcome, note};
use crate::brush_rows::share::{self, Package};
use crate::studio::{SuePaint, me_id};
use egui::Ui;
use std::io::Read;
use std::path::Path;
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

const EXT: &str = "suebrush";

fn read_set(path: &Path) -> Result<Package, String> {
    let meta = sue_platform::fs::metadata(path)
        .map_err(|error| tr!("brush-share-read", error = crate::why(&error)))?;
    if meta.len() > share::MAX_BYTES as u64 {
        return Err(tr!("brush-share-large"));
    }
    let mut bytes = Vec::new();
    sue_platform::fs::open(path)
        .and_then(|file| {
            file.take(share::MAX_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| tr!("brush-share-read", error = crate::why(&error)))?;
    if bytes.len() > share::MAX_BYTES {
        return Err(tr!("brush-share-large"));
    }
    share::inspect(&bytes)
}

pub(super) fn body(ui: &mut Ui, package: &Package, theme: &Theme) -> Outcome {
    note(
        ui,
        &tr!("brush-share-review", count = package.rows.len()),
        theme,
    );
    note(ui, &tr!("brush-share-copies"), theme);
    if package.rows.iter().any(share::Row::all_layers) {
        note(ui, &tr!("brush-share-erase"), theme);
    }
    for row in &package.rows {
        let tool = if row.all_layers() {
            tr!("brush-share-all")
        } else {
            row.tool.label().to_string()
        };
        note(
            ui,
            &tr!("brush-share-row", name = row.name.clone(), tool = tool),
            theme,
        );
    }
    Outcome::Open
}

impl SuePaint {
    pub(crate) fn review_brush_set(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        match read_set(path) {
            Ok(package) => self.dialog = Some(Dialog::BrushInstall(Box::new(package))),
            Err(message) => cx.fail(message),
        }
    }

    pub(super) fn brush_install_ok(&mut self, cx: &mut AppletContext<'_>, package: &Package) {
        self.brush_rows_frame(cx);
        match share::install(self, cx, package) {
            Ok(result) => {
                let summary = tr!(
                    "brush-share-done",
                    added = result.added,
                    renamed = result.renamed,
                    skipped = result.skipped
                );
                if !result.saved && result.added > 0 {
                    cx.fail(tr!("brush-share-session", summary = summary));
                } else {
                    cx.notify(summary);
                }
            }
            Err(message) => cx.fail(message),
        }
    }

    pub(crate) fn export_brush_set(&mut self, cx: &mut AppletContext<'_>, group: bool) {
        let entry = self.toolbox.current_entry();
        let rows = if group {
            &entry.subs()[entry.group_range(entry.group_of(entry.picked()))]
        } else {
            std::slice::from_ref(self.toolbox.current())
        };
        let bytes = match share::export(rows) {
            Ok(bytes) => bytes,
            Err(message) => return cx.fail(message),
        };
        self.pending_export = Some(bytes);
        let title = if group {
            tr!("brush-share-group")
        } else {
            tr!("brush-share-export")
        };
        let name = if group {
            tr!("brush-share-file-group")
        } else {
            tr!("brush-share-file-single")
        };
        let pick = FilePick::save(
            Some(me_id()),
            "brush-export",
            &title,
            &format!("{name}.{EXT}"),
        )
        .types(vec![FileType::new(&tr!("brush-share-type"), &[EXT])]);
        cx.request(ShellRequest::PickFile(pick));
    }

    pub(crate) fn write_brush_set(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        let Some(bytes) = self.pending_export.take() else {
            return;
        };
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ex| ex.eq_ignore_ascii_case(EXT))
        {
            cx.fail(tr!("brush-share-extension"));
            return;
        }
        match sue_platform::fs::write_new(path, &bytes) {
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                cx.fail(tr!("brush-share-exists"))
            }
            Ok(()) => cx.saved(path, tr!("kib", value = bytes.len().div_ceil(1024))),
            Err(error) => cx.fail(tr!("brush-share-write", error = crate::why(&error))),
        }
    }
}

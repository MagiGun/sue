//! File, Import, Scan: pages from a scanner. The system's scan dialog
//! asks for the scanner and its settings; each page becomes a layer of the
//! canvas in front, or a canvas of its own when none is open.
use std::path::{Path, PathBuf};
use std::time::Duration;

use sue_platform::fs;
use sue_platform::scan::{Scan, ScanError, available};
use sue_wm::AppletContext;

use super::{Landing, SuePaint};
use crate::commands::fold_since;

/// A scan asked for or under way.
#[derive(Debug, Default)]
pub(super) enum Scanning {
    #[default]
    No,
    /// Starts on the next frame, which has the window's context.
    Asked,
    Open(Scan),
}

/// Where the scanner writes, until its pages are read.
fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("sue-scan-{}", std::process::id()))
}

impl SuePaint {
    /// File, Import, Scan.
    pub(crate) fn ask_scan(&mut self, cx: &mut AppletContext<'_>) {
        if !available() {
            return cx.fail(tr!("scan-unavailable"));
        }
        // The dialog is the system's own: never without Sue's window.
        if !cx.view.interactive {
            return cx.notify(tr!("scan-no-window"));
        }
        if self.picture().is_some() && !self.layer_import_editable(&cx.world.arena, 1) {
            return cx.fail(tr!("timeline-import-locked"));
        }
        if matches!(self.files.scan, Scanning::No) {
            self.files.scan = Scanning::Asked;
        }
    }

    /// Follows the scan under way, once a frame.
    pub(in crate::studio) fn scan_frame(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
    ) {
        match &self.files.scan {
            Scanning::No => {}
            Scanning::Asked => {
                let wake = ctx.clone();
                match Scan::start(
                    folder(),
                    tr!("scan-name"),
                    Box::new(move || wake.request_repaint()),
                ) {
                    Ok(scan) => self.files.scan = Scanning::Open(scan),
                    Err(error) => {
                        self.files.scan = Scanning::No;
                        cx.fail(why(&error));
                    }
                }
            }
            Scanning::Open(scan) => {
                let Some(scanned) = scan.done() else {
                    // The scan wakes the frame when it ends; this is the
                    // net under it.
                    ctx.request_repaint_after(Duration::from_millis(500));
                    return;
                };
                self.files.scan = Scanning::No;
                match scanned {
                    Ok(pages) => self.take_scan(cx, &pages),
                    Err(error) => cx.fail(why(&error)),
                }
            }
        }
    }

    /// Brings in the scanned `pages` as one step and deletes their files.
    /// A page that cannot come in stays on disk, and its message says
    /// where.
    fn take_scan(&mut self, cx: &mut AppletContext<'_>, pages: &[PathBuf]) {
        let as_layers = self.picture().is_some();
        let at = self
            .placement_point(cx, None, self.viewport)
            .filter(|_| as_layers)
            .map(Landing::Flat);
        let mark = cx.history.cursor();
        for page in pages {
            self.files.loose = true;
            let read = fs::read(page)
                .map_err(|error| crate::why(&error))
                .and_then(|bytes| self.open_bytes_at(cx, page, &bytes, as_layers, at));
            self.files.loose = false;
            match read {
                Ok(()) => forget(page),
                Err(error) => cx.fail(tr!("cannot-read", path = page.display(), error = error)),
            }
        }
        if as_layers {
            fold_since(cx, mark, tr!("scan-name"));
        }
    }
}

/// Deletes a page that was read, and its folder once that is empty.
fn forget(page: &Path) {
    let _ = fs::remove_file(page);
    if let Some(dir) = page.parent().filter(|dir| *dir == folder()) {
        let _ = std::fs::remove_dir(dir);
    }
}

fn why(error: &ScanError) -> String {
    match error {
        ScanError::Unsupported => tr!("scan-unavailable"),
        ScanError::NoScanner => tr!("scan-no-scanner"),
        ScanError::Offline => tr!("scan-offline"),
        ScanError::Busy => tr!("scan-busy"),
        ScanError::NoPaper => tr!("scan-no-paper"),
        ScanError::Failed(why) => tr!("scan-failed", error = why),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::doc;
    use sue_core::{EntityId, PixelFormat, RasterTile2D};
    use sue_platform::scan::Scanned;

    /// The scanner is a stand in, so no dialog opens.
    fn scan(paint: &mut SuePaint, cx: &mut AppletContext<'_>, pages: Scanned) {
        paint.files.scan = Scanning::Open(Scan::with(Box::new(|| {}), move || pages));
        let ctx = egui::Context::default();
        for _ in 0..500 {
            paint.scan_frame(&ctx, cx);
            if matches!(paint.files.scan, Scanning::No) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the scan never ended");
    }

    #[test]
    fn scanned_pages_become_layers_in_one_step_and_their_files_go() {
        crate::canvas::with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let pages: Vec<PathBuf> = (0..2)
                .map(|page| {
                    let name = format!("sue-scan-test-{}-{page}.png", EntityId::new());
                    let path = std::env::temp_dir().join(name);
                    let sheet = RasterTile2D::new(20, 30, PixelFormat::Rgba8).unwrap();
                    fs::write(&path, sue_io::encode_png(&sheet).unwrap()).unwrap();
                    path
                })
                .collect();
            let layers = doc::layers(&cx.world.arena, picture).len();
            let depth = cx.history.depth();
            scan(paint, cx, Ok(pages.clone()));
            assert_eq!(paint.picture(), Some(picture));
            assert_eq!(doc::layers(&cx.world.arena, picture).len(), layers + 2);
            assert_eq!(cx.history.depth(), depth + 1);
            assert!(pages.iter().all(|page| !page.exists()));
            // Opened as a canvas, a page has no file to be saved to.
            let page = std::env::temp_dir().join(format!("sue-scan-test-{}.png", EntityId::new()));
            let sheet = RasterTile2D::new(20, 30, PixelFormat::Rgba8).unwrap();
            fs::write(&page, sue_io::encode_png(&sheet).unwrap()).unwrap();
            let open = std::mem::take(&mut paint.docs);
            scan(paint, cx, Ok(vec![page.clone()]));
            let new = paint.picture().unwrap();
            assert_ne!(new, picture);
            assert!(!page.exists());
            assert!(!paint.saved_at.contains_key(&new));
            assert_eq!(paint.clean.get(&new), Some(&u64::MAX), "asks at quit");
            paint.docs = open;
            // Cancelled, or no scanner: nothing changes.
            scan(paint, cx, Ok(Vec::new()));
            scan(paint, cx, Err(ScanError::NoScanner));
            assert_eq!(cx.history.depth(), depth + 1);
        });
    }
}

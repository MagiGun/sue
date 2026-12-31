//! What the screen shows of an endless canvas, as a PNG file: as large as
//! it is there, or larger. It has no size of its own, so there is nothing
//! else to export.

use std::path::Path;

use egui::{Ui, pos2};
use sue_picture::endless::World;
use sue_picture::endless::view::Frame;
use sue_wm::ui::form_grid;
use sue_wm::{AppletContext, FilePick, ShellRequest, Theme};

use super::Place;
use super::place::SIZE;
use crate::dialogs::{Dialog, Outcome, note, radios};
use crate::studio::exports::{Done, What, write_whole};
use crate::studio::files::{ask_export_destination, canvas_export_name, export_dir, free_path};
use crate::studio::{SuePaint, me_id};

/// How many times as large as on the screen it can be.
const TIMES: [u32; 3] = [1, 2, 4];

/// The longest side of a file, in pixels.
const LONGEST: u32 = 32_768;

/// The question how large the file is to be.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewExport {
    times: u32,
    /// What is seen, at the size of the screen.
    frame: Frame,
}

impl ViewExport {
    fn frame(&self, times: u32) -> Frame {
        let part = |way: [f64; 2]| way.map(|v| v / f64::from(times));
        Frame {
            size: self.frame.size.map(|v| v * times),
            right: part(self.frame.right),
            down: part(self.frame.down),
            ..self.frame.clone()
        }
    }

    pub(crate) fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let options: Vec<(u32, String)> = TIMES
            .into_iter()
            .map(|times| (times, self.frame(times)))
            .filter(|(times, frame)| *times == 1 || frame.size.iter().all(|v| *v <= LONGEST))
            .map(|(times, frame)| {
                let [width, height] = frame.size.map(|v| v.to_string());
                (
                    times,
                    tr!(
                        "endless-export-size",
                        times = times.to_string(),
                        width = width,
                        height = height
                    ),
                )
            })
            .collect();
        form_grid(ui, "sue-paint-endless-export", theme, |form| {
            form.row(&tr!("endless-export-as-large"), |ui| {
                ui.vertical(|ui| {
                    radios(
                        ui,
                        "sue-paint-endless-export",
                        &mut self.times,
                        &options,
                        theme,
                    );
                });
            });
        });
        note(ui, &tr!("endless-export-note"), theme);
        Outcome::Open
    }
}

/// What `place` shows in `viewport`, a pixel of the screen being one of
/// the picture.
pub(super) fn seen(place: &Place, viewport: egui::Rect, pixels_per_point: f32) -> Frame {
    let size = (viewport.size() * pixels_per_point).round();
    let at = |x: f32, y: f32| {
        let at = place.view.to_picture(viewport, SIZE, pos2(x, y));
        [at.x, at.y].map(f64::from)
    };
    let corner = at(viewport.left(), viewport.top());
    let way = |end: [f64; 2], pixels: f32| {
        [0, 1].map(|axis| (end[axis] - corner[axis]) / f64::from(pixels.max(1.0)))
    };
    // Measured over the whole width, so that no rounding is left in it.
    Frame {
        size: [size.x, size.y].map(|v| v.max(1.0) as u32),
        cell: place.cell.clone(),
        right: way(
            at(viewport.right(), viewport.top()),
            viewport.width() * pixels_per_point,
        ),
        down: way(
            at(viewport.left(), viewport.bottom()),
            viewport.height() * pixels_per_point,
        ),
        corner,
    }
}

impl SuePaint {
    /// Asks how large the view is to be exported. `false` when the picture
    /// in front is not an endless canvas.
    pub(crate) fn endless_export(&mut self, cx: &AppletContext<'_>) -> bool {
        if !self.endless(&cx.world.arena) {
            return false;
        }
        let scale = self
            .doc()
            .and_then(|doc| doc.endless.as_ref())
            .map_or(1.0, |plane| plane.pixels_per_point);
        if let Some(place) = self.endless_place() {
            self.dialog = Some(Dialog::ViewExport(ViewExport {
                times: 1,
                frame: seen(&place, self.viewport, scale),
            }));
        }
        true
    }

    /// Asks where to, or writes it at once where there is nobody to ask.
    pub(crate) fn endless_export_ok(&mut self, cx: &mut AppletContext<'_>, export: &ViewExport) {
        let Some(picture) = self.picture() else {
            return;
        };
        let frame = export.frame(export.times);
        let file = format!("{}.png", canvas_export_name(&cx.world.arena, picture));
        if ask_export_destination(cx) {
            let start = self.last_dir.clone().unwrap_or_else(|| export_dir(cx));
            self.files.view_export = Some(frame);
            cx.request(ShellRequest::PickFile(
                FilePick::save(Some(me_id()), "endless-view", &tr!("export"), &file)
                    .extensions(&["png"])
                    .starting_in(Some(start)),
            ));
        } else {
            let path = free_path(&export_dir(cx).join(&file));
            self.endless_export_to(cx, &path, frame);
        }
    }

    /// The file was picked.
    pub(crate) fn endless_export_picked(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if let Some(frame) = self.files.view_export.take() {
            self.endless_export_to(cx, path, frame);
        }
    }

    fn endless_export_to(&mut self, cx: &mut AppletContext<'_>, path: &Path, frame: Frame) {
        let Some(picture) = self.picture() else {
            return;
        };
        let (arena, to) = (cx.world.arena.clone(), path.to_path_buf());
        self.run_export(cx, What::View, path, move |steps| {
            let mut world = World::default();
            world.follow(&arena, picture);
            // The document is not held any longer than it takes.
            drop(arena);
            let stopped = |part: f32| {
                steps.set(part * 0.8);
                steps.go_on().is_err()
            };
            let Some(tile) = frame.paint(&world, true, &stopped) else {
                steps.go_on()?;
                return Err(tr!("this-picture-has-no-size"));
            };
            let bytes = sue_io::encode_for(&tile, "png", 90, crate::studio::JXL_EFFORT, None)?;
            write_whole(&to, &bytes, steps)?;
            Ok(Done {
                bytes: bytes.len(),
                files: 1,
                ..Done::default()
            })
        });
    }
}

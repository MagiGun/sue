//! New 2D Camera Folder. All cameras on a canvas share one output frame.

use egui::Ui;
use sue_core::{Arena, EntityId};
use sue_model::picture;
use sue_wm::{AppletContext, Theme, ui as wm_ui};

use super::{AnimDialog, Outcome, help, name_field_keys};
use crate::anim::setup::{self, OutputFrame};
use crate::dialogs::Dialog;
use crate::studio::SuePaint;
use crate::{anim, camera};

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    canvas: [u32; 2],
    locked: bool,
    name: String,
    size: [u32; 2],
    defaults: (String, [u32; 2]),
}

impl SuePaint {
    pub(crate) fn ask_camera_folder(&mut self, arena: &Arena) {
        let Some(picture) = self.picture() else {
            return;
        };
        let Some(canvas) = arena.get_by_id(picture).ok().and_then(picture::size) else {
            return;
        };
        if self.dialog.is_some() || self.world_stroke_active() {
            return;
        }
        let (name, locked) = camera::next_camera(arena, picture);
        let size = OutputFrame::of(arena, picture).map_or(canvas, |frame| frame.size);
        self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Camera(Form {
            picture,
            canvas,
            locked,
            defaults: (name.clone(), size),
            name,
            size,
        }))));
        // The Timeline palette can open this without going through run().
        self.record_auto("anim.layer.camera");
        if let Some(index) = self.auto.recording
            && let Some(action) = self.auto.sets.get(index)
        {
            self.auto.dialog_step = action.steps.len().checked_sub(1);
        }
    }
}

impl Form {
    pub(crate) fn valid(&self) -> bool {
        !self.name.trim().is_empty()
    }

    pub(super) fn ui(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        let mut entered = false;
        wm_ui::form_grid(ui, "anim-camera-folder", theme, |grid| {
            let label = tr!("camera-folder-name");
            grid.row(&label, |ui| {
                let field = wm_ui::text_field("anim-camera-name", &mut self.name)
                    .label(&label)
                    .show(ui, theme);
                entered = name_field_keys(ui, &field);
            });
            grid.section(&tr!("size-of-output-frame"));
            for (axis, label) in [tr!("form-width"), tr!("form-height")]
                .into_iter()
                .enumerate()
            {
                grid.row(&label, |ui| {
                    let mut value = f64::from(self.size[axis]);
                    if wm_ui::number_field(("anim-camera-size", axis), &mut value)
                        .label(&label)
                        .range(1.0..=f64::from(self.canvas[axis]))
                        .decimals(0)
                        .suffix(&tr!("px"))
                        .enabled(!self.locked)
                        .show(ui, theme)
                        .changed()
                    {
                        self.size[axis] = value.round() as u32;
                    }
                });
            }
        });
        if !self.valid() {
            help(ui, &tr!("camera-folder-name-required"), theme);
            return Outcome::Invalid;
        }
        if self.locked {
            help(ui, &tr!("camera-output-locked"), theme);
        }
        if entered { Outcome::Ok } else { Outcome::Open }
    }

    // Keep automatic numbering and the destination canvas size when the
    // user left them alone. The final field can contain commas.
    pub(crate) fn action(&self) -> String {
        let name = if self.name == self.defaults.0 {
            ""
        } else {
            self.name.trim()
        };
        let [w, h] = if self.locked || self.size == self.defaults.1 {
            [0; 2]
        } else {
            self.size
        };
        format!("camera:{w},{h},{name}")
    }

    pub(crate) fn replay(&mut self, text: &str) -> bool {
        let mut parts = text.splitn(3, ',');
        let mut number = || parts.next()?.parse::<u32>().ok();
        let (Some(w), Some(h), Some(name)) = (number(), number(), parts.next()) else {
            return false;
        };
        if (w == 0) != (h == 0) || name.contains(['\r', '\n']) {
            return false;
        }
        if !self.locked && w > 0 {
            self.size = [w.min(self.canvas[0]), h.min(self.canvas[1])];
        }
        if !name.trim().is_empty() {
            self.name = name.trim().to_owned();
        }
        true
    }

    pub(super) fn apply(self, paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let picture = self.picture;
        if !self.valid()
            || paint.picture() != Some(picture)
            || arena.get_by_id(picture).ok().and_then(picture::size) != Some(self.canvas)
        {
            return;
        }
        let (mut edit, folder) =
            camera::new_camera_named(arena, picture, paint.layer(), self.name.trim());
        let original = OutputFrame::of(arena, picture);
        let mut output = original.unwrap_or_else(|| OutputFrame::filling(self.canvas));
        if !self.locked && self.size != self.defaults.1 && !camera::next_camera(arena, picture).1 {
            resize(&mut output, self.canvas, self.size);
        }
        if original != Some(output) {
            edit = edit.then(output.apply(picture));
        }
        if SuePaint::apply(cx, edit) {
            paint.clean.insert(picture, u64::MAX);
            let track = anim::timeline(&cx.world.arena, picture)
                .and_then(|sequence| setup::track_of_layer(sequence, folder));
            if let Some(doc) = paint.doc_mut() {
                doc.layer = Some(folder);
                doc.track = track.unwrap_or(doc.track);
                doc.picked.clear();
                doc.mask_edit = false;
            }
        }
    }
}

/// Retain an existing overflow anchor. With plain margins keep the old
/// centre as far as the canvas permits. Never resize the artwork.
fn resize(output: &mut OutputFrame, canvas: [u32; 2], size: [u32; 2]) {
    let size = [size[0].clamp(1, canvas[0]), size[1].clamp(1, canvas[1])];
    if output.overflow.is_none() {
        let margins = |axis: usize, before: u32| {
            let room = canvas[axis] - size[axis];
            let centre = i64::from(before) * 2 + i64::from(output.size[axis]);
            let start = ((centre - i64::from(size[axis])) / 2).clamp(0, i64::from(room)) as u32;
            [start, room - start]
        };
        let [left, right] = margins(0, output.blank[2]);
        let [top, bottom] = margins(1, output.blank[0]);
        output.blank = [top, bottom, left, right];
    }
    output.size = size;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::with_test_layers;

    fn form(paint: &mut SuePaint) -> &mut Form {
        let Some(Dialog::Anim(dialog)) = &mut paint.dialog else {
            panic!("camera dialog")
        };
        let AnimDialog::Camera(form) = dialog.as_mut() else {
            panic!("camera setup")
        };
        form
    }

    #[test]
    fn camera_track_and_output_are_one_edit_and_later_cameras_share_it() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let create = anim::new_timeline(&cx.world.arena, picture, 12, 12);
            assert!(SuePaint::apply(cx, create));
            let depth = cx.history.depth();
            paint.run("anim.layer.camera", cx);
            let first = form(paint);
            assert!(!first.locked);
            assert_eq!(first.size, [80, 40]);
            first.name = "   ".into();
            assert!(!first.valid());
            first.name = "  Pan left ".into();
            first.size = [50, 24];
            let dialog = paint.dialog.take().unwrap();
            paint.dialog_ok(cx, dialog);
            let folder = paint.layer().unwrap();
            assert!(camera::is_camera(&cx.world.arena, folder));
            assert_eq!(cx.world.arena.get_by_id(folder).unwrap().name(), "Pan left");
            let sequence = anim::timeline(&cx.world.arena, picture).unwrap();
            let track = setup::track_of_layer(sequence, folder).unwrap();
            assert_eq!(sequence.tracks[track].name, "Pan left");
            assert_eq!(paint.doc().unwrap().track, track);
            let output = OutputFrame::of(&cx.world.arena, picture).unwrap();
            assert_eq!(output.rect(), [15, 8, 50, 24]);
            assert_eq!(output.canvas_size(), [80, 40]);
            assert_eq!(cx.history.depth(), depth + 1);
            assert!(cx.undo(false).unwrap());
            assert!(cx.world.arena.get_by_id(folder).is_err());
            assert_eq!(OutputFrame::of(&cx.world.arena, picture), None);
            assert!(cx.undo(true).unwrap());
            assert!(camera::is_camera(&cx.world.arena, folder));
            assert_eq!(OutputFrame::of(&cx.world.arena, picture), Some(output));

            paint.run("anim.layer.camera", cx);
            let next = form(paint);
            assert!(next.locked);
            assert!(next.replay("12,10,Tilt"));
            assert_eq!(next.size, output.size);
            next.size = [12, 10];
            let dialog = paint.dialog.take().unwrap();
            paint.dialog_ok(cx, dialog);
            assert_ne!(paint.layer(), Some(folder));
            assert_eq!(OutputFrame::of(&cx.world.arena, picture), Some(output));
            assert_eq!(cx.history.depth(), depth + 2);
        });
    }

    #[test]
    fn camera_recording_drops_cancel_and_replays_custom_settings_without_waiting() {
        with_test_layers(vec![], |paint, cx, _| {
            let picture = paint.picture().unwrap();
            let depth = cx.history.depth();
            let index = paint.auto.sets.len();
            paint.auto.sets.push(Default::default());
            paint.auto.recording = Some(index);
            paint.run("anim.layer.camera", cx);
            assert_eq!(form(paint).action(), "camera:0,0,");
            let dialog = paint.dialog.take().unwrap();
            paint.dialog_cancel(cx, dialog);
            assert!(paint.auto.sets[index].steps.is_empty());
            assert_eq!(cx.history.depth(), depth);

            paint.anim_command("anim.layer.camera", cx);
            let first = form(paint);
            first.name = "Tilt, then pan".into();
            first.size = [40, 30];
            let dialog = paint.dialog.take().unwrap();
            paint.dialog_ok(cx, dialog);
            paint.auto.recording = None;
            assert_eq!(paint.auto.sets[index].steps, ["anim.layer.camera"]);
            assert_eq!(
                paint.auto.sets[index].settings(0),
                Some("camera:40,30,Tilt, then pan")
            );
            assert!(cx.undo(false).unwrap());
            paint.play_auto(index, cx);
            assert!(paint.dialog.is_none());
            assert_eq!(cx.history.depth(), depth + 1);
            assert_eq!(
                OutputFrame::of(&cx.world.arena, picture).unwrap().size,
                [40, 30]
            );
            assert_eq!(
                cx.world
                    .arena
                    .get_by_id(paint.layer().unwrap())
                    .unwrap()
                    .name(),
                "Tilt, then pan"
            );
        });
    }

    #[test]
    fn editing_the_first_frame_preserves_overflow_placement_and_title_safe() {
        let mut output = OutputFrame {
            size: [320, 180],
            title_safe: true,
            overflow: Some(setup::Overflow {
                size: [320, 540],
                anchor: 1,
                offset: [0, 12],
            }),
            blank: [0; 4],
        };
        resize(&mut output, [320, 540], [300, 160]);
        assert_eq!(output.rect(), [10, 12, 300, 160]);
        assert_eq!(output.canvas_size(), [320, 540]);
        assert!(output.title_safe);
    }
}

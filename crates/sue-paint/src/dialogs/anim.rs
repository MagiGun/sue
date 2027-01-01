//! The animation dialogs: Onion Skin Settings, Edit Timeline, Export
//! Timelapse, and those of the timeline: New Timeline, Change Settings,
//! the movie, image sequence, animated picture and cels exports, Audio
//! Clip Settings and a timeline label.

use egui::{RichText, Ui};
use sue_core::Rate;
use sue_wm::{AppletContext, Theme};

use super::{Outcome, ok_cancel};
use crate::doc;
use crate::studio::SuePaint;

mod camera;
mod cells;
mod goto;
mod sheet;
mod sprites;
mod tag;

/// Onion Skin Settings, as Clip Studio Paint lays them out: how many cels
/// show before and after, their colors, and how faint they are.
pub(super) fn onion_ui(ui: &mut Ui, onion: &mut crate::anim::Onion, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let modes: Vec<String> = crate::anim::Onion::MODES
        .iter()
        .map(|name| crate::localize(name))
        .collect();
    wm_ui::form_grid(ui, "anim-onion-form", theme, |grid| {
        // No section titles: the labels say it, and the form fits the
        // dialog with room for the opacity rows.
        for (salt, name, count) in [
            (
                "anim-onion-before",
                tr!("onion-cels-before"),
                &mut onion.before,
            ),
            (
                "anim-onion-after",
                tr!("onion-cels-after"),
                &mut onion.after,
            ),
        ] {
            grid.row(&name, |ui| {
                whole(ui, salt, count, 0..=10, "", theme);
            });
        }
        grid.row(&tr!("color-mode"), |ui| {
            let mut chosen = usize::from(onion.mode.min(2));
            if wm_ui::dropdown("anim-onion-mode", &mut chosen, &modes)
                .show(ui, theme)
                .changed()
            {
                onion.mode = u8::try_from(chosen).unwrap_or(0);
            }
        });
        for (name, color) in [
            (tr!("onion-color-before"), &mut onion.before_color),
            (tr!("onion-color-after"), &mut onion.after_color),
        ] {
            grid.row(&name, |ui| {
                let mut rgba = [color[0], color[1], color[2], 255];
                if sue_wm::color_button(ui, &name, &mut rgba, false, theme).changed {
                    *color = [rgba[0], rgba[1], rgba[2]];
                }
            });
        }
        let mut specify = onion.opacity.is_some();
        grid.row("", |ui| {
            tick(
                ui,
                "anim-onion-specify",
                &tr!("specify-opacity-level"),
                &mut specify,
                theme,
            );
        });
        if specify != onion.opacity.is_some() {
            onion.opacity = specify.then_some((0.8, 0.1));
        }
        if let Some((start, step)) = onion.opacity.as_mut() {
            for (salt, name, value) in [
                ("anim-onion-start", tr!("onion-start-opacity"), start),
                ("anim-onion-step", tr!("onion-step-opacity"), step),
            ] {
                grid.row(&name, |ui| {
                    let mut percent = (f64::from(*value) * 100.0).round();
                    if wm_ui::number_field(salt, &mut percent)
                        .range(0.0..=100.0)
                        .decimals(0)
                        .suffix(" %")
                        .label(&name)
                        .show(ui, theme)
                        .changed()
                    {
                        *value = (percent / 100.0) as f32;
                    }
                });
            }
        }
    });
    ok_cancel(ui, &mut outcome);
    outcome
}

/// Change Frame Rate (Edit Timeline): frames a second and length in
/// frames. The rest of a timeline's settings are in Change Settings.
pub(super) fn timeline_ui(
    ui: &mut Ui,
    rate: &mut Rate,
    length: &mut u32,
    theme: &Theme,
) -> Outcome {
    let mut outcome = Outcome::Open;
    wm_ui::form_grid(ui, "anim-edit-timeline", theme, |grid| {
        super::frame_rate::row(grid, "anim-edit-fps", rate, theme);
        grid.row(&tr!("form-playback-time"), |ui| {
            whole(
                ui,
                "anim-edit-length",
                length,
                1..=crate::anim::MAX_TIMELINE_FRAMES,
                &tr!("frames"),
                theme,
            );
        });
    });
    ok_cancel(ui, &mut outcome);
    outcome
}

impl SuePaint {
    /// Changes the timeline's frame rate and length.
    pub(super) fn timeline_ok(&mut self, cx: &mut AppletContext<'_>, rate: Rate, length: u32) {
        if !Self::check_timeline_length(cx, length) {
            return;
        }
        if let Some(picture) = self.picture()
            && length < crate::anim::length(&cx.world.arena, picture)
            && let Some(sequence) = crate::anim::timeline(&cx.world.arena, picture)
            && let Err(error) = crate::anim::xdts::check_duration(sequence, length)
        {
            return cx.fail(error);
        }
        if let Some(picture) = self.picture()
            && let Some(edit) =
                crate::anim::edit_timeline_at_rate(&cx.world.arena, picture, rate, length)
        {
            Self::apply(cx, edit);
        }
    }

    /// Keeps the onion skin settings on the picture and shows it.
    pub(super) fn onion_ok(&mut self, cx: &mut AppletContext<'_>, onion: &crate::anim::Onion) {
        if let Some(picture) = self.picture() {
            let edit = doc::Edit::new(tr!("onion-skin-settings")).then(
                sue_core::txn::SetProperty::new(picture, crate::anim::ONION, onion.to_text()),
            );
            if Self::apply(cx, edit) {
                // The settings are for seeing it.
                self.onion = true;
            }
        }
    }
}

impl AnimDialog {
    /// Asks how the sprite sheet `sheet` is cut.
    pub(crate) fn cells(name: String, sheet: sue_core::RasterTile2D) -> Self {
        Self::Cells(cells::Form::new(name, sheet))
    }
}

// ----- The timeline's dialogs -------------------------------------------------

use crate::panels::timeline::forms::{
    Animated, AnimatedForm, AssignManyForm, AudioClipForm, CelsForm, InsertForm, LabelForm,
    MOST_PERCENT, MovieForm, MoviePlan, Range, RepeatForm, SequenceForm, TimelineForm,
    TrackNoteForm,
};
use sue_io::sheet::MOST_SCALE;
use sue_wm::ui::{self as wm_ui, TextRole};

/// A dialog of the timeline, kept while it is open.
#[derive(Clone, Debug)]
pub(crate) enum AnimDialog {
    /// Move the playhead without changing the timeline.
    GoToFrame(goto::Form),
    /// Choose one XDTS table or confirm a cel-only CSV export.
    Sheet(sheet::Form),
    /// The name and output frame of a new 2D camera folder.
    Camera(camera::Form),
    /// New Timeline, or Change Settings of the one shown.
    Timeline(TimelineForm),
    /// File, Export Animation, Movie.
    Movie(MovieForm, MoviePlan),
    /// File, Export Animation, Image Sequence.
    Sequence(SequenceForm),
    /// Animated GIF, Animated Sticker (APNG), Animated WebP.
    Animated(AnimatedForm),
    /// Import, Sprite Sheet: how the sheet is cut.
    Cells(cells::Form),
    /// Sprite Sheet, with the frames it covers and the timeline's tags.
    Sprites(
        crate::panels::timeline::SheetForm,
        Range,
        Vec<crate::anim::tags::Tag>,
    ),
    /// One of those three for several cuts, from the Cut List to the
    /// render queue.
    Cuts(Box<crate::panels::timeline::CutsExport>),
    /// Whether they may replace files that are there already.
    CutsReplace(Box<crate::panels::timeline::CutsJobs>),
    /// Export Animation Cels.
    Cels(CelsForm),
    /// Audio Clip Settings.
    AudioClip(AudioClipForm),
    /// A timeline label's name.
    Label(LabelForm),
    /// A named run of frames.
    Tag(tag::Form),
    /// Stopping Record Timelapse: keep what was recorded, or delete it
    /// (`true`). It holds the frames kept so far.
    StopTimelapse(bool, usize),
    /// Insert Frame: how many, where and how.
    Insert(InsertForm),
    /// Repeat the selected exposures and curves on their tracks.
    Repeat(RepeatForm),
    /// A saved motion, its timing and its destination preview.
    Motion(Box<crate::panels::timeline::presets::Form>),
    /// Raster pin bindings and displacement keys.
    Pins(Box<crate::panels::timeline::pins::Form>),
    /// Timeline shots, held panels and the timed animatic preview.
    Board(Box<crate::panels::timeline::storyboard::Form>),
    /// Export Edit List: the format and the shots' files.
    CutExport(Box<crate::panels::timeline::storyboard::cut::ExportForm>),
    /// Import Edit List: what a revised cut changes.
    CutReview(Box<crate::panels::timeline::storyboard::cut::Review>),
    /// A named track label: its name and range.
    TrackNote(TrackNoteForm),
    /// Assign Multiple Cels: which cels, from which frame, how long each.
    AssignMany(AssignManyForm),
}

impl AnimDialog {
    /// The dialog's title.
    pub(super) fn title(&self) -> String {
        match self {
            Self::GoToFrame(_) => tr!("go-to-frame"),
            Self::Sheet(form) => form.title(),
            Self::Camera(_) => tr!("camera-folder-2d"),
            Self::Timeline(form) if form.new => tr!("new-timeline-2"),
            Self::Timeline(_) => tr!("change-settings"),
            Self::Movie(..) => tr!("movie-export-settings"),
            Self::Sequence(_) => tr!("image-sequence-export-settings"),
            Self::Animated(form) => match form.kind {
                Animated::Gif => tr!("animated-gif-export-settings"),
                Animated::Apng => tr!("animated-png-export-settings"),
                Animated::WebP => tr!("animated-webp-export-settings"),
            },
            Self::Sprites(..) => tr!("sprite-sheet"),
            Self::Cells(_) => tr!("import-sprite-sheet"),
            Self::Cuts(export) => export.settings.title(),
            Self::CutsReplace(_) => tr!("cuts-queue-replace-title"),
            Self::Cels(_) => tr!("export-animation-cels"),
            Self::AudioClip(_) => tr!("audio-clip-settings"),
            Self::Label(_) => tr!("timeline-label"),
            Self::Tag(form) => form.title(),
            Self::StopTimelapse(..) => tr!("stop-recording-timelapse"),
            Self::Insert(_) => tr!("insert-frame"),
            Self::Repeat(_) => tr!("repeat-selection"),
            Self::Motion(_) => tr!("motion-presets"),
            Self::Pins(_) => tr!("anim-pins"),
            Self::Board(_) => tr!("board-title"),
            Self::CutExport(_) => tr!("cut-export-title"),
            Self::CutReview(_) => tr!("cut-import-title"),
            Self::TrackNote(_) => tr!("track-label"),
            Self::AssignMany(_) => tr!("assign-multiple-cels"),
        }
    }

    /// Its size before the screen clamps it: as many rows as it has, each
    /// a regular row and its gap.
    pub(super) fn size(&self) -> egui::Vec2 {
        let row = wm_ui::Density::Regular.row();
        let rows: f32 = match self {
            Self::GoToFrame(_) => return egui::Vec2::new(row * 11., row * 6.),
            Self::Sheet(_) => 5.0,
            Self::Camera(_) => 5.5,
            Self::Timeline(_) => 11.5,
            Self::Movie(..) => 11.5,
            Self::Sequence(_) => 16.0,
            Self::Animated(_) => 10.0,
            Self::Sprites(..) => 12.0,
            Self::Cells(_) => return egui::Vec2::new(row * 17.0, row * 20.0),
            Self::Cuts(export) => return export.settings.size() + egui::Vec2::Y * row * 3.0,
            Self::CutsReplace(_) => 4.0,
            Self::Cels(_) => return egui::Vec2::new(row * 19.0, row * 11.0),
            Self::AudioClip(_) => return egui::Vec2::new(row * 18.0, row * 20.0),
            Self::CutExport(_) => return egui::Vec2::new(row * 17.0, row * 12.0),
            Self::CutReview(_) => return egui::Vec2::new(row * 19.0, row * 16.0),
            Self::Label(_) | Self::StopTimelapse(..) => 4.0,
            Self::Insert(_) | Self::TrackNote(_) => 5.5,
            Self::Repeat(_) => 6.5,
            Self::Tag(_) => 8.0,
            Self::Motion(_) => return egui::Vec2::new(row * 16.5, row * 15.0),
            Self::Pins(_) | Self::Board(_) => return egui::Vec2::new(row * 29.0, row * 20.0),
            Self::AssignMany(_) => 9.0,
        };
        egui::Vec2::new(row * 15.0, row * (rows + 2.0) * 1.2)
    }

    /// Draws it; the answer says whether it stays open.
    pub(super) fn ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &sue_core::Arena) -> Outcome {
        match self {
            Self::GoToFrame(form) => form.ui(ui, theme),
            Self::Sheet(form) => form.ui(ui, theme),
            Self::Camera(form) => form.ui(ui, theme),
            Self::Timeline(form) => timeline_form_ui(ui, form, theme),
            Self::Movie(form, plan) => movie_ui(ui, form, plan, theme),
            Self::Sequence(form) => sequence_ui(ui, form, theme),
            Self::Animated(form) => animated_ui(ui, form, theme),
            Self::Cells(form) => form.ui(ui, theme),
            Self::Sprites(form, range, tags) => sprites::ui(ui, form, range, tags, theme),
            Self::Cuts(export) => {
                if export.may_join() {
                    wm_ui::form_grid(ui, "cuts-queue-form", theme, |grid| {
                        grid.row(&tr!("cuts-queue-files"), |ui| {
                            let ways = [tr!("cuts-queue-each"), tr!("cuts-queue-joined")];
                            let now = usize::from(export.joined);
                            let strip = wm_ui::segmented("cuts-queue-files", &ways, Some(now));
                            if let Some(way) = strip.show(ui, theme).picked {
                                export.joined = way == 1;
                            }
                        });
                    });
                }
                for note in export.notes(arena) {
                    help(ui, &note, theme);
                }
                export.settings.ui(ui, theme, arena)
            }
            Self::CutsReplace(jobs) => {
                help(ui, &jobs.question(), theme);
                Outcome::Open
            }
            Self::Cels(form) => cels_ui(ui, form, theme),
            Self::AudioClip(form) => audio_clip_ui(ui, form, theme, arena),
            Self::Label(form) => label_ui(ui, form, theme),
            Self::Tag(form) => form.ui(ui, theme),
            Self::StopTimelapse(delete, frames) => stop_timelapse_ui(ui, delete, *frames, theme),
            Self::Insert(form) => insert_ui(ui, form, theme),
            Self::Repeat(form) => repeat_ui(ui, form, theme),
            Self::Motion(form) => {
                form.ui(ui, theme);
                Outcome::Open
            }
            Self::Pins(form) => {
                form.ui(ui, theme, arena);
                Outcome::Open
            }
            Self::Board(form) => {
                if form.ui(ui, theme, arena) {
                    Outcome::Ok
                } else {
                    Outcome::Open
                }
            }
            Self::CutExport(form) => form.ui(ui, theme),
            Self::CutReview(form) => {
                form.ui(ui, theme);
                Outcome::Open
            }
            Self::TrackNote(form) => track_note_ui(ui, form, theme),
            Self::AssignMany(form) => assign_many_ui(ui, form, theme),
        }
    }
}

impl SuePaint {
    /// What OK does in a dialog of the timeline.
    pub(super) fn anim_dialog_ok(&mut self, cx: &mut AppletContext<'_>, dialog: AnimDialog) {
        match dialog {
            AnimDialog::GoToFrame(form) => form.apply(self, &cx.world.arena),
            AnimDialog::Sheet(form) => form.apply(self, cx),
            AnimDialog::Camera(form) => form.apply(self, cx),
            AnimDialog::Timeline(form) => self.timeline_form_ok(cx, &form),
            AnimDialog::Movie(form, _) => self.ask_movie_file(cx, form),
            AnimDialog::Sequence(form) => self.ask_sequence_file(cx, form),
            AnimDialog::Animated(form) => self.ask_animated_file(cx, form),
            AnimDialog::Cells(form) => form.apply(self, cx),
            AnimDialog::Sprites(form, range, _) => self.ask_sheet_file(cx, form, range),
            AnimDialog::Cuts(export) => self.ask_cuts_folder(cx, *export),
            AnimDialog::CutsReplace(jobs) => self.queue_cuts(cx, *jobs),
            AnimDialog::Cels(form) => self.ask_cels_file(cx, form),
            AnimDialog::AudioClip(form) => self.audio_clip_ok(cx, &form),
            AnimDialog::Label(form) => self.label_ok(cx, &form),
            AnimDialog::Tag(form) => form.apply(self, cx),
            AnimDialog::StopTimelapse(delete, _) => self.stop_timelapse(cx, delete),
            AnimDialog::Insert(form) => self.insert_frames(cx, &form),
            AnimDialog::Repeat(form) => self.repeat_frames(cx, &form),
            AnimDialog::Motion(form) => self.motion_ok(cx, form),
            AnimDialog::Pins(form) => self.pins_ok(cx, &form),
            AnimDialog::Board(form) => self.storyboard_ok(cx, form),
            AnimDialog::CutExport(form) => self.cut_export_ok(cx, &form),
            AnimDialog::CutReview(form) => self.cut_review_ok(cx, &form),
            AnimDialog::TrackNote(form) => self.track_note_ok(cx, &form),
            AnimDialog::AssignMany(form) => self.assign_many_ok(cx, &form),
        }
    }
}

/// A line of muted help under a form.
fn help(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        RichText::new(text)
            .font(theme.text_font(TextRole::Caption))
            .color(theme.text_muted()),
    );
}

/// A whole number in a field, kept inside `range`. `true` when changed.
fn whole(
    ui: &mut Ui,
    salt: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
    theme: &Theme,
) -> bool {
    let mut number = f64::from(*value);
    let changed = wm_ui::number_field(salt, &mut number)
        .range(f64::from(*range.start())..=f64::from(*range.end()))
        .decimals(0)
        .suffix(suffix)
        .show(ui, theme)
        .changed();
    if changed {
        *value = number.round().max(0.0) as u32;
    }
    changed
}

/// A number of seconds in a field, 0 to `most`.
fn seconds(ui: &mut Ui, salt: &str, value: &mut f64, most: f64, theme: &Theme) {
    wm_ui::number_field(salt, value)
        .range(0.0..=most.max(0.0))
        .decimals(2)
        .step(0.1)
        .suffix(" s")
        .show(ui, theme);
}

/// A box that is ticked or not.
fn tick(ui: &mut Ui, salt: &str, label: &str, on: &mut bool, theme: &Theme) {
    if wm_ui::checkbox(salt, label, *on).show(ui, theme).clicked() {
        *on = !*on;
    }
}

fn archive_option(ui: &mut Ui, archive: &mut bool, theme: &Theme) {
    if crate::panels::timeline::forms::archive_required() {
        help(ui, &tr!("animation-zip-delivery"), theme);
    } else {
        tick(ui, "anim-zip", &tr!("animation-zip-option"), archive, theme);
    }
}

/// The range of frames an export covers: all, the played ones, some or
/// those of a tag.
fn range_rows(
    grid: &mut wm_ui::FormGrid<'_, '_>,
    range: &mut Range,
    tags: &[crate::anim::tags::Tag],
    theme: &Theme,
) {
    let choices = Range::choices(tags);
    grid.row(&tr!("export-range"), |ui| {
        let mut chosen = range.index(tags);
        if wm_ui::dropdown("anim-export-range", &mut chosen, &choices)
            .show(ui, theme)
            .changed()
        {
            *range = match chosen {
                0 => Range::All,
                1 => Range::Played,
                2 => Range::Frames(1, 24),
                tag => tags.get(tag - 3).map_or(Range::All, Range::of),
            };
        }
    });
    if let Range::Frames(from, to) = range {
        grid.row(&tr!("export-range-from"), |ui| {
            whole(ui, "anim-export-from", from, 1..=100_000, "", theme);
        });
        grid.row(&tr!("export-range-to"), |ui| {
            whole(ui, "anim-export-to", to, 1..=100_000, "", theme);
        });
    }
}

/// The names of the picture formats, in `sue_io::PICTURE_SAVE_TYPES`'s
/// order.
fn picture_formats() -> Vec<String> {
    sue_io::PICTURE_SAVE_TYPES
        .iter()
        .map(|(name, extensions)| format!("{name} (.{})", extensions.first().unwrap_or(&"")))
        .collect()
}

/// New Timeline and Change Settings.
fn timeline_form_ui(ui: &mut Ui, form: &mut TimelineForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    wm_ui::form_grid(ui, "anim-timeline-form", theme, |grid| {
        grid.row(&tr!("timeline-name"), |ui| {
            wm_ui::text_field("anim-timeline-name", &mut form.name).show(ui, theme);
        });
        super::frame_rate::row(grid, "anim-timeline-fps", &mut form.rate, theme);
        grid.row(&tr!("form-playback-time"), |ui| {
            let was = form.length;
            if whole(
                ui,
                "anim-timeline-length",
                &mut form.length,
                1..=crate::anim::MAX_TIMELINE_FRAMES,
                &tr!("frames"),
                theme,
            ) && form.end == was
            {
                // A range that ran to the end keeps running to it.
                form.end = form.length;
            }
        });
        grid.section(&tr!("playback-range"));
        grid.row(&tr!("first-frame-played"), |ui| {
            whole(
                ui,
                "anim-timeline-start",
                &mut form.start,
                1..=crate::anim::MAX_TIMELINE_FRAMES,
                "",
                theme,
            );
        });
        grid.row(&tr!("last-frame-played"), |ui| {
            whole(
                ui,
                "anim-timeline-end",
                &mut form.end,
                1..=crate::anim::MAX_TIMELINE_FRAMES,
                "",
                theme,
            );
        });
        grid.section(&tr!("timeline-sheet"));
        grid.row(&tr!("scene-number"), |ui| {
            whole(
                ui,
                "anim-timeline-scene",
                &mut form.scene,
                0..=9999,
                "",
                theme,
            );
        });
        grid.row(&tr!("shot-number"), |ui| {
            whole(
                ui,
                "anim-timeline-shot",
                &mut form.shot,
                0..=9999,
                "",
                theme,
            );
        });
        grid.row(&tr!("division-line-every"), |ui| {
            whole(
                ui,
                "anim-timeline-division",
                &mut form.division,
                1..=1000,
                &tr!("frames"),
                theme,
            );
        });
    });
    form.end = form.end.clamp(1, form.length.max(1));
    form.start = form.start.clamp(1, form.end);
    if form.name.trim().is_empty() {
        help(ui, &tr!("a-timeline-needs-a-name"), theme);
    }
    ok_cancel(ui, &mut outcome);
    if form.name.trim().is_empty() {
        outcome = Outcome::Invalid;
    }
    outcome
}

// Use the same exact conversion and reset control for movies and image sequences.
fn export_rate(grid: &mut wm_ui::FormGrid<'_, '_>, source: Rate, target: &mut Rate, theme: &Theme) {
    super::frame_rate::row_up_to(grid, "anim-output-fps", target, 240, theme);
    if *target != source
        && grid.wide(|ui| {
            wm_ui::button("anim-output-match", &tr!("sequence-match-timeline"))
                .show(ui, theme)
                .clicked()
        })
    {
        *target = source;
    }
    if *target != source {
        help(
            grid.ui(),
            &tr!(
                "movie-rate-conversion",
                source = source.to_string(),
                target = target.to_string()
            ),
            theme,
        );
    } else if target.denominator() != 1 {
        help(
            grid.ui(),
            &tr!("fps-of-the-timeline", value = target.to_string()),
            theme,
        );
    }
}

/// The movie export settings of D22: the format (MP4 first where the
/// system has an encoder), size, frame rate, quality, 2D camera, sound and
/// range.
fn movie_ui(ui: &mut Ui, form: &mut MovieForm, plan: &MoviePlan, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let names: Vec<String> = form
        .formats
        .iter()
        .map(|format| sue_lang::translate("io", format.name()))
        .collect();
    let qualities: Vec<String> = sue_io::MovieQuality::ALL
        .iter()
        .map(|quality| sue_lang::translate("io", quality.name()))
        .collect();
    wm_ui::form_grid(ui, "anim-movie-form", theme, |grid| {
        grid.row(&tr!("movie-format"), |ui| {
            wm_ui::dropdown("anim-movie-format", &mut form.format, &names).show(ui, theme);
        });
        grid.row(&tr!("form-width"), |ui| {
            let mut width = form.size[0];
            if whole(ui, "anim-movie-width", &mut width, 1..=8192, " px", theme) {
                form.set_width(width);
            }
        });
        grid.row(&tr!("form-height"), |ui| {
            let mut height = form.size[1];
            if whole(ui, "anim-movie-height", &mut height, 1..=8192, " px", theme) {
                form.set_height(height);
            }
        });
        grid.row("", |ui| {
            tick(
                ui,
                "anim-movie-shape",
                &tr!("keep-the-shape"),
                &mut form.keep_shape,
                theme,
            );
        });
        export_rate(grid, form.source_rate, &mut form.rate, theme);
        if form.chosen().has_quality() {
            grid.row(&tr!("movie-quality"), |ui| {
                let mut chosen = sue_io::MovieQuality::ALL
                    .iter()
                    .position(|quality| *quality == form.quality)
                    .unwrap_or(1);
                if wm_ui::dropdown("anim-movie-quality", &mut chosen, &qualities)
                    .show(ui, theme)
                    .changed()
                {
                    form.quality = sue_io::MovieQuality::ALL[chosen];
                }
            });
        }
        grid.row("", |ui| {
            tick(
                ui,
                "anim-movie-camera",
                &tr!("apply-2d-camera-effects"),
                &mut form.camera,
                theme,
            );
        });
        if form.has_sound {
            let carries = form.chosen().carries_sound();
            grid.row("", |ui| {
                ui.add_enabled_ui(carries, |ui| {
                    tick(
                        ui,
                        "anim-movie-sound",
                        &tr!("with-the-timeline-sound"),
                        &mut form.sound,
                        theme,
                    );
                });
            });
        }
        range_rows(grid, &mut form.range, &[], theme);
    });
    let format = form.chosen();
    let settings = form.settings();
    if let Err(error) = settings.check(format) {
        help(ui, &sue_lang::translate("io", error.text()), theme);
    } else if settings.is_padded(format) {
        help(ui, &sue_lang::translate("io", sue_io::PADDED_NOTE), theme);
    }
    let output = plan.review(form);
    help(
        ui,
        &tr!(
            "movie-cut-summary",
            first = output.start,
            last = output.end,
            count = output.frames,
            width = output.size[0],
            height = output.size[1],
            time = output.duration
        ),
        theme,
    );
    if output.needs_aac {
        help(ui, &tr!("movie-needs-aac"), theme);
    } else if output.sound {
        let sound = match format {
            sue_io::MovieFormat::Mp4H264 => tr!("movie-aac-sound"),
            sue_io::MovieFormat::MjpegAvi => tr!("avi-pcm-sound"),
            sue_io::MovieFormat::ProRes422 | sue_io::MovieFormat::ProRes4444 => {
                tr!("prores-pcm-sound")
            }
        };
        help(ui, &sound, theme);
    } else if form.has_sound && form.sound {
        help(ui, &tr!("movie-range-silent"), theme);
    }
    if format.keeps_alpha() {
        help(ui, &tr!("movie-without-paper"), theme);
    }
    if !form.formats.contains(&sue_io::MovieFormat::Mp4H264) {
        let reason = match sue_platform::OsFamily::current() {
            sue_platform::OsFamily::Windows => tr!("mp4-needs-the-media-feature-pack"),
            sue_platform::OsFamily::Web => tr!("movie-web-no-h264"),
            _ if sue_platform::movie::MP4_NEEDS_FFMPEG => tr!("movie-install-ffmpeg"),
            _ => tr!("movie-device-no-h264"),
        };
        help(ui, &reason, theme);
    }
    ok_cancel(ui, &mut outcome);
    if settings.check(format).is_err() || output.needs_aac {
        outcome = Outcome::Invalid;
    }
    outcome
}

/// The image sequence settings: file names, format, size, rate and range.
fn sequence_ui(ui: &mut Ui, form: &mut SequenceForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let formats = picture_formats();
    let hint = tr!("the-name-you-save-as");
    wm_ui::form_grid(ui, "anim-sequence-form", theme, |grid| {
        grid.row(&tr!("file-name-prefix"), |ui| {
            wm_ui::text_field("anim-sequence-prefix", &mut form.prefix)
                .hint(&hint)
                .show(ui, theme);
        });
        grid.row(&tr!("first-number"), |ui| {
            whole(
                ui,
                "anim-sequence-first",
                &mut form.first_number,
                0..=999_999,
                "",
                theme,
            );
        });
        grid.row(&tr!("digits"), |ui| {
            whole(
                ui,
                "anim-sequence-digits",
                &mut form.digits,
                1..=9,
                "",
                theme,
            );
        });
        grid.row(&tr!("file-format"), |ui| {
            wm_ui::dropdown("anim-sequence-format", &mut form.format, &formats).show(ui, theme);
        });
        if form.extension() == "exr" {
            sue_wm::export::openexr_rows(grid, theme, &mut form.layers, form.world.as_mut());
        }
        grid.row("", |ui| archive_option(ui, &mut form.archive, theme));
        if form.output.is_some() {
            grid.row(&tr!("cel-export-area"), |ui| {
                let choices = [tr!("cel-export-entire-canvas"), tr!("output-frame-label")];
                let mut selected = usize::from(form.crop);
                wm_ui::dropdown("anim-sequence-area", &mut selected, &choices).show(ui, theme);
                form.crop = selected == 1;
            });
        }
        grid.row("", |ui| {
            tick(
                ui,
                "anim-sequence-paper",
                &tr!("sequence-paper"),
                &mut form.paper,
                theme,
            );
        });
        grid.row(&tr!("scale"), |ui| {
            whole(
                ui,
                "anim-sequence-scale",
                &mut form.scale,
                1..=MOST_PERCENT,
                " %",
                theme,
            );
        });
        if form.scale > 100 && form.scale.is_multiple_of(100) {
            grid.row("", |ui| {
                tick(
                    ui,
                    "anim-sequence-hard",
                    &tr!("hard-pixels"),
                    &mut form.hard,
                    theme,
                );
            });
        }
        let mut rate = form.rate.unwrap_or(form.source_rate);
        export_rate(grid, form.source_rate, &mut rate, theme);
        form.rate = (rate != form.source_rate).then_some(rate);
        grid.row("", |ui| {
            tick(
                ui,
                "anim-sequence-camera",
                &tr!("apply-2d-camera-effects"),
                &mut form.camera,
                theme,
            );
        });
        range_rows(grid, &mut form.range, &[], theme);
    });
    if !form.paper && matches!(form.extension(), "jpg" | "jpeg" | "ppm") {
        help(ui, &tr!("sequence-no-alpha"), theme);
    }
    let count = form.range.frames(form.length, form.played).len() as u32;
    let order = form.indices(count, form.source_rate);
    let valid = form.valid_prefix() && order.is_ok();
    let note = match order {
        Err(error) => error,
        Ok(_) if !valid => tr!("sequence-invalid-prefix"),
        Ok(order) => {
            help(
                ui,
                &tr!(
                    "sequence-output-count",
                    count = order.len(),
                    seconds = sue_lang::number(order.len() as f64 / form.output_fps(), 3)
                ),
                theme,
            );
            tr!(
                "first-file-will-be",
                name = form.file_name(&tr!("animation"), form.first_number, form.extension())
            )
        }
    };
    help(ui, &note, theme);
    ok_cancel(ui, &mut outcome);
    if !valid {
        return Outcome::Invalid;
    }
    outcome
}

/// The animated picture settings: size, loops (GIF) and range.
fn animated_ui(ui: &mut Ui, form: &mut AnimatedForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    wm_ui::form_grid(ui, "anim-animated-form", theme, |grid| {
        if form.hard {
            grid.row(&tr!("scale"), |ui| {
                let mut scale = (form.size[0] / form.source[0].max(1)).clamp(1, MOST_SCALE);
                whole(
                    ui,
                    "anim-animated-scale",
                    &mut scale,
                    1..=MOST_SCALE,
                    " x",
                    theme,
                );
                form.size = form.source.map(|side| side.saturating_mul(scale));
            });
            grid.row(&tr!("form-size"), |ui| {
                let [width, height] = form.size.map(|side| sue_lang::number(f64::from(side), 0));
                help(
                    ui,
                    &tr!("size-in-pixels", width = width, height = height),
                    theme,
                );
            });
        } else {
            grid.row(&tr!("form-width"), |ui| {
                let mut width = form.size[0];
                if whole(
                    ui,
                    "anim-animated-width",
                    &mut width,
                    1..=8192,
                    " px",
                    theme,
                ) {
                    form.set_width(width);
                }
            });
            grid.row(&tr!("form-height"), |ui| {
                help(
                    ui,
                    &format!("{} px", sue_lang::number(f64::from(form.size[1]), 0)),
                    theme,
                );
            });
        }
        grid.row("", |ui| {
            tick(
                ui,
                "anim-animated-hard",
                &tr!("hard-pixels"),
                &mut form.hard,
                theme,
            );
        });
        if form.kind == Animated::Gif {
            grid.row(&tr!("loop-count"), |ui| {
                whole(
                    ui,
                    "anim-animated-loops",
                    &mut form.loops,
                    0..=65_535,
                    "",
                    theme,
                );
            });
        }
        grid.row(&tr!("form-frame-rate"), |ui| {
            help(
                ui,
                &tr!("fps-of-the-timeline", value = form.rate.to_string()),
                theme,
            );
        });
        if form.kind == Animated::Gif {
            grid.row(&tr!("export-options"), |ui| {
                tick(
                    ui,
                    "anim-animated-dither",
                    &tr!("dithering"),
                    &mut form.dither,
                    theme,
                );
            });
        }
        grid.row("", |ui| {
            tick(
                ui,
                "anim-animated-camera",
                &tr!("apply-2d-camera-effects"),
                &mut form.camera,
                theme,
            );
        });
        range_rows(grid, &mut form.range, &form.tags, theme);
    });
    if form.kind == Animated::Gif {
        help(ui, &tr!("loop-count-zero-plays-for-ever"), theme);
    }
    ok_cancel(ui, &mut outcome);
    outcome
}

/// Export Animation Cels: naming, format, drawing area and grouping.
fn cels_ui(ui: &mut Ui, form: &mut CelsForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let formats = picture_formats();
    wm_ui::form_grid(ui, "anim-cels-form", theme, |grid| {
        grid.row(&tr!("file-name"), |ui| {
            let choices = [tr!("cel-export-name"), tr!("cel-export-number")];
            let mut selected = usize::from(form.numbered);
            wm_ui::dropdown("anim-cels-name", &mut selected, &choices).show(ui, theme);
            form.numbered = selected == 1;
        });
        grid.row(&tr!("file-format"), |ui| {
            wm_ui::dropdown("anim-cels-format", &mut form.format, &formats).show(ui, theme);
        });
        grid.row("", |ui| archive_option(ui, &mut form.archive, theme));
        if let Some(output) = form.output {
            grid.row(&tr!("cel-export-area"), |ui| {
                let outer = if output.overflow.is_some() {
                    tr!("overflow-frame")
                } else {
                    tr!("cel-export-entire-canvas")
                };
                let choices = [outer, tr!("output-frame-label")];
                let mut selected = usize::from(form.crop);
                wm_ui::dropdown("anim-cels-area", &mut selected, &choices).show(ui, theme);
                form.crop = selected == 1;
            });
        }
        grid.row("", |ui| {
            tick(
                ui,
                "anim-cels-folders",
                &tr!("a-folder-for-each-animation-folder"),
                &mut form.per_folder,
                theme,
            );
        });
    });
    help(ui, &tr!("cels-export-flattened"), theme);
    ok_cancel(ui, &mut outcome);
    outcome
}

/// Audio Clip Settings, including optional lip timing on a cel track.
fn audio_clip_ui(
    ui: &mut Ui,
    form: &mut AudioClipForm,
    theme: &Theme,
    arena: &sue_core::Arena,
) -> Outcome {
    let mut outcome = Outcome::Open;
    let length = form.seconds;
    wm_ui::form_grid(ui, "anim-audio-form", theme, |grid| {
        if !form.show_sound_controls(grid) {
            return;
        }
        grid.row(&tr!("volume"), |ui| {
            wm_ui::number_field("anim-audio-volume", &mut form.volume_db)
                .range(AudioClipForm::QUIETEST_DB..=AudioClipForm::LOUDEST_DB)
                .decimals(1)
                .step(0.5)
                .suffix(" dB")
                .show(ui, theme);
        });
        grid.section(&tr!("cut"));
        grid.row(&tr!("cut-from-the-start"), |ui| {
            seconds(
                ui,
                "anim-audio-cut-start",
                &mut form.cut_start,
                length,
                theme,
            );
        });
        grid.row(&tr!("cut-from-the-end"), |ui| {
            seconds(ui, "anim-audio-cut-end", &mut form.cut_end, length, theme);
        });
        grid.section(&tr!("fade"));
        grid.row(&tr!("fade-in"), |ui| {
            seconds(ui, "anim-audio-fade-in", &mut form.fade_in, length, theme);
        });
        grid.row(&tr!("fade-out"), |ui| {
            seconds(ui, "anim-audio-fade-out", &mut form.fade_out, length, theme);
        });
    });
    let left = form.seconds - form.cut_start - form.cut_end;
    help(
        ui,
        &tr!(
            "audio-clip-length",
            value = format!("{:.2}", left.max(0.0)),
            whole = format!("{:.2}", form.seconds)
        ),
        theme,
    );
    let valid = form.lip_controls(ui, theme, arena);
    ok_cancel(ui, &mut outcome);
    if left <= 0.0 || !valid {
        outcome = Outcome::Invalid;
    }
    outcome
}

/// A timeline label's name; empty takes it away.
fn label_ui(ui: &mut Ui, form: &mut LabelForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let mut entered = false;
    wm_ui::form_grid(ui, "anim-label-form", theme, |grid| {
        grid.row(&tr!("label-at-frame", value = form.frame + 1), |ui| {
            let field = wm_ui::text_field("anim-label-name", &mut form.name).show(ui, theme);
            entered = name_field_keys(ui, &field);
        });
    });
    help(ui, &tr!("an-empty-label-is-removed"), theme);
    ok_cancel(ui, &mut outcome);
    if entered { Outcome::Ok } else { outcome }
}

/// A dialog's name field has the keyboard from the start (even when the
/// Timeline's frames held it as the dialog opened), so the name is typed
/// at once, and Enter in it is OK (the field gives the keyboard up as it
/// takes the key, so either may be seen this frame).
fn name_field_keys(ui: &Ui, field: &egui::Response) -> bool {
    let ctx = ui.ctx();
    let in_dialog = ctx
        .memory(|memory| memory.focused())
        .and_then(|id| ctx.read_response(id))
        .is_some_and(|response| response.layer_id == field.layer_id);
    if !in_dialog {
        field.request_focus();
    }
    (field.lost_focus() || field.has_focus())
        && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// A named track label: its name, and Range with how many frames it
/// covers. An empty name takes it away.
fn track_note_ui(ui: &mut Ui, form: &mut TrackNoteForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let mut entered = false;
    wm_ui::form_grid(ui, "anim-track-note-form", theme, |grid| {
        grid.row(&tr!("label-name"), |ui| {
            let field = wm_ui::text_field("anim-track-note-name", &mut form.name).show(ui, theme);
            entered = name_field_keys(ui, &field);
        });
        grid.row("", |ui| {
            tick(
                ui,
                "anim-track-note-range",
                &tr!("range"),
                &mut form.range,
                theme,
            );
        });
        // Off, Range leaves the frame count in place, grayed, as Clip
        // Studio Paint shows it.
        let range = form.range;
        grid.row(&tr!("number-of-frames"), |ui| {
            ui.add_enabled_ui(range, |ui| {
                whole(
                    ui,
                    "anim-track-note-frames",
                    &mut form.frames,
                    1..=10_000,
                    "",
                    theme,
                );
            });
        });
    });
    help(
        ui,
        &tr!("track-label-at-frame", value = form.frame + 1),
        theme,
    );
    ok_cancel(ui, &mut outcome);
    if entered { Outcome::Ok } else { outcome }
}

/// Assign Multiple Cels: the cels by name (a run like `1-6` too), the
/// frame they start from, how many frames each shows and how many times
/// the run goes. Enter in the names is OK.
fn assign_many_ui(ui: &mut Ui, form: &mut AssignManyForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let mut entered = false;
    wm_ui::form_grid(ui, "anim-assign-many-form", theme, |grid| {
        grid.row(&tr!("cels-to-show"), |ui| {
            let field = wm_ui::text_field("anim-assign-many-cels", &mut form.cels).show(ui, theme);
            entered = name_field_keys(ui, &field);
        });
        grid.row(&tr!("first-frame-to-show"), |ui| {
            let mut shown = form.start + 1;
            if whole(
                ui,
                "anim-assign-many-start",
                &mut shown,
                1..=100_000,
                "",
                theme,
            ) {
                form.start = shown.max(1) - 1;
            }
        });
        grid.row(&tr!("frames-each-cel"), |ui| {
            whole(
                ui,
                "anim-assign-many-each",
                &mut form.each,
                1..=1_000,
                "",
                theme,
            );
        });
        grid.row(&tr!("times-over"), |ui| {
            whole(
                ui,
                "anim-assign-many-times",
                &mut form.times,
                1..=1_000,
                "",
                theme,
            );
        });
    });
    help(
        ui,
        &tr!("assign-multiple-cels-help", folder = form.folder.as_str()),
        theme,
    );
    if !form.known.is_empty() {
        help(
            ui,
            &tr!(
                "cels-of-folder",
                folder = form.folder.as_str(),
                names = form.known.join(", ")
            ),
            theme,
        );
    }
    ok_cancel(ui, &mut outcome);
    if entered { Outcome::Ok } else { outcome }
}

/// Stopping Record Timelapse asks what becomes of the frames kept so far:
/// Keep them to export later, or Delete them (that cannot be undone).
fn stop_timelapse_ui(ui: &mut Ui, delete: &mut bool, frames: usize, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    ui.label(
        RichText::new(tr!("stop-timelapse-keep-or-delete", count = frames))
            .font(theme.text_font(TextRole::Body))
            .color(theme.text),
    );
    help(ui, &tr!("a-kept-timelapse-can-be-exported"), theme);
    ui.add_space(theme.space(wm_ui::Space::P12));
    crate::dialogs::button_row(ui, |ui| {
        if wm_ui::button("anim-timelapse-cancel", &tr!("cancel"))
            .ghost()
            .show(ui, theme)
            .clicked()
        {
            outcome = Outcome::Cancel;
        }
        if wm_ui::button("anim-timelapse-delete", &tr!("delete-the-recording"))
            .danger()
            .show(ui, theme)
            .clicked()
        {
            *delete = true;
            outcome = Outcome::Ok;
        }
        if wm_ui::button("anim-timelapse-keep", &tr!("keep-the-recording"))
            .primary()
            .show(ui, theme)
            .clicked()
        {
            *delete = false;
            outcome = Outcome::Ok;
        }
    });
    outcome
}

fn repeat_ui(ui: &mut Ui, form: &mut RepeatForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    let span = form.selection.span().max(1);
    let room = 100_000_u32.saturating_sub(form.length);
    help(
        ui,
        &tr!(
            "timeline-repeat-source",
            first = form.selection.start + 1,
            last = form.selection.end,
            count = form.selection.tracks.len()
        ),
        theme,
    );
    wm_ui::form_grid(ui, "anim-repeat-form", theme, |grid| {
        grid.row(&tr!("timeline-repeat-count"), |ui| {
            let max = (room / form.cycle.stride(span)).max(1);
            whole(
                ui,
                "anim-repeat-count",
                &mut form.cycle.copies,
                1..=max,
                "",
                theme,
            );
        });
        if span > 1 {
            grid.row("", |ui| {
                if wm_ui::checkbox(
                    "anim-repeat-reverse",
                    &tr!("timeline-ping-pong"),
                    form.cycle.ping_pong,
                )
                .enabled(room >= span)
                .show(ui, theme)
                .clicked()
                {
                    form.cycle.ping_pong = !form.cycle.ping_pong;
                }
            });
        }
    });
    let max = (room / form.cycle.stride(span)).max(1);
    form.cycle.copies = form.cycle.copies.clamp(1, max);
    let added = form.cycle.extra(span);
    help(
        ui,
        &tr!(
            "timeline-repeat-result",
            first = form.selection.end + 1,
            last = form.selection.end + added,
            length = form.length + added
        ),
        theme,
    );
    help(ui, &tr!("timeline-repeat-help"), theme);
    if form.cycle.ping_pong {
        help(ui, &tr!("timeline-ping-pong-help"), theme);
    }
    ok_cancel(ui, &mut outcome);
    outcome
}

/// Insert Frame: the number of frames, Selected layers only, Split clip.
fn insert_ui(ui: &mut Ui, form: &mut InsertForm, theme: &Theme) -> Outcome {
    let mut outcome = Outcome::Open;
    wm_ui::form_grid(ui, "anim-insert-form", theme, |grid| {
        grid.row(&tr!("number-of-frames"), |ui| {
            whole(
                ui,
                "anim-insert-count",
                &mut form.count,
                1..=10_000,
                "",
                theme,
            );
        });
        grid.row("", |ui| {
            tick(
                ui,
                "anim-insert-selected",
                &tr!("selected-layers-only"),
                &mut form.selected_only,
                theme,
            );
        });
        grid.row("", |ui| {
            tick(
                ui,
                "anim-insert-split",
                &tr!("split-clip-option"),
                &mut form.split,
                theme,
            );
        });
        grid.row("", |ui| {
            tick(
                ui,
                "anim-insert-preview",
                &tr!("preview-on-the-timeline"),
                &mut form.preview,
                theme,
            );
        });
    });
    help(
        ui,
        &tr!("frames-go-in-after-frame", value = form.frame + 1),
        theme,
    );
    ok_cancel(ui, &mut outcome);
    outcome
}

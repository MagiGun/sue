//! The Timeline palette, and Sue Paint's side of animation (Clip Studio
//! Paint's Animation menu and Timeline palette): making timelines,
//! folders and cels, stepping and playing frames, editing the frames and
//! clips, onion skin, sound, and exporting a movie, an animated picture,
//! a sequence of pictures, the cels or the sound.

mod audio;
mod bar;
mod edit;
mod export;
mod exposure;
pub(crate) mod forms;
mod graph;
mod lip_cues;
pub(crate) mod menu;
mod mixer;
pub(crate) mod pins;
mod playback;
pub(crate) mod presets;
mod preview_audio;
pub(crate) mod storyboard;
mod tracks;
mod view;

pub(crate) use bar::icon;
pub(crate) use edit::Action;
pub(crate) use export::{CutsExport, CutsJobs, Data, Export, SheetForm, Store};
#[cfg(test)]
pub(crate) use export::{Kind, Size, movie_tests::two_holds_arena};
pub(crate) use forms::archive_required;
pub(crate) use playback::CelPeek;
pub(crate) use playback::target::{TimingTarget, show_target};
pub(crate) use playback::world::Preview as Preview3d;
pub(crate) use view::TimelineView;

use std::collections::HashMap;

use egui::{Rect, Ui, pos2};
use sue_core::EntityId;
use sue_wm::export::{ExportDialog, SoundSettings};
use sue_wm::ui::Density;
use sue_wm::{AppletContext, Theme};

use crate::anim::editing::{
    Selection,
    range::{Frames, Keyframes},
};
use crate::dock::Palette;
use crate::panels::header;
use crate::studio::SuePaint;

pub(crate) type Edit = sue_core::txn::Batch<sue_core::Arena>;

/// The Timeline palette's own commands, in the order its menu reads them
/// ([`menu::TREE`], which lays them out in submenus; a test keeps the
/// two the same). `Palette::menu_commands` reads it.
pub(crate) const MENU: &[&str] = &[
    "anim.layer.folder",
    "anim.layer.camera",
    "anim.cel.new",
    "anim.cel.duplicate",
    "anim.color_pins",
    "anim.limb",
    "anim.effects",
    "anim.between",
    "anim.edit.delete",
    "anim.edit.cut",
    "anim.edit.copy",
    "anim.edit.paste",
    "anim.edit.paste_copies",
    "anim.edit.repeat",
    "anim.actor.timing",
    "anim.motion",
    "anim.cel.lock",
    "anim.cel.assign",
    "anim.cel.assign_many",
    "anim.cel.create_supported",
    "anim.cel.rename_timeline",
    "anim.cel.rename_layer",
    "anim.cel.prev",
    "anim.cel.next",
    "anim.cel.prev_drawing",
    "anim.cel.next_drawing",
    "anim.key.add",
    "anim.key.delete",
    "anim.key.layer",
    "figure.key",
    "anim.key.layer_delete",
    "anim.keyframes",
    "anim.key.ease.hold",
    "anim.key.ease.linear",
    "anim.key.ease.smooth",
    "anim.key.edit_keyed",
    "anim.key.delete_all",
    "anim.clip.merge",
    "anim.clip.split",
    "anim.clip.first",
    "anim.clip.last",
    "anim.frame.insert",
    "anim.frame.delete",
    "anim.play",
    "anim.playback.real_time",
    "anim.playback.every_frame",
    "anim.loop",
    "anim.audio.scrub",
    "anim.playback.camera",
    "anim.playback.render_first",
    "anim.playback.preview_full",
    "anim.playback.preview_half",
    "anim.playback.preview_quarter",
    "anim.preview3d.auto",
    "anim.preview3d.full",
    "anim.preview3d.half",
    "anim.preview3d.draft",
    "anim.play_range.start",
    "anim.play_range.end",
    "anim.play_range.clear",
    "anim.first",
    "anim.prev",
    "anim.next",
    "anim.last",
    "anim.goto",
    "anim.label",
    "anim.tag",
    "anim.drawing.key",
    "anim.drawing.breakdown",
    "anim.drawing.between",
    "anim.drawing.clear",
    "anim.drawing.prev",
    "anim.drawing.next",
    "anim.track_note",
    "anim.track_label.inbetween",
    "anim.track_label.inbetween-done",
    "anim.track_label.reverse-sheet",
    "anim.track_label.none",
    "anim.timeline.enable",
    "anim.timeline.new",
    "anim.timeline.prev",
    "anim.timeline.next",
    "anim.timeline.settings",
    "anim.timeline.edit",
    "anim.exposure_sheet",
    "anim.graph",
    "anim.pins",
    "anim.storyboard",
    "anim.storyboard.add",
    "anim.storyboard.prev",
    "anim.storyboard.next",
    "anim.storyboard.export",
    "anim.storyboard.import",
    "anim.onion",
    "anim.onion_settings",
    "anim.light_table.previous",
    "anim.light_table.next",
    "anim.light_table.all",
    "anim.light_table.tool",
    "anim.light_table.reset",
    "anim.light_table.reset_all",
    "anim.light_table",
    "anim.light_table.register",
    "anim.light_table.register_general",
    "anim.light_table.deregister",
    "anim.light_table.clear",
    "anim.palette_color.clips",
    "anim.thumbnails.none",
    "anim.thumbnails.smallest",
    "anim.thumbnails.small",
    "anim.thumbnails.medium",
    "anim.thumbnails.large",
    "anim.thumbnails.largest",
    "anim.time_unit.frames",
    "anim.time_unit.seconds",
    "anim.time_unit.timecode",
    "anim.audio.mixer",
    "anim.audio.settings",
    "anim.audio.clip_delete",
    "anim.export.audio",
    "anim.nodes",
    "anim.cuts",
];

/// How big the cels' pictures on the timeline are, as Clip Studio Paint's
/// Thumbnail Size: None to Largest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Thumbs {
    None,
    Smallest,
    Small,
    #[default]
    Medium,
    Large,
    Largest,
}

impl AnimUi {
    /// The track and frame of the animation folder's row drawn at `at`.
    pub(crate) fn cel_frame_at(&self, at: egui::Pos2) -> Option<(usize, u32)> {
        let (left, first, step, length) = self.frames_at?;
        let (_, track) = self.cel_rows.iter().find(|(rect, _)| rect.contains(at))?;
        let frame = (first + (at.x - left) / step).max(0.0) as u32;
        Some((*track, frame.min(length.saturating_sub(1))))
    }
}

impl Thumbs {
    /// Every size, smallest first, with its stable name.
    pub(crate) const ALL: [(Self, &'static str); 6] = [
        (Self::None, "none"),
        (Self::Smallest, "smallest"),
        (Self::Small, "small"),
        (Self::Medium, "medium"),
        (Self::Large, "large"),
        (Self::Largest, "largest"),
    ];

    /// The size of a stable name.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(size, _)| *size)
    }

    /// How tall a cel's picture is, in rows of the density (0 for None).
    pub(crate) fn rows(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::Smallest => 0.75,
            Self::Small => 1.0,
            Self::Medium => 1.5,
            Self::Large => 2.0,
            Self::Largest => 3.0,
        }
    }
}

/// How times read on the timeline: frames, seconds and frames, or time
/// code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TimeUnit {
    #[default]
    Frames,
    Seconds,
    Timecode,
}

impl TimeUnit {
    /// The unit of a stable name.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        match name {
            "frames" => Some(Self::Frames),
            "seconds" => Some(Self::Seconds),
            "timecode" => Some(Self::Timecode),
            _ => None,
        }
    }

    /// Frame `frame` (from 0) at `fps` as it reads in this unit: `25`,
    /// `1+01` (one second and one frame) or `00:00:01:01`.
    pub(crate) fn show(self, frame: u32, fps: u32) -> String {
        let fps = fps.max(1);
        match self {
            Self::Frames => (frame + 1).to_string(),
            Self::Seconds => format!("{}+{:02}", frame / fps, frame % fps + 1),
            Self::Timecode => {
                let seconds = frame / fps;
                format!(
                    "{:02}:{:02}:{:02}:{:02}",
                    seconds / 3600,
                    seconds / 60 % 60,
                    seconds % 60,
                    frame % fps
                )
            }
        }
    }
}

/// A press on the timeline's cells being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Press {
    /// The track and frame pressed.
    pub track: usize,
    pub frame: u32,
    /// It started on a picked frame: the drag moves what is picked.
    pub moving: bool,
    /// Alt was down when the drag began on the cel strip.
    pub copy_cels: bool,
    /// It started on the first frame of a cel picked alone: the drag
    /// moves where that cel starts, between the keys around it (the
    /// frames it may start on), so the holds around it change.
    pub key: Option<(u32, u32)>,
    /// Layer under the diamond, and whether Alt was held as the drag
    /// started. Releasing Alt before the pointer still leaves a copy.
    pub keyframe: Option<(EntityId, bool)>,
}

/// What the Timeline palette keeps between frames besides its view.
#[derive(Default)]
pub(crate) struct AnimUi {
    /// The selected interpolation for the next keys, before any key exists.
    pub new_key_ease: Option<crate::anim::motion::Ease>,
    /// The timeline's curve view, including any uncommitted gesture.
    pub graph: graph::Graph,
    /// The frames picked, on their tracks.
    pub selection: Option<Selection>,
    /// Exact motion marks picked with Shift, independent of cel ranges.
    pub picked_keys: Keyframes,
    /// Selection row numbers are local to this picture.
    pub selection_picture: Option<EntityId>,
    /// What Cut or Copy took.
    pub clipboard: Frames,
    /// A pending preset export and the last local library change.
    pub motion: presets::LibraryState,
    /// The last storyboard panel visited and a pending file picker.
    pub board: storyboard::State,
    /// The settings an export's dialog kept, until its file is picked.
    pub pending: export::Pending,
    /// The sound export dialog, while it is open.
    pub sound_export: Option<ExportDialog>,
    /// The sound page's settings, as last kept.
    pub sound_settings: Option<SoundSettings>,
    /// The Audio Mixer: the strip picked and its meters.
    pub mixer: mixer::MixerUi,
    /// The audio track last picked.
    pub audio_track: Option<usize>,
    /// The audio clip chosen, and a drag of it.
    pub clips: tracks::sound::Clips,
    /// How big the cels' pictures are.
    pub thumbs: Thumbs,
    /// How times read.
    pub unit: TimeUnit,
    /// A press on the cells being dragged.
    pub press: Option<Press>,
    /// Where the rows of animation folders were last drawn, with their
    /// tracks, for a layer dropped on a frame.
    pub cel_rows: Vec<(egui::Rect, usize)>,
    /// The frames as last drawn: the left edge, the first frame shown,
    /// a frame's width and how many frames there are.
    pub frames_at: Option<(f32, f32, f32, u32)>,
    /// The layer picked before the last click on a cell (the click picks
    /// the cel shown there), so a double click shows that layer there.
    pub picked_before: Option<EntityId>,
    /// A playback marker being dragged: the start (`true`) or the end.
    pub marker: Option<bool>,
    /// The changes a marker's drag has shown so far, undone and kept as
    /// one step when it ends.
    pub marker_live: Vec<crate::doc::Edit>,
    /// Each recording's waveform and the revision it was read at.
    pub peaks: HashMap<EntityId, (u64, Vec<f32>)>,
    /// Playback measured: when the frame last changed, and the frames a
    /// second seen over the last second.
    pub clock: Option<(sue_platform::time::Instant, u32)>,
    /// Fractional frame time for Play Every Frame, only while running.
    every: Option<playback::every::Clock>,
    /// The frames a second playback reached.
    pub measured: f64,
    /// Object's Show camera's field of view, while this folder stays selected.
    pub camera_preview: Option<EntityId>,
    world_quality: playback::world::Quality,
    /// Retained only for the active play session.
    buffer: Option<playback::prepare::Buffer>,
    pub(crate) preview_3d: Preview3d,
    /// The Animation Cels palette's picked entry, held slider and drop
    /// places.
    pub cels: crate::panels::cels::CelsUi,
    /// Audio Scrubbing: moving through the frames by hand plays the sound
    /// of each frame reached.
    pub scrub: bool,
    /// The play or scrub position sent to the shared transport.
    sound: preview_audio::Preview,
    /// Show Palette Color on Clips turned off: the clips are drawn in
    /// the timeline's own colors (on by default).
    pub palette_clips_hidden: bool,
}

impl SuePaint {
    /// The Timeline palette: its header, the bar of buttons, then the
    /// tracks.
    pub(crate) fn timeline_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::ZERO, theme.panel);
        ui.painter()
            .hline(rect.x_range(), rect.top(), theme.hairline());
        let (body, _) = header(
            ui,
            rect,
            &[(tr!("timeline"), Palette::Timeline.symbol(), true)],
            0,
            theme,
        );
        self.timeline_contents(ui, body, cx, theme, false);
    }

    pub(crate) fn timeline_contents(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        compact: bool,
    ) {
        let density = if sue_wm::widgets::is_touch(ui.ctx()) {
            Density::Touch
        } else {
            Density::of(ui)
        };
        let tall = density.icon_button() + theme.space(sue_wm::ui::Space::P4);
        let mut bar = Rect::from_min_max(body.min, pos2(body.right(), body.top() + tall));
        if compact {
            ui.painter()
                .rect_filled(body, egui::CornerRadius::ZERO, theme.panel);
            ui.painter()
                .hline(body.x_range(), body.top(), theme.hairline());
            ui.painter()
                .vline(body.left(), body.y_range(), theme.hairline());
            let mut expand = bar;
            expand.min.x = bar.right() - tall;
            bar.max.x = expand.left();
            if sue_wm::ui::icon_button(
                "timing-expand",
                sue_wm::icons::Icon::Fullscreen,
                &tr!("timeline-expand"),
            )
            .show_at(ui, expand, theme)
            .clicked()
            {
                self.sheet = Some(crate::phone::Sheet::Timeline);
                // The sheet paints the same track IDs on the foreground layer this pass.
                // Give it sole access to the tracks, including their keyboard focus.
                return;
            }
        }
        ui.painter()
            .hline(body.x_range(), bar.bottom(), theme.hairline());
        let tracks = Rect::from_min_max(pos2(body.left(), bar.bottom()), body.max);
        if density == Density::Touch {
            density.scope(ui, |ui| self.timeline_bar(ui, bar, cx, theme));
        } else {
            self.timeline_bar(ui, bar, cx, theme);
        }
        if self.anim_ui.graph.open && self.graph_ui(ui, tracks, cx, theme) {
            self.anim_ui.frames_at = None;
            self.anim_ui.cel_rows.clear();
        } else {
            self.timeline_ui(ui, tracks, cx, theme);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Thumbs, TimeUnit};

    #[test]
    fn times_read_in_frames_seconds_and_time_code() {
        assert_eq!(TimeUnit::Frames.show(24, 24), "25");
        assert_eq!(TimeUnit::Seconds.show(24, 24), "1+01");
        assert_eq!(TimeUnit::Seconds.show(5, 24), "0+06");
        assert_eq!(TimeUnit::Timecode.show(24 * 61 + 3, 24), "00:01:01:03");
    }

    #[test]
    fn every_thumbnail_size_has_a_stable_name_and_none_is_flat() {
        for (size, name) in Thumbs::ALL {
            assert_eq!(Thumbs::from_name(name), Some(size));
        }
        assert_eq!(Thumbs::None.rows(), 0.0);
        assert!(Thumbs::Largest.rows() > Thumbs::Medium.rows());
    }
}

//! The Timeline palette's tracks: a column of names beside the frames,
//! under a ruler. Every track of the timeline has a row: the 2D camera's
//! keys, each animation folder's cels, each layer's clip and keys, and
//! each sound's clip with its waveform. Frames are picked by a click, a
//! drag or Shift and a click; what is picked moves by a drag; a right
//! click opens the commands for that frame.

mod exposure;
mod names;

use std::collections::{HashMap, HashSet};

use egui::{
    Align2, CornerRadius, CursorIcon, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use sue_core::{EntityId, Rate};
use sue_model::{Sequence, Track};
use sue_wm::MenuItem;
use sue_wm::ui::{self as wm_ui, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::bar::icon;
use super::view::{playhead_tab, timeline_scrollbars};
use super::{Action, Press, Thumbs};
use crate::anim;
use crate::anim::cadence::{self, Lane, Span};
use crate::anim::editing::{Selection, TrackLabel};
use crate::anim::motion::Ease;
use crate::composite;
use crate::studio::SuePaint;

/// What a row of the timeline shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Camera,
    Cels,
    Layer,
    Audio,
}

/// A row: the track it shows, its kind, where it starts (from the top of
/// the rows, before scrolling) and how tall it is.
#[derive(Clone, Copy, Debug)]
struct Row {
    track: usize,
    kind: Kind,
    top: f32,
    height: f32,
    /// How many folders with rows of their own it is inside.
    depth: usize,
    /// The band over its cels: the strip of its labels (`notes`)
    /// and under it the strip of keys (a folder with keyframes on), 0
    /// when it has neither.
    band: f32,
    /// The strip of named track labels and in-between marks at the top
    /// of the band, 0 when the track has neither.
    notes: f32,
}

/// Where a track sits among the rows: its place in the Layer palette
/// (the top layer highest), how many folders with rows it is inside, and
/// whether a folder around it is folded (so it has no row).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    stack: Option<usize>,
    depth: usize,
    folded: bool,
    keys: bool,
}

/// The kind of `track`.
fn kind_of(track: &Track) -> Kind {
    if track.kind == anim::AUDIO {
        Kind::Audio
    } else if anim::setup::is_camera_track(track) {
        Kind::Camera
    } else if track.kind == anim::CELS {
        Kind::Cels
    } else {
        Kind::Layer
    }
}

/// The rows of `sequence` laid out with rows `row` tall and cel pictures
/// `thumbs` rows tall: the camera first, then the layers and folders in
/// the Layer palette's order and nesting (`place` says where a track
/// sits; tracks with no place keep their order after them, and a track
/// in a folded folder has no row), the sounds last. An animation folder
/// with keyframes on has a band of keys over its cels.
fn rows(
    sequence: &Sequence,
    row: f32,
    thumbs: Thumbs,
    place: impl FnMut(&Track) -> Place,
) -> Vec<Row> {
    let mut out = Vec::new();
    let mut top = 0.0;
    let places: Vec<_> = sequence.tracks.iter().map(place).collect();
    let mut pictured: Vec<usize> = (0..sequence.tracks.len())
        .filter(|index| kind_of(&sequence.tracks[*index]) != Kind::Audio)
        .filter(|index| !places[*index].folded)
        .collect();
    pictured.sort_by_key(|index| {
        let track = &sequence.tracks[*index];
        (
            kind_of(track) != Kind::Camera,
            places[*index]
                .stack
                .map_or(usize::MAX, |place| usize::MAX - 1 - place),
        )
    });
    let order = pictured.into_iter().chain(anim::audio_tracks(sequence));
    for track in order {
        let kind = kind_of(&sequence.tracks[track]);
        let at = places[track];
        // Named track labels and in-between marks get a strip of their
        // own over the cels (as in Clip Studio Paint), so they never run
        // over a cel's name or picture.
        let notes = if kind == Kind::Cels
            && (!anim::editing::track_notes(&sequence.tracks[track]).is_empty()
                || !anim::editing::track_labels(&sequence.tracks[track]).is_empty())
        {
            row
        } else {
            0.0
        };
        let band = notes
            + if kind == Kind::Cels && at.keys {
                row
            } else {
                0.0
            };
        let height = band
            + match kind {
                Kind::Cels => row * (1.0 + thumbs.rows()),
                Kind::Audio => row * 1.5,
                Kind::Camera | Kind::Layer => row,
            };
        out.push(Row {
            track,
            kind,
            top,
            height,
            depth: if kind == Kind::Audio { 0 } else { at.depth },
            band,
            notes,
        });
        top += height;
    }
    out
}

/// A layer's palette color as the timeline draws it (the person's own
/// color, opaque).
fn palette_ink(color: sue_core::Color) -> egui::Color32 {
    let [r, g, b] = color
        .to_space(sue_core::ColorSpace::Srgb)
        .rgb
        .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    egui::Color32::from_rgb(r, g, b)
}

/// The entity whose keyframes a row shows: the camera folder, a layer's
/// own, or the animation folder's.
fn keyed(track: &Track) -> Option<EntityId> {
    anim::track_folder(track).or_else(|| anim::setup::track_layer(track))
}

/// Folding a row, disabling its motion or undoing a copy can leave marks
/// that must not participate in the next gesture.
fn live_mark(
    arena: &sue_core::Arena,
    sequence: &Sequence,
    layout: &[Row],
    layer: EntityId,
    frame: u32,
) -> bool {
    let Some(row) = layout
        .iter()
        .find(|row| keyed(&sequence.tracks[row.track]) == Some(layer))
    else {
        return false;
    };
    let Ok(entity) = arena.get_by_id(layer) else {
        return false;
    };
    let time = sue_core::Time::from_frames(i64::from(frame), sequence.rate);
    (row.kind == Kind::Camera || anim::motion::keyframes_on(entity))
        && entity
            .ext::<sue_model::Animation>()
            .is_some_and(|animation| {
                animation.channels().any(|(_, curve)| {
                    curve
                        .keys()
                        .binary_search_by_key(&time, |key| key.time)
                        .is_ok()
                })
            })
}

/// A key's mark at `at`: Smooth a diamond, Linear a diamond outline, Hold
/// a square, so the three read apart without color.
fn key_mark(painter: &egui::Painter, at: Pos2, size: f32, ease: Ease, ink: egui::Color32) {
    let half = size / 2.0;
    let (across, down) = (Vec2::X * half, Vec2::Y * half);
    let diamond = vec![at - down, at + across, at + down, at - across];
    let width = size / 6.0;
    let pen = Stroke::new(width, ink);
    match ease {
        Ease::Smooth => {
            painter.add(Shape::convex_polygon(diamond, ink, pen));
        }
        Ease::Linear => {
            painter.add(Shape::closed_line(diamond, pen));
        }
        Ease::Hold => {
            let side = size * 0.75;
            let square = Rect::from_center_size(at, egui::Vec2::splat(side));
            painter.rect_filled(square, CornerRadius::ZERO, ink);
        }
    }
}

// Seek to the beat under the left edge, even in a hold that began far
// off screen. Do not start a fresh grid at the viewport or after a cut.
fn visible_ticks(span: Span, rate: Rate, shown: std::ops::Range<u32>) -> impl Iterator<Item = u32> {
    let left = shown.start.max(span.start);
    let right = shown.end.min(span.end);
    let first = span.sample(rate, left);
    std::iter::successors((left < right).then_some(first), move |&at| {
        let next = span.next(rate, at);
        (next < right).then_some(next)
    })
    .filter(move |&at| at >= left)
}

/// Motion ticks hang from the top of the key strip, drawing ticks rise
/// from the bottom of the cel strip. Neither changes any pointer target.
fn timing_marks(
    track: &Track,
    rate: Rate,
    shown: std::ops::Range<u32>,
    area: Rect,
    column: impl Fn(u32) -> f32,
    painter: &egui::Painter,
    theme: &Theme,
) -> bool {
    if !matches!(track.kind.as_str(), anim::CELS | anim::setup::LAYER) {
        return false;
    }
    let mut mapped = false;
    for lane in [Lane::Drawings, Lane::Motion] {
        if lane == Lane::Drawings && track.kind != anim::CELS
            || track.properties.get(lane.key()).is_none()
            || cadence::visible(track, lane, 0..u32::MAX).next().is_none()
        {
            continue;
        }
        mapped = true;
        let inset = theme.space(Space::P2);
        let (y, tip) = match lane {
            Lane::Drawings => (area.bottom() - inset, area.bottom() - inset * 2.),
            Lane::Motion => (area.top() + inset, area.top() + inset * 2.),
        };
        let rail = theme.hairline();
        let tick = Stroke::new(theme.space(Space::P2), theme.text_muted());
        for span in cadence::visible(track, lane, shown.clone()) {
            let left = column(span.start.max(shown.start));
            let right = column(span.end.min(shown.end));
            painter.hline(left..=right, y, rail);
            for at in visible_ticks(span, rate, shown.clone()) {
                painter.vline(column(at), y.min(tip)..=y.max(tip), tick);
            }
        }
    }
    mapped
}

impl SuePaint {
    /// Route the user's Delete binding before canvas shortcuts run. A
    /// range still uses Delete Frames, and a single cel loses only its
    /// assignment, leaving the drawing in its folder for reuse.
    pub(crate) fn delete_focused_frames(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let focused = ctx.memory(|memory| memory.focused());
        if self.anim_ui.graph.take_delete(focused) {
            return true;
        }
        let Some((picture, sequence, _)) = self.current_timeline(&cx.world.arena) else {
            return false;
        };
        // A drag is still a preview. Never clear ink or edit its source
        // while the pointer is down.
        if self.anim_ui.press.is_some() {
            return true;
        }
        let Some(focus) = focused else {
            return false;
        };
        let Some(track) = (0..sequence.tracks.len())
            .find(|&index| focus == egui::Id::unique(("timeline-cells", picture, index)))
        else {
            return false;
        };
        let selection = self.timeline_selection(&cx.world.arena, sequence);
        let range = selection.tracks.contains(&track)
            && (selection.tracks.len() > 1 || selection.span() > 1);
        if range {
            self.run("anim.edit.delete", cx);
        } else {
            let row = &sequence.tracks[track];
            if !anim::editing::range::editable(&cx.world.arena, row) {
                cx.fail(tr!("timeline-locked-rows"));
                return true;
            }
            let frame = self.doc().map_or(0, |doc| doc.frame);
            if let Some(layer) = ctx.data(|data| data.get_temp::<EntityId>(focus.with("motion"))) {
                // A folder can have a transform key and a cel at the
                // same time. Only the band the user picked owns Delete.
                if keyed(row) == Some(layer) {
                    self.timeline_action(cx, Action::GoKey { track, frame });
                    self.run("anim.key.layer_delete", cx);
                }
            } else {
                let command = if row.kind == anim::CELS {
                    "anim.key.delete"
                } else {
                    "anim.key.layer_delete"
                };
                self.timeline_action(cx, Action::Go { track, frame });
                self.run(command, cx);
            }
        }
        true
    }

    /// The keyboard on a row's frames: Tab reaches them (the row becomes
    /// the current track), Left and Right step the frame, Home and End go
    /// to the first and the last, Enter or Space picks the frame shown.
    /// While they hold keyboard focus, the frame shown on the row has the
    /// focus ring (`cell`, drawn with `painter`).
    fn cells_keyboard(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        (track, frame, length): (usize, u32, u32),
        actions: &mut Vec<Action>,
        (cell, painter): (Rect, &egui::Painter),
        theme: &Theme,
    ) {
        if response.gained_focus()
            && let Some(doc) = self.doc_mut()
        {
            doc.track = track;
        }
        if !response.has_focus() {
            if response.lost_focus() {
                ui.data_mut(|data| data.remove::<EntityId>(response.id.with("motion")));
            }
            return;
        }
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            );
        });
        let last = length.saturating_sub(1);
        let (left, right, home, end, pick) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowLeft),
                input.key_pressed(egui::Key::ArrowRight),
                input.key_pressed(egui::Key::Home),
                input.key_pressed(egui::Key::End),
                input.key_pressed(egui::Key::Enter) || input.key_pressed(egui::Key::Space),
            )
        });
        let to = if home {
            Some(0)
        } else if end {
            Some(last)
        } else if left {
            frame.checked_sub(1)
        } else if right {
            (frame < last).then_some(frame + 1)
        } else {
            None
        };
        if let Some(to) = to {
            self.anim_ui.picked_keys.clear();
            self.anim_ui.selection = Some(Selection::dragged(vec![track], to, to));
            let motion = ui.data(|data| data.get_temp::<EntityId>(response.id.with("motion")));
            actions.push(if motion.is_some() {
                Action::GoKey { track, frame: to }
            } else {
                Action::Go { track, frame: to }
            });
        }
        if pick {
            self.anim_ui.picked_keys.clear();
            self.anim_ui.selection = Some(Selection::dragged(vec![track], frame, frame));
        }
        if wm_ui::focus_visible(ui.ctx()) && cell.is_positive() {
            wm_ui::paint_focus_ring(
                painter,
                cell.shrink(theme.space(Space::P2)),
                theme.radius(wm_ui::Radius::Xs),
                1.0,
                theme,
            );
        }
    }

    /// The picture of `id` in `rect` (kept to its aspect, over the
    /// checkerboard of clear), from the same thumbnails the layer palette
    /// keeps.
    pub(crate) fn cel_thumb(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        id: EntityId,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.track_thumb(painter, rect, id, &cx.world.arena, cx.textures, theme);
    }

    fn track_thumb(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        id: EntityId,
        arena: &sue_core::Arena,
        textures: &mut dyn sue_platform::TextureUpload,
        theme: &Theme,
    ) {
        if !rect.intersects(painter.clip_rect()) || !rect.is_positive() {
            return;
        }
        let Ok(entity) = arena.get_by_id(id) else {
            return;
        };
        let revision = entity.revision();
        let pixels_wanted = [
            (rect.width() * 2.0).ceil().max(1.0) as u32,
            (rect.height() * 2.0).ceil().max(1.0) as u32,
        ];
        if self
            .thumbs
            .get(&id)
            .is_none_or(|(had, _, _)| *had != revision)
            && let Some((pixels, size)) =
                composite::thumbnail(arena, id, pixels_wanted.map(|side| side.max(96)))
        {
            self.thumbs.insert(id, (revision, pixels, size));
        }
        let Some((revision, pixels, size)) = self.thumbs.get(&id) else {
            return;
        };
        let aspect = size[0] as f32 / size[1].max(1) as f32;
        let fit = if aspect > rect.width() / rect.height() {
            egui::Vec2::new(rect.width(), rect.width() / aspect)
        } else {
            egui::Vec2::new(rect.height() * aspect, rect.height())
        };
        let image = Rect::from_min_size(rect.min, fit);
        let cell = theme.space(Space::P2);
        sue_wm::checker_fill(painter, image, 0.0, cell);
        if let Some(texture) = textures.texture(
            crate::studio::texture_key(id, 0x7448_554d_4253),
            *revision,
            *size,
            4,
            pixels,
            false,
        ) {
            // A picture drawn as it is: no tint.
            let as_it_is: egui::Color32 = egui::Rgba::WHITE.into();
            painter.image(
                texture,
                image,
                Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                as_it_is,
            );
        }
        painter.rect_stroke(
            image,
            CornerRadius::ZERO,
            theme.hairline(),
            egui::StrokeKind::Outside,
        );
    }

    /// Draw only visible columns, always measured against the complete
    /// clip. Vertical scrolling must not change the apparent amplitude.
    fn waveform(
        &mut self,
        painter: &egui::Painter,
        rect: Rect,
        (track, clip): (usize, &sue_model::Clip),
        cx: &AppletContext<'_>,
        ink: egui::Color32,
    ) {
        use super::audio::{clip_sound, peak_blocks, visible_peaks, waveform_key};
        let visible = rect.intersect(painter.clip_rect());
        if !visible.is_positive() {
            return;
        }
        let Some((pcm, revision)) = clip_sound(&cx.world.arena, clip.source) else {
            return;
        };
        let sound = anim::audio::Window::new(clip, pcm);
        let key = waveform_key(clip, revision);
        let cache = self
            .anim_ui
            .peaks
            .entry(track)
            .or_insert_with(|| (key, peak_blocks(sound)));
        if cache.0 != key {
            *cache = (key, peak_blocks(sound));
        }
        let columns = visible.left() - rect.left()..visible.right() - rect.left();
        let middle = rect.center().y;
        let half = rect.height() / 2.0;
        let width = painter.pixels_per_point().recip().max(1.0);
        let pen = Stroke::new(width, ink);
        let volume = anim::volume_of(clip);
        let painter = painter.with_clip_rect(rect);
        for (column, peak) in visible_peaks(sound, &cache.1, rect.width(), columns) {
            let x = rect.left() + column as f32 + 0.5;
            let reach = ((peak * volume).min(1.0) * half).max(width / 2.0);
            painter.line_segment([pos2(x, middle - reach), pos2(x, middle + reach)], pen);
        }
    }

    fn thumbnail_menu(&self, cx: &AppletContext<'_>) -> MenuItem {
        MenuItem::Sub {
            label: tr!("thumbnail-size"),
            items: Thumbs::ALL
                .iter()
                .map(|(_, size)| {
                    let command = format!("anim.thumbnails.{size}");
                    let label = Self::button_name(&command);
                    let keys = self.command_keys(&command, &cx.world.rice);
                    MenuItem::action(label, command).key(keys)
                })
                .collect(),
        }
    }

    /// The commands a right click on a frame of `row` offers, Clip Studio
    /// Paint's list: the folder's cels by name, then New and Duplicate,
    /// Delete, Cut, Copy, Paste, the clips, labels, keys and frames.
    fn cell_menu(
        &self,
        cx: &AppletContext<'_>,
        picture: EntityId,
        sequence: &Sequence,
        row: Row,
    ) -> Vec<MenuItem> {
        let item = |command: &str| {
            let label = crate::commands::registry()
                .label(command)
                .unwrap_or_else(|| command.to_owned());
            MenuItem::action(label, command).key(self.command_keys(command, &cx.world.rice))
        };
        let arena = &cx.world.arena;
        let mut items = Vec::new();
        match row.kind {
            Kind::Audio => {
                return vec![
                    item("anim.audio.settings"),
                    item("anim.audio.mute"),
                    MenuItem::Separator,
                    item("anim.audio.delete"),
                ];
            }
            Kind::Cels => {
                if let Some(folder) = anim::track_folder(&sequence.tracks[row.track]) {
                    for (cel, name) in super::bar::cel_choices(arena, picture, folder) {
                        items.push(MenuItem::action(name, format!("anim.cel.show.{cel}")));
                    }
                }
                items.push(MenuItem::action(tr!("blank-cel"), "anim.cel.show.blank"));
                items.push(MenuItem::Separator);
                items.push(item("anim.cel.new"));
                items.push(item("anim.cel.duplicate"));
                items.push(MenuItem::Sub {
                    label: tr!("cel-drawing-role"),
                    items: vec![
                        item("anim.drawing.key"),
                        item("anim.drawing.breakdown"),
                        item("anim.drawing.between"),
                        item("anim.drawing.clear"),
                        item("anim.drawing.prev"),
                        item("anim.drawing.next"),
                    ],
                });
                items.push(item("anim.cel.assign"));
                items.push(MenuItem::action(
                    tr!("delete-cel-assignment"),
                    "anim.key.delete",
                ));
                // Place Layer Here: a layer from outside the folder
                // becomes its cel, shown from this frame on.
                let folder = anim::track_folder(&sequence.tracks[row.track]);
                // Not the folder itself, not already a cel in it, and not
                // a folder that holds it.
                let holders =
                    folder.map_or_else(Vec::new, |own| crate::doc::folders_around(arena, own));
                let placeable = |layer: EntityId| {
                    folder != Some(layer)
                        && crate::doc::folder_of(arena, layer) != folder
                        && !holders.contains(&layer)
                };
                let outside: Vec<MenuItem> = crate::doc::layers(arena, picture)
                    .into_iter()
                    .rev()
                    .filter(|layer| placeable(layer.id))
                    .take(40)
                    .map(|info| MenuItem::action(info.name, format!("anim.cel.place.{}", info.id)))
                    .collect();
                if folder.is_some() && !outside.is_empty() {
                    items.push(MenuItem::Sub {
                        label: tr!("place-layer-here"),
                        items: outside,
                    });
                }
                items.push(MenuItem::Separator);
            }
            Kind::Camera | Kind::Layer => {}
        }
        if matches!(row.kind, Kind::Layer | Kind::Cels)
            && anim::cadence::owner(arena, picture, &sequence.tracks[row.track]).is_some()
        {
            items.push(item("anim.actor.timing"));
        }
        // The keyframe commands: on a camera or a layer's row, and on an
        // animation folder's whose keyframes are on.
        let keyed = row.kind != Kind::Cels
            || anim::track_folder(&sequence.tracks[row.track])
                .and_then(|folder| arena.get_by_id(folder).ok())
                .is_some_and(anim::motion::keyframes_on);
        if keyed {
            items.push(item("anim.key.layer"));
            items.push(MenuItem::Sub {
                label: tr!("keyframe-interpolation"),
                items: Ease::ALL
                    .iter()
                    .map(|ease| item(&format!("anim.key.ease.{}", ease.name())))
                    .collect(),
            });
            items.push(item("anim.key.layer_delete"));
            items.push(MenuItem::Separator);
        }
        items.extend([
            item("anim.edit.delete"),
            item("anim.edit.cut"),
            item("anim.edit.copy"),
            item("anim.edit.paste"),
            item("anim.edit.paste_copies"),
            item("anim.edit.repeat"),
            item("anim.motion"),
            MenuItem::Separator,
            item("anim.clip.split"),
            item("anim.clip.merge"),
            item("anim.clip.first"),
            item("anim.clip.last"),
            MenuItem::Separator,
        ]);
        if row.kind == Kind::Cels {
            items.extend([
                item("anim.track_label.inbetween"),
                item("anim.track_label.inbetween-done"),
            ]);
            items.push(MenuItem::Sub {
                label: tr!("track-label"),
                items: ["reverse-sheet", "none"]
                    .iter()
                    .map(|kind| item(&format!("anim.track_label.{kind}")))
                    .collect(),
            });
        }
        items.extend([
            item("anim.label"),
            MenuItem::Separator,
            item("anim.frame.insert"),
            item("anim.frame.delete"),
            MenuItem::Separator,
            item("anim.play_range.start"),
            item("anim.play_range.end"),
            MenuItem::Separator,
            self.thumbnail_menu(cx),
        ]);
        items
    }

    /// The tracks of the Timeline palette, in `area` under its bar.
    #[expect(
        clippy::too_many_lines,
        reason = "the whole frames area, drawn in order"
    )]
    pub(crate) fn timeline_ui(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let density = Density::of(ui);
        let row_size = density.row();
        let pad = theme.space(Space::P8);
        let half_pad = theme.space(Space::P2);
        let quarter_row = density.row() / 4.0;
        let line_width = theme.hairline().width;
        let thick = line_width * 2.0;
        let touch = density == Density::Touch || sue_wm::widgets::is_touch(ui.ctx());
        let shown = self.timeline_shown(&cx.world.arena);
        let names_width = if touch && shown.is_none() {
            area.width()
        } else {
            names::width(area.width(), density, touch)
        };
        let names = Rect::from_min_max(area.min, pos2(area.left() + names_width, area.bottom()));
        ui.painter()
            .vline(names.right(), area.y_range(), theme.hairline());
        let Some((picture, sequence, length, previewing)) = shown else {
            // No timeline yet: say how to make one, with the button.
            let inner = names.shrink(pad);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            child.label(
                egui::RichText::new(tr!("this-canvas-has-no-timeline"))
                    .font(theme.text_font(TextRole::Caption))
                    .color(theme.text_muted()),
            );
            let name = Self::button_name("anim.timeline.new");
            let keys = self.command_keys("anim.timeline.new", &cx.world.rice);
            if wm_ui::button("timeline-make", &name)
                .shortcut(&keys)
                .icon(icon("timeline-new"))
                .show(&mut child, theme)
                .clicked()
            {
                self.anim_command("anim.timeline.new", cx);
            }
            return;
        };
        let arena = &cx.world.arena;
        let (frame, current_track) = self.doc().map_or((0, 0), |doc| (doc.frame, doc.track));
        let fps = anim::fps(&sequence).round().max(1.0) as u32;
        let settings = anim::setup::Settings::of(arena, picture);
        let (play_start, play_end) = settings.range(length);
        let thumbs = self.anim_ui.thumbs;
        let stack: HashMap<_, _> = sue_model::picture::layers(arena, picture)
            .into_iter()
            .enumerate()
            .map(|(index, layer)| (layer, index))
            .collect();
        // Compute nesting and the set of foldable rows once. A deep
        // stack must not walk every ancestor again for each comparison.
        let with_rows: HashSet<_> = sequence.tracks.iter().filter_map(keyed).collect();
        let mut parents = HashSet::new();
        let layout = rows(&sequence, row_size, thumbs, |track| {
            let Some(layer) = keyed(track) else {
                return Place::default();
            };
            if anim::setup::track_layer(track).is_some()
                && (!stack.contains_key(&layer) || !anim::setup::standalone_layer(arena, layer))
            {
                return Place {
                    folded: true,
                    ..Place::default()
                };
            }
            let mut depth = 0;
            let mut folded = false;
            for folder in crate::doc::folders_around(arena, layer) {
                if with_rows.contains(&folder) {
                    depth += 1;
                    folded |= !crate::doc::is_open(arena, folder);
                    parents.insert(folder);
                }
            }
            Place {
                stack: stack.get(&layer).copied(),
                depth,
                folded,
                keys: track.kind == anim::CELS
                    && arena.get_by_id(layer).is_ok_and(anim::motion::keyframes_on),
            }
        });
        let ruler = row_size * 1.5;
        let ruler_half = ruler / 2.0;
        // The shape of the cels' pictures: the canvas's, kept in reason.
        let aspect = arena
            .get_by_id(picture)
            .ok()
            .and_then(sue_model::picture::size)
            .map_or(1.0, |[w, h]| (w as f32 / h.max(1) as f32).clamp(0.5, 2.5));
        let frames_area = Rect::from_min_max(pos2(names.right(), area.top()), area.max);
        let content = ruler + layout.last().map_or(0.0, |row| row.top + row.height);
        let mut step = self.timeline_view.step(frames_area.width(), length);
        if self.timeline_view.step.is_none() {
            self.timeline_view.fitted = Some(step);
        }
        // Over the frames, as Clip Studio Paint: the wheel zooms around the
        // pointer, Shift and the wheel pan, Alt and the wheel scroll the
        // tracks, Space and a drag or the middle button pan.
        let hover = ui.ctx().pointer_hover_pos();
        let over = hover.filter(|_| ui.rect_contains_pointer(frames_area));
        let (space_held, middle, primary, drag) = ui.input(|input| {
            let pen = &input.pointer;
            let space = input.key_down(egui::Key::Space);
            (space, pen.middle_down(), pen.primary_down(), pen.delta())
        });
        let panning = over.is_some() && (middle || (space_held && primary));
        if let Some(pos) = over {
            let cursor = if panning {
                self.timeline_view.pan(drag.x, step);
                self.timeline_view.scroll(drag.y);
                Some(CursorIcon::Grabbing)
            } else {
                space_held.then_some(CursorIcon::Grab)
            };
            if let Some(cursor) = cursor {
                ui.ctx().set_cursor_icon(cursor);
            }
            let (wheel, held) = ui.input(|input| (input.smooth_scroll_delta, input.modifiers));
            let (shift, alt) = (held.shift, held.alt);
            if wheel != egui::Vec2::ZERO {
                step =
                    self.timeline_view
                        .wheel(step, pos.x - frames_area.left(), wheel, shift, alt);
                // The timeline took the wheel: nothing under it scrolls.
                ui.input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
            }
        }
        let shown = self.timeline_view.settle(
            frame,
            length,
            frames_area.width(),
            step,
            content,
            area.height(),
        );
        let origin = self.timeline_view.first;
        let down = self.timeline_view.down;
        let first = origin.floor() as u32;
        // The ruler numbers frames past the end too, so the last frame
        // shown is the frames' right edge, not the timeline's.
        let last_seen = first + shown + 1;
        let column = |at: u32| frames_area.left() + (at as f32 - origin) * step;
        let at_pointer = |pos: Pos2| (origin + (pos.x - frames_area.left()) / step).max(0.0) as u32;
        // Names in the body size, numbers in the caption size.
        let font = theme.text_font(TextRole::Body);
        let micro = theme.text_font(TextRole::Caption);
        let painter = ui.painter().with_clip_rect(frames_area);
        let ruler_rect = Rect::from_min_max(
            frames_area.min,
            pos2(frames_area.right(), frames_area.top() + ruler),
        );
        let below = Rect::from_min_max(
            pos2(frames_area.left(), ruler_rect.bottom()),
            frames_area.max,
        );
        let half_ruler = ruler_rect.top() + ruler / 2.0;

        // ----- The timeline picker, at the left of the ruler.
        let picker = Rect::from_min_max(
            names.min + egui::Vec2::splat(half_pad),
            pos2(names.right() - half_pad, names.top() + ruler - half_pad),
        );
        let timelines = anim::setup::timelines(arena, picture);
        let titles: Vec<String> = timelines.iter().map(|entry| entry.name.clone()).collect();
        let mut chosen = timelines
            .iter()
            .position(|entry| entry.aside.is_none())
            .unwrap_or(0);
        let mut actions: Vec<Action> = Vec::new();
        {
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(picker)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            Density::Compact.scope(&mut child, |ui| {
                if wm_ui::dropdown("timeline-picker", &mut chosen, &titles)
                    .label(&tr!("timeline-list"))
                    .width(picker.width())
                    .show(ui, theme)
                    .changed()
                    && let Some(aside) = timelines.get(chosen).and_then(|entry| entry.aside)
                {
                    actions.push(Action::Switch(aside));
                }
            });
        }

        // ----- The ruler: seconds, division lines, numbered frames, labels
        // and the playback range.
        let division = settings.division.max(1);
        let every = {
            let wanted = ((row_size / step).ceil() as u32).max(1);
            if wanted <= 1 {
                1
            } else {
                wanted.div_ceil(division) * division
            }
        };
        for second in (first / fps)..=(last_seen / fps) {
            let (from, to) = (second * fps, (second + 1) * fps);
            if second % 2 == 1 {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(column(from), half_ruler),
                        pos2(column(to), frames_area.bottom()),
                    ),
                    CornerRadius::ZERO,
                    theme.fill_hover(),
                );
            }
            painter.vline(
                column(from),
                ruler_rect.top()..=half_ruler,
                theme.hairline(),
            );
            painter.text(
                pos2(
                    column(from) + pad / 2.0,
                    (ruler_rect.top() + half_ruler) / 2.0,
                ),
                Align2::LEFT_CENTER,
                format!("{second}s"),
                micro.clone(),
                theme.text_muted(),
            );
        }
        for at in first..last_seen {
            let x = column(at);
            let division_line = at % division == 0;
            painter.vline(
                x,
                below.y_range(),
                if division_line {
                    theme.hairline()
                } else {
                    Stroke::new(theme.hairline().width, theme.fill_hover())
                },
            );
            if at % every == 0 || every == 1 {
                // Clear of the playback range's first handle (as wide as
                // `pad`), which sits on the same frame.
                let clear = if at == play_start { pad } else { 0.0 };
                painter.text(
                    pos2(x + pad / 2.0 + clear, half_ruler + ruler / 4.0),
                    Align2::LEFT_CENTER,
                    self.anim_ui.unit.show(at, fps),
                    micro.clone(),
                    if at < length {
                        theme.text
                    } else {
                        theme.text_disabled(theme.panel)
                    },
                );
            }
        }
        // Left of frame 1 the ruler goes on, numbered 0, -1 and on when
        // it counts frames (seconds and timecode have no time before the
        // first), and shaded like what lies past the end.
        let numbered = self.anim_ui.unit == super::TimeUnit::Frames;
        if origin < 0.0 {
            let before = origin.floor() as i64;
            for at in before..0 {
                let x = frames_area.left() + (at as f32 - origin) * step;
                painter.vline(
                    x,
                    below.y_range(),
                    Stroke::new(theme.hairline().width, theme.fill_hover()),
                );
                if numbered && (at.rem_euclid(i64::from(every)) == 0 || every == 1) {
                    painter.text(
                        pos2(x + pad / 2.0, half_ruler + ruler / 4.0),
                        Align2::LEFT_CENTER,
                        (at + 1).to_string(),
                        micro.clone(),
                        theme.text_disabled(theme.panel),
                    );
                }
            }
            painter.rect_filled(
                Rect::from_min_max(
                    pos2(frames_area.left(), half_ruler),
                    pos2(column(0), frames_area.bottom()),
                ),
                CornerRadius::ZERO,
                theme.scrim(),
            );
        }
        painter.hline(frames_area.x_range(), half_ruler, theme.hairline());
        painter.hline(frames_area.x_range(), ruler_rect.bottom(), theme.hairline());
        // What lies past the end is shaded.
        if (length as f32) < origin + shown as f32 {
            painter.rect_filled(
                Rect::from_min_max(pos2(column(length), half_ruler), frames_area.max),
                CornerRadius::ZERO,
                theme.scrim(),
            );
        }
        // A click or drag on the ruler goes to that frame; hovering it
        // names the frame under the pointer. It is sensed before the
        // playback range's two handles, so a press on a handle drags the
        // handle (the widget sensed last is on top).
        let ruler_response = ui.interact(
            ruler_rect,
            ui.scope_id().with("timeline-ruler"),
            Sense::click_and_drag(),
        );
        // The playback range: the frames outside it are shaded on the
        // ruler, and its two ends are handles.
        let marker_width = pad;
        let start_x = column(play_start);
        let end_x = column(play_end + 1);
        for (from, to) in [
            (frames_area.left(), start_x),
            (end_x, column(length.max(play_end + 1))),
        ] {
            if to > from {
                painter.rect_filled(
                    Rect::from_min_max(pos2(from, half_ruler), pos2(to, ruler_rect.bottom())),
                    CornerRadius::ZERO,
                    theme.scrim(),
                );
            }
        }
        let markers = [
            (
                true,
                Rect::from_min_max(
                    pos2(start_x, half_ruler),
                    pos2(start_x + marker_width, ruler_rect.bottom()),
                ),
            ),
            (
                false,
                Rect::from_min_max(
                    pos2(end_x - marker_width, half_ruler),
                    pos2(end_x, ruler_rect.bottom()),
                ),
            ),
        ];
        let mut on_marker = false;
        let mut drag_marker = None;
        let mut end_marker = false;
        for (start, rect) in markers {
            let response = ui
                .interact(
                    rect.intersect(ruler_rect),
                    ui.scope_id().with(("timeline-play-marker", start)),
                    Sense::drag(),
                )
                .on_hover_text(if start {
                    tr!("drag-to-set-the-first-frame-played")
                } else {
                    tr!("drag-to-set-the-last-frame-played")
                });
            let lit = response.hovered() || response.dragged();
            on_marker |= lit;
            painter.rect_filled(
                rect,
                CornerRadius::same(theme.radius(wm_ui::Radius::Xs) as u8),
                if lit { theme.text } else { theme.text_muted() },
            );
            if response.drag_started() {
                self.anim_ui.marker = Some(start);
            }
            if response.dragged()
                && let Some(pos) = response.interact_pointer_pos()
            {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                let to = at_pointer(pos);
                let to = if start { to } else { to.saturating_sub(1) };
                drag_marker = Some((start, to));
            }
            if response.drag_stopped() {
                self.anim_ui.marker = None;
                end_marker = true;
            }
        }
        // Timeline labels: a tag and the name over their frame.
        for label in anim::setup::labels(&cx.world.arena, picture) {
            let x = column(label.frame);
            sue_wm::icons::paint(
                &painter,
                Rect::from_min_size(pos2(x, ruler_rect.top()), egui::Vec2::splat(ruler_half)),
                icon("tag"),
                theme.text,
            );
            painter.text(
                pos2(x + ruler / 2.0, (ruler_rect.top() + half_ruler) / 2.0),
                Align2::LEFT_CENTER,
                label.name,
                micro.clone(),
                theme.text,
            );
        }
        // A click or drag on the ruler goes to that frame; hovering it
        // names the frame under the pointer.
        if !on_marker && let Some(pos) = ruler_response.hover_pos() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            let at = at_pointer(pos);
            ruler_response.clone().on_hover_text_at_pointer(tr!(
                "frame-under-the-pointer",
                value = self.anim_ui.unit.show(at, fps)
            ));
        }
        if self.anim_ui.marker.is_none()
            && !panning
            && (ruler_response.clicked() || ruler_response.dragged())
            && let Some(pos) = ruler_response.interact_pointer_pos()
        {
            self.anim_ui.picked_keys.clear();
            self.go_to_frame(&cx.world.arena, i64::from(at_pointer(pos).min(length - 1)));
        }

        // ----- The rows.
        let rows_top = area.top() + ruler;
        let rows_area = Rect::from_min_max(pos2(names.left(), rows_top), names.max);
        let names_painter = ui.painter().with_clip_rect(rows_area);
        let cells_painter = painter.with_clip_rect(below);
        if self.anim_ui.selection_picture != Some(picture)
            || self.anim_ui.selection.as_ref().is_some_and(|selection| {
                selection.end > length
                    || selection
                        .tracks
                        .iter()
                        .any(|&track| !layout.iter().any(|row| row.track == track))
            })
        {
            self.anim_ui.selection_picture = Some(picture);
            self.anim_ui.selection = None;
            self.anim_ui.press = None;
        }
        if self.anim_ui.selection.is_none()
            || self.anim_ui.picked_keys.iter().any(|&(layer, at)| {
                at >= length || !live_mark(arena, &sequence, &layout, layer, at)
            })
        {
            self.anim_ui.picked_keys.clear();
            if self
                .anim_ui
                .press
                .is_some_and(|press| press.keyframe.is_some())
            {
                self.anim_ui.press = None;
            }
        }
        let selection = self.anim_ui.selection.clone();
        let press = self.anim_ui.press;
        let hover_frame = hover.filter(|pos| below.contains(*pos)).map(at_pointer);
        let key_preview = press.and_then(|press| {
            let (_, duplicate) = press.keyframe?;
            let offset = i64::from(hover_frame?.min(length - 1)) - i64::from(press.frame);
            anim::editing::range::shifted_keys(&self.anim_ui.picked_keys, length, offset, duplicate)
                .map(|_| offset)
        });
        let row_at = |y: f32| {
            layout.iter().position(|row| {
                y >= rows_top + row.top - down && y < rows_top + row.top - down + row.height
            })
        };
        let hovered_row = hover.and_then(|pos| row_at(pos.y));
        let mut menu_picked: Option<String> = None;
        self.anim_ui.cel_rows.clear();
        self.anim_ui.peaks.retain(|index, _| {
            sequence
                .tracks
                .get(*index)
                .is_some_and(|track| track.kind == anim::AUDIO)
        });
        self.anim_ui.frames_at = Some((frames_area.left(), origin, step, length));
        let mut audio_drop: Option<(usize, i64)> = None;
        let header_menu = [self.thumbnail_menu(cx)];
        for (index, row) in layout.iter().copied().enumerate() {
            let top = rows_top + row.top - down;
            if top > area.bottom() || top + row.height < rows_top {
                continue;
            }
            let track = &sequence.tracks[row.track];
            let name_rect =
                Rect::from_min_size(pos2(names.left(), top), vec2(names.width(), row.height));
            let cells = Rect::from_min_size(
                pos2(frames_area.left(), top),
                vec2(frames_area.width(), row.height),
            );
            if row.kind == Kind::Cels {
                self.anim_ui.cel_rows.push((cells, row.track));
            }
            let chosen = row.track == current_track;
            if chosen {
                names_painter.rect_filled(name_rect, CornerRadius::ZERO, theme.fill_selected());
                cells_painter.rect_filled(cells, CornerRadius::ZERO, theme.fill_hover());
            }
            names_painter.hline(names.x_range(), name_rect.bottom(), theme.hairline());
            cells_painter.hline(frames_area.x_range(), name_rect.bottom(), theme.hairline());
            // The frames picked on this row.
            if let Some(selection) = &selection
                && selection.tracks.contains(&row.track)
            {
                cells_painter.rect_filled(
                    Rect::from_min_max(
                        pos2(column(selection.start), top),
                        pos2(column(selection.end), top + row.height),
                    ),
                    CornerRadius::ZERO,
                    theme.fill_selected(),
                );
            }
            // The name column: the eye, the kind, the name and what shows.
            let line = top + row_size / 2.0;
            let target = keyed(track);
            let locked = target
                .and_then(|layer| cx.world.arena.get_by_id(layer).ok())
                .is_some_and(|entity| {
                    entity
                        .property(sue_model::picture::LOCKED)
                        .and_then(sue_core::Value::as_bool)
                        .unwrap_or(false)
                });
            // A track's eye follows its layer, or its own mute without one.
            let visible = match target.and_then(|layer| cx.world.arena.get_by_id(layer).ok()) {
                Some(layer) => sue_model::picture::LayerStyle::of(layer).visible,
                None => !track.muted,
            };
            // The layer's palette color, as a strip at the left of its
            // name and the line of what each cel holds.
            let tint = target
                .and_then(|layer| crate::doc::palette_color(&cx.world.arena, layer))
                .map(palette_ink);
            if let Some(tint) = tint {
                names_painter.rect_filled(
                    Rect::from_min_max(
                        pos2(names.left(), top),
                        pos2(names.left() + theme.space(Space::P4), top + row.height),
                    ),
                    CornerRadius::ZERO,
                    tint,
                );
            }
            let folder = target.filter(|folder| parents.contains(folder));
            let mut header = names::Header::new(
                name_rect,
                density,
                pad,
                row,
                !parents.is_empty(),
                folder.is_some(),
                locked,
            );
            let timed = timing_marks(
                track,
                sequence.rate,
                first..last_seen.min(length),
                Rect::from_min_max(pos2(cells.left(), top + row.notes), cells.max),
                column,
                &cells_painter,
                theme,
            );
            if timed {
                header.timing = Some(names::Timing::at(track, frame));
            }
            if row.kind != Kind::Audio {
                let eye = wm_ui::icon_button(
                    ("timeline-eye", row.track),
                    icon(if visible { "eye" } else { "eye-off" }),
                    &if row.kind == Kind::Cels {
                        tr!("show-or-hide-the-animation-folder")
                    } else {
                        tr!("show-or-hide")
                    },
                )
                .quiet()
                .show_at(ui, header.eye.intersect(rows_area), theme);
                if eye.clicked() {
                    actions.push(Action::Eye(row.track, !visible));
                }
            }
            if let Some(folder) = folder {
                let open = crate::doc::is_open(&cx.world.arena, folder);
                let fold = wm_ui::icon_button(
                    ("timeline-fold", row.track),
                    icon(if open { "caret-down" } else { "caret-right" }),
                    &tr!("fold-or-unfold-folder"),
                )
                .quiet()
                .show_at(ui, header.fold.intersect(rows_area), theme);
                if fold.clicked() {
                    actions.push(Action::Fold(folder, !open));
                }
            }
            let cel_now = (row.kind == Kind::Cels)
                .then(|| anim::cel_at(track, sequence.rate, frame))
                .flatten();
            // With keyframes on, the track is the layer's transform
            // (TRV-2), as Clip Studio Paint names it.
            let keyed = anim::setup::track_layer(track)
                .or_else(|| anim::track_folder(track))
                .and_then(|layer| cx.world.arena.get_by_id(layer).ok())
                .is_some_and(anim::motion::keyframes_on);
            let name = match row.kind {
                Kind::Audio if track.muted => format!("{}{}", track.name, tr!("muted")),
                Kind::Audio => track.name.clone(),
                _ => anim::track_name(&cx.world.arena, track),
            };
            let detail = match (row.kind, cel_now) {
                (Kind::Cels | Kind::Layer, _) if keyed => Some(tr!("transform")),
                (Kind::Cels, Some(cel)) => Some(
                    cx.world
                        .arena
                        .get_by_id(cel)
                        .map_or_else(|_| "?".to_owned(), exposure::marked_name),
                ),
                _ => None,
            };
            let title = header.paint(&names_painter, theme, row.kind, name, detail, chosen);
            let thumb_height = row_size * thumbs.rows();
            if let Some(cel) = cel_now
                && thumb_height > 0.0
            {
                // The cel's picture keeps the canvas's shape.
                let height = thumb_height - pad;
                let rect = Rect::from_min_size(
                    pos2(header.start, top + row_size + row.band),
                    vec2(height * aspect, height),
                )
                .intersect(rows_area);
                self.track_thumb(&names_painter, rect, cel, arena, cx.textures, theme);
            }
            let name_click = ui.interact(
                Rect::from_min_max(pos2(header.start, name_rect.top()), name_rect.max)
                    .intersect(rows_area),
                ui.scope_id().with(("timeline-name", row.track)),
                Sense::click(),
            );
            name_click.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &title));
            let name_click = name_click.on_hover_text(&title);
            if name_click.clicked() {
                actions.push(Action::Go {
                    track: row.track,
                    frame,
                });
            }
            if let Some(picked) = wm_ui::context_menu(
                ui,
                &name_click,
                &header_menu,
                &|name| self.state(name, &sue_wm::Facts::of(cx)),
                theme,
            ) {
                menu_picked = Some(picked);
            }

            // The frames: the clips in the palette color, unless Show
            // Palette Color on Clips is off.
            let clip_tint = tint.filter(|_| !self.anim_ui.palette_clips_hidden);
            match row.kind {
                Kind::Cels => {
                    let until = last_seen.min(length);
                    let keys: Vec<_> =
                        anim::visible_keys(track, sequence.rate, first..until).collect();
                    let mut strip = exposure::Strip::new(
                        Rect::from_min_max(pos2(cells.left(), top + row.band), cells.max),
                        row_size,
                        half_pad,
                    );
                    let start = |i: usize| keys.get(i).map_or(until, |key| key.0);
                    for (i, &(at, cel, wanted)) in keys.iter().enumerate() {
                        let end = start(i + 1);
                        if at >= end {
                            continue;
                        }
                        let x = column(at);
                        let span = Rect::from_min_max(
                            pos2(x, top + row.band),
                            pos2(column(end), cells.bottom()),
                        );
                        // The playhead also separates label slots. Leave its
                        // column edge clear when a compact run crosses it.
                        let before = if at == frame || i == 0 {
                            0.
                        } else {
                            x - column(start(i - 1))
                        };
                        let after = if end == frame {
                            0.
                        } else {
                            column(start(i + 2)) - column(end)
                        };
                        let slot = strip.slot(span, before, after);
                        let ink = if wanted.is_some() {
                            theme.text_muted()
                        } else {
                            theme.text
                        };
                        let drawing = cel.and_then(|id| arena.get_by_id(id).ok());
                        let name = match (drawing, cel) {
                            (Some(entity), _) => entity.name(),
                            (None, Some(_)) => "?",
                            _ => wanted.unwrap_or("x"),
                        };
                        let label_font = if span.width() < row_size * 2. {
                            &micro
                        } else {
                            &font
                        };
                        strip.label(&cells_painter, span, slot, name, label_font.clone(), ink);
                        if let Some(cel) = cel {
                            // Keep even a one-frame exposure visible at minimum zoom.
                            let inset = half_pad.min(span.width() * 0.2);
                            cells_painter.hline(
                                (x + inset)..=column(end) - inset,
                                strip.baseline(),
                                clip_tint.map_or_else(
                                    || Stroke::new(theme.hairline().width, theme.text_muted()),
                                    |tint| Stroke::new(thick, tint),
                                ),
                            );
                            if let Some(role) = drawing.and_then(anim::cels::drawing::Role::of) {
                                use anim::cels::drawing::Role;
                                let r = (step * 0.3).min(half_pad * 1.5);
                                let center = pos2(x + step.min(row_size) / 2.0, strip.baseline());
                                let stroke = Stroke::new(thick.min(r * 0.55), ink);
                                let p = |dx: f32, dy: f32| center + vec2(dx * r, dy * r);
                                // Center the mark on the exposure line. It can
                                // coexist with both timing notes and cel numbers.
                                match role {
                                    Role::Key => {
                                        cells_painter.add(egui::Shape::convex_polygon(
                                            vec![p(-1., 0.), p(0., -1.), p(1., 0.), p(0., 1.)],
                                            ink,
                                            Stroke::NONE,
                                        ));
                                    }
                                    Role::Breakdown => {
                                        cells_painter.add(egui::Shape::convex_polygon(
                                            vec![p(-1., 0.8), p(0., -1.), p(1., 0.8)],
                                            theme.panel,
                                            stroke,
                                        ));
                                    }
                                    Role::Between => {
                                        cells_painter.circle(center, r * 0.85, theme.panel, stroke);
                                    }
                                }
                                if below.contains(center) {
                                    crate::launchers::note_palette_mark(
                                        ui.ctx(),
                                        &format!("drawing-{}.{}.{at}", role.name(), row.track),
                                        center,
                                    );
                                }
                            }
                            if let Some(rect) = strip.thumbnail(span, aspect) {
                                self.track_thumb(
                                    &cells_painter,
                                    rect,
                                    cel,
                                    arena,
                                    cx.textures,
                                    theme,
                                );
                            }
                        }
                    }
                    // Track labels, in the strip over the cels: an
                    // in-between to draw an open circle, one drawn a
                    // filled circle, a reverse sheet a bar.
                    for (at, label) in anim::editing::track_labels(track) {
                        if !(first..last_seen).contains(&at) {
                            continue;
                        }
                        let center = pos2(column(at) + step / 2.0, top + row.notes / 2.0);
                        let radius = (step / 4.0).min(pad / 2.0 + 1.0);
                        if below.contains(center) {
                            crate::launchers::note_palette_mark(
                                ui.ctx(),
                                &format!("track-label.{}.{at}", row.track),
                                center,
                            );
                        }
                        match label {
                            TrackLabel::InBetween => {
                                cells_painter.circle_stroke(
                                    center,
                                    radius,
                                    Stroke::new(thick, theme.text),
                                );
                            }
                            TrackLabel::InBetweenDone => {
                                cells_painter.circle_filled(center, radius, theme.text);
                            }
                            TrackLabel::ReverseSheet => {
                                cells_painter.hline(
                                    (center.x - radius)..=(center.x + radius),
                                    center.y,
                                    Stroke::new(thick, theme.text),
                                );
                            }
                        }
                    }
                    // Named track labels, in their strip over the cels:
                    // the text from their frame, a line under it over
                    // their range.
                    for note in anim::editing::track_notes(track) {
                        let from = column(note.frame);
                        if note.range > 1 {
                            cells_painter.hline(
                                (from + pad / 4.0)..=column(note.frame + note.range) - pad / 4.0,
                                top + row.notes - thick,
                                Stroke::new(thick, theme.text_muted()),
                            );
                        }
                        cells_painter.text(
                            pos2(from + pad / 2.0, top + row.notes / 2.0),
                            Align2::LEFT_CENTER,
                            &note.name,
                            font.clone(),
                            theme.text_muted(),
                        );
                    }
                }
                Kind::Layer => {
                    // Its clips: the frames it shows on.
                    for clip in track.clips() {
                        let from =
                            crate::anim::frame_index(clip.start, sequence.rate).max(0) as u32;
                        if from >= last_seen {
                            break;
                        }
                        let to = crate::anim::frame_index(clip.end(), sequence.rate).max(0) as u32;
                        if to <= first {
                            continue;
                        }
                        let bar = Rect::from_min_max(
                            pos2(column(from) + 1.0, top + pad / 2.0),
                            pos2(column(to) - 1.0, top + row.height - pad / 2.0),
                        );
                        cells_painter.rect_filled(
                            bar,
                            CornerRadius::same(theme.radius(wm_ui::Radius::Xs) as u8),
                            theme.surface(2),
                        );
                        if let Some(tint) = clip_tint {
                            // A band of the palette color along its top.
                            cells_painter.rect_filled(
                                Rect::from_min_size(bar.min, vec2(bar.width(), thick + thick)),
                                CornerRadius::ZERO,
                                tint,
                            );
                        }
                        cells_painter.rect_stroke(
                            bar,
                            CornerRadius::same(theme.radius(wm_ui::Radius::Xs) as u8),
                            Stroke::new(theme.hairline().width, theme.border_strong()),
                            egui::StrokeKind::Inside,
                        );
                    }
                }
                Kind::Camera | Kind::Audio => {}
            }
            // Keys of the camera, a layer or a folder: a mark each, shaped
            // by how it moves on; an animation folder's in the band over
            // its cels. Each names its frame and how it moves on, on hover.
            let mut key_tip: Option<String> = None;
            // Where each mark is, so a press on one drags that keyframe.
            let mut key_spots: Vec<(EntityId, u32, Rect)> = Vec::new();
            if row.kind != Kind::Audio
                && let Some(layer) = target
                && (row.kind == Kind::Camera
                    || cx
                        .world
                        .arena
                        .get_by_id(layer)
                        .is_ok_and(anim::motion::keyframes_on))
            {
                let size = (row_size / 2.0).min(step.max(pad));
                for time in anim::motion::key_times(&cx.world.arena, layer) {
                    let at = crate::anim::frame_index(time, sequence.rate).max(0) as u32;
                    let ease =
                        anim::motion::ease_at(&cx.world.arena, layer, time).unwrap_or(Ease::Linear);
                    let y = if row.kind == Kind::Cels && row.band > row.notes {
                        top + (row.band + row.notes) / 2.0
                    } else if row.kind == Kind::Cels {
                        top + row.height - row_size / 2.0
                    } else {
                        line
                    };
                    let center = pos2(column(at) + step / 2.0, y);
                    key_mark(&cells_painter, center, size, ease, theme.text);
                    let spot = Rect::from_center_size(center, egui::Vec2::splat(size.max(pad)));
                    key_spots.push((layer, at, spot));
                    if self.anim_ui.picked_keys.contains(&(layer, at)) {
                        cells_painter.rect_stroke(
                            spot.expand(half_pad),
                            CornerRadius::ZERO,
                            Stroke::new(thick, theme.focus()),
                            egui::StrokeKind::Inside,
                        );
                        if let Some(offset) = key_preview.filter(|&offset| offset != 0) {
                            let to = (i64::from(at) + offset) as u32;
                            key_mark(
                                &cells_painter,
                                pos2(column(to) + step / 2.0, y),
                                size,
                                ease,
                                theme.focus(),
                            );
                        }
                    }
                    if below.contains(center) {
                        crate::launchers::note_palette_mark(
                            ui.ctx(),
                            &format!("keyframe.{}.{at}", row.track),
                            center,
                        );
                    }
                    if hover.is_some_and(|pos| below.contains(pos) && spot.contains(pos)) {
                        let title = tr!(
                            "keyframe-at-frame",
                            frame = self.anim_ui.unit.show(at, fps),
                            ease = match ease {
                                Ease::Smooth => tr!("keyframe-smooth"),
                                Ease::Linear => tr!("keyframe-linear"),
                                Ease::Hold => tr!("keyframe-hold"),
                            }
                        );
                        key_tip = Some(format!(
                            "{title}\n{}\n{}",
                            tr!("drag-keyframe-help"),
                            tr!("timeline-pick-keys-help")
                        ));
                    }
                }
            }
            if row.kind == Kind::Audio {
                // The sound's clip: its name, its waveform, dragged to move.
                let Some(clip) = track.clips().first() else {
                    continue;
                };
                let begin = crate::anim::frame_index(clip.start, sequence.rate);
                let span = (clip.duration.seconds() * anim::fps(&sequence)) as f32;
                let moved = match self.audio_drag {
                    Some((dragging, from, _)) if dragging == row.track => {
                        ui.ctx().pointer_latest_pos().map_or(0, |pos| {
                            (origin + (pos.x - frames_area.left()) / step).floor() as i64 - from
                        })
                    }
                    _ => 0,
                };
                let shown_at = (begin + moved).max(0);
                // A rate change can leave a sound between frame lines.
                // Only a move on the ruler snaps it to a new whole frame.
                let start = if moved == 0 {
                    (clip.start.seconds().max(0.0) * anim::fps(&sequence)) as f32
                } else {
                    shown_at as f32
                };
                let x0 = frames_area.left() + (start - origin) * step;
                let bar = Rect::from_min_max(
                    pos2(x0, top + pad / 2.0),
                    pos2(x0 + (span * step).max(1.0), top + row.height - pad / 2.0),
                );
                let ink = if track.muted || !clip.enabled {
                    theme.text_disabled(theme.panel)
                } else {
                    theme.text
                };
                cells_painter.rect_filled(
                    bar,
                    CornerRadius::same(theme.radius(wm_ui::Radius::Sm) as u8),
                    theme.surface(2),
                );
                let wave =
                    Rect::from_min_max(pos2(bar.left(), bar.top() + row_size / 2.0), bar.max)
                        .shrink2(egui::Vec2::Y * half_pad);
                self.waveform(&cells_painter, wave, (row.track, clip), cx, ink);
                let shown_bar = bar.intersect(below);
                cells_painter.with_clip_rect(bar).text(
                    pos2(shown_bar.left() + pad, bar.top() + quarter_row),
                    Align2::LEFT_CENTER,
                    format!(
                        "{}  {}",
                        track.name,
                        tr!(
                            "volume-db",
                            value = format!(
                                "{:+.1}",
                                super::forms::AudioClipForm::decibels(anim::volume_of(clip))
                            )
                        )
                    ),
                    micro.clone(),
                    ink,
                );
                let response = ui.interact(
                    cells.intersect(below),
                    ui.scope_id().with(("timeline-audio", row.track)),
                    Sense::click_and_drag(),
                );
                if response.hovered() {
                    ui.ctx().set_cursor_icon(if response.dragged() {
                        CursorIcon::Grabbing
                    } else {
                        CursorIcon::Grab
                    });
                }
                // Measured from where the press began, not from where the
                // pointer was once it had moved far enough to drag.
                if response.drag_started()
                    && !panning
                    && let Some(pos) = ui
                        .input(|input| input.pointer.press_origin())
                        .or_else(|| response.interact_pointer_pos())
                {
                    self.audio_drag = Some((
                        row.track,
                        (origin + (pos.x - frames_area.left()) / step).floor() as i64,
                        begin,
                    ));
                    self.anim_ui.audio_track = Some(row.track);
                }
                if response.dragged() {
                    // The frame it would start on.
                    cells_painter.text(
                        bar.right_center() + Vec2::X * pad,
                        Align2::LEFT_CENTER,
                        self.anim_ui.unit.show(shown_at.max(0) as u32, fps),
                        font.clone(),
                        theme.text,
                    );
                }
                if response.drag_stopped()
                    && let Some((dragging, from, was)) = self.audio_drag.take()
                    && dragging == row.track
                {
                    let to = response.interact_pointer_pos().map_or(was, |pos| {
                        was + (origin + (pos.x - frames_area.left()) / step).floor() as i64 - from
                    });
                    if to != was {
                        audio_drop = Some((row.track, to.max(0)));
                    }
                }
                if response.secondary_clicked() || response.clicked() {
                    self.anim_ui.audio_track = Some(row.track);
                }
                if response.double_clicked() {
                    actions.push(Action::AudioSettings(row.track));
                }
                let items = self.cell_menu(cx, picture, &sequence, row);
                let registry = crate::commands::registry();
                let facts = sue_wm::Facts::of(cx);
                if let Some(picked) = wm_ui::context_menu(
                    ui,
                    &response,
                    &items,
                    &|name| registry.state(self, &facts, name),
                    theme,
                ) {
                    menu_picked = Some(picked);
                }
                continue;
            }

            // Pointer on the frames: click, drag, Shift and click, double
            // click, right click.
            let response = ui.interact(
                cells.intersect(below),
                egui::Id::unique(("timeline-cells", picture, row.track)),
                Sense::click_and_drag(),
            );
            if row.kind == Kind::Cels {
                let describe = |at: u32| {
                    let key =
                        anim::visible_keys(track, sequence.rate, at..at.saturating_add(1)).last();
                    let drawing = match key {
                        Some((_, Some(id), _)) => arena
                            .get_by_id(id)
                            .map_or_else(|_| "?".to_owned(), exposure::marked_name),
                        Some((_, None, Some(wanted))) => format!("?  {wanted}"),
                        _ => tr!("blank-cel"),
                    };
                    let time = tr!(
                        "frame-under-the-pointer",
                        value = self.anim_ui.unit.show(at, fps)
                    );
                    format!(
                        "{}  /  {time}  /  {drawing}",
                        anim::track_name(arena, track)
                    )
                };
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Canvas, true, describe(frame))
                });
                if key_tip.is_none()
                    && hovered_row == Some(index)
                    && let Some(at) = hover_frame.filter(|&at| at < length)
                    && hover.is_some_and(|pos| pos.y >= top + row.band)
                {
                    let mut tip = describe(at);
                    if anim::cel_at(track, sequence.rate, at).is_some() {
                        tip.push('\n');
                        tip.push_str(&tr!("drag-cel-copy-help"));
                    }
                    key_tip = Some(tip);
                }
            }
            if timed
                && hovered_row == Some(index)
                && let Some(at) = hover_frame.filter(|&at| at < length)
                && let Some(help) = names::Timing::at(track, at).help()
            {
                if let Some(tip) = &mut key_tip {
                    tip.push('\n');
                    tip.push_str(&help);
                } else {
                    key_tip = Some(help);
                }
            }
            let response = match key_tip {
                Some(tip) => response.on_hover_text_at_pointer(tip),
                None => response,
            };
            self.cells_keyboard(
                ui,
                &response,
                (row.track, frame, length),
                &mut actions,
                (
                    Rect::from_min_max(
                        pos2(column(frame), top),
                        pos2(column(frame + 1), top + row.height),
                    )
                    .intersect(below),
                    &cells_painter,
                ),
                theme,
            );
            if panning {
                continue;
            }
            let shift_held = ui.input(|input| input.modifiers.shift);
            let motion_id = response.id.with("motion");
            let key_at = |pos: Pos2| {
                key_spots
                    .iter()
                    .find(|(_, _, spot)| spot.contains(pos))
                    .map(|(layer, frame, _)| (*layer, *frame))
            };
            let in_key_band = |pos: Pos2| {
                row.kind == Kind::Cels && pos.y >= top + row.notes && pos.y < top + row.band
            };
            let focus_at = |pos: Pos2, frame: u32| {
                let track = row.track;
                if in_key_band(pos)
                    && let Some(layer) = target
                {
                    ui.data_mut(|data| data.insert_temp(motion_id, layer));
                    Action::GoKey { track, frame }
                } else {
                    ui.data_mut(|data| data.remove::<EntityId>(motion_id));
                    Action::Go { track, frame }
                }
            };
            // A drag starts where the button went down, not where the
            // pointer is once it has moved far enough to be a drag.
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(pos) = ui
                    .input(|input| input.pointer.press_origin())
                    .or_else(|| response.interact_pointer_pos())
            {
                let at = at_pointer(pos);
                // Shift always starts a box. A selected range moves as a
                // unit, even when the drag starts on one of its keys.
                response.request_focus();
                ui.data_mut(|data| data.remove::<EntityId>(motion_id));
                let moving = !shift_held
                    && selection
                        .as_ref()
                        .is_some_and(|selection| selection.contains(row.track, at));
                // A cel start can be dragged directly without a first
                // click. Dragging empty space still selects a range.
                let alone = selection.as_ref().is_some_and(|selection| {
                    selection.tracks == [row.track]
                        && selection.start == at
                        && selection.span() == 1
                });
                // Copying a drawing can cross other assignments. Only a
                // plain drag must stay between the neighbouring keys.
                let copy_cels = !shift_held
                    && ui.input(|input| input.modifiers.alt)
                    && row.kind == Kind::Cels
                    && pos.y >= top + row.band
                    && at < length;
                let key = if !copy_cels
                    && !shift_held
                    && (!moving || alone)
                    && row.kind == Kind::Cels
                    && pos.y >= top + row.band
                {
                    anim::editing::key_moves(&sequence, row.track, at, length)
                        .map(|range| (*range.start(), *range.end()))
                } else {
                    None
                };
                // Dragging any picked key carries the other picked marks.
                let keyframe = key_at(pos).filter(|_| !shift_held);
                if keyframe.is_none_or(|key| !self.anim_ui.picked_keys.contains(&key)) {
                    self.anim_ui.picked_keys.clear();
                }
                // A clamped or locked drag may make no edit. In that
                // case Delete must still target the source, never a
                // range or playhead left over from a previous gesture.
                if let Some((layer, frame)) = keyframe {
                    self.anim_ui.picked_keys.insert((layer, frame));
                    ui.data_mut(|data| data.insert_temp(motion_id, layer));
                    self.anim_ui.selection =
                        Some(Selection::dragged(vec![row.track], frame, frame));
                    actions.push(Action::GoKey {
                        track: row.track,
                        frame,
                    });
                } else if key.is_some() || (copy_cels && !moving) {
                    self.anim_ui.selection = Some(Selection::dragged(vec![row.track], at, at));
                    actions.push(Action::Go {
                        track: row.track,
                        frame: at,
                    });
                }
                self.anim_ui.press = Some(match keyframe {
                    Some((layer, frame)) => Press {
                        track: index,
                        frame,
                        moving: false,
                        copy_cels: false,
                        key: None,
                        keyframe: Some((layer, ui.input(|input| input.modifiers.alt))),
                    },
                    None => Press {
                        track: index,
                        frame: at,
                        moving,
                        copy_cels,
                        key,
                        keyframe: None,
                    },
                });
            }
            if response.clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                // The frames keep the keyboard after a click: the arrows
                // step on from the frame picked.
                response.request_focus();
                let at = at_pointer(pos).min(length - 1);
                let picked = key_at(pos);
                if !shift_held || picked.is_none() {
                    self.anim_ui.picked_keys.clear();
                }
                if let Some((layer, frame)) = picked {
                    self.anim_ui.picked_keys.insert((layer, frame));
                    ui.data_mut(|data| data.insert_temp(motion_id, layer));
                    self.anim_ui.selection =
                        Some(Selection::dragged(vec![row.track], frame, frame));
                    actions.push(Action::GoKey {
                        track: row.track,
                        frame,
                    });
                } else if shift_held {
                    ui.data_mut(|data| data.remove::<EntityId>(motion_id));
                    // Shift and a click picks a run of frames from the
                    // frame shown, across the tracks between.
                    let from_row = layout
                        .iter()
                        .position(|other| other.track == current_track)
                        .unwrap_or(index);
                    let tracks = layout[from_row.min(index)..=from_row.max(index)]
                        .iter()
                        .filter(|other| other.kind != Kind::Audio)
                        .map(|other| other.track)
                        .collect();
                    actions.push(Action::Select(Selection::dragged(tracks, frame, at)));
                } else {
                    // A click picks that frame alone, so a drag from it
                    // moves it; the layer picked until now is kept for a
                    // double click.
                    if !response.double_clicked() {
                        self.anim_ui.picked_before = self.layer();
                    }
                    self.anim_ui.selection = Some(Selection::dragged(vec![row.track], at, at));
                    actions.push(focus_at(pos, at));
                }
            }
            if response.double_clicked()
                && row.kind == Kind::Cels
                && let Some(pos) = response.interact_pointer_pos()
                && pos.y >= top + row.band
            {
                // A double click shows there the layer picked before its
                // first click (which picked the cel shown there).
                let layer =
                    self.anim_ui.picked_before.take().filter(|layer| {
                        anim::may_show(&cx.world.arena, &sequence, row.track, *layer)
                    });
                if let Some(layer) = layer {
                    actions.push(Action::Assign {
                        track: row.track,
                        frame: at_pointer(pos).min(length - 1),
                        cel: Some(layer),
                    });
                }
            }
            if response.secondary_clicked()
                && let Some(pos) = response.interact_pointer_pos()
            {
                self.anim_ui.picked_keys.clear();
                let at = at_pointer(pos).min(length - 1);
                let inside = selection
                    .as_ref()
                    .is_some_and(|selection| selection.contains(row.track, at));
                if !inside {
                    self.anim_ui.selection_picture = Some(picture);
                    self.anim_ui.selection = Some(Selection::dragged(vec![row.track], at, at));
                }
                actions.push(focus_at(pos, at));
            }
            let items = self.cell_menu(cx, picture, &sequence, row);
            let registry = crate::commands::registry();
            let facts = sue_wm::Facts::of(cx);
            if let Some(picked) = wm_ui::context_menu(
                ui,
                &response,
                &items,
                &|name| registry.state(self, &facts, name),
                theme,
            ) {
                menu_picked = Some(picked);
            }
        }

        // ----- A drag across the frames: a box of frames picked, or what
        // is picked moved, a line and the frame it lands on shown.
        if let Some(press) = press {
            let held = ui.input(|input| input.pointer.primary_down());
            let at = hover_frame.unwrap_or(press.frame);
            let row_now = hovered_row.unwrap_or(press.track);
            if let Some((layer, duplicate)) = press.keyframe {
                // Where the keyframe would go: a line and its frame.
                let to = at.min(length - 1);
                let x = column(to);
                cells_painter.vline(x, below.y_range(), Stroke::new(thick, theme.focus()));
                cells_painter.text(
                    pos2(x + pad / 2.0, below.top() + pad),
                    Align2::LEFT_TOP,
                    if key_preview.is_none() && to != press.frame {
                        ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
                        String::new()
                    } else if duplicate {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Copy);
                        format!("+ {}", self.anim_ui.unit.show(to, fps))
                    } else {
                        self.anim_ui.unit.show(to, fps)
                    },
                    micro.clone(),
                    theme.text,
                );
                if !held {
                    actions.push(Action::DragKeyframe {
                        layer,
                        duplicate,
                        from: press.frame,
                        to,
                    });
                    self.anim_ui.press = None;
                }
            } else if press.copy_cels {
                // Keep the grabbed frame under the pointer, even when
                // the drag started in the middle of a selected cycle.
                let target = selection.as_ref().and_then(|source| {
                    let row = layout.get(press.track)?;
                    if hovered_row != Some(press.track) || !source.contains(row.track, press.frame)
                    {
                        return None;
                    }
                    let to = hover_frame?.checked_sub(press.frame - source.start)?;
                    Some((source, to))
                });
                if let Some((source, to)) = target
                    && anim::editing::range::can_copy_cels(arena, &sequence, length, source, to)
                        .is_ok()
                {
                    ui.ctx().set_cursor_icon(CursorIcon::Copy);
                    let x = column(to);
                    let stroke = Stroke::new(thick, theme.focus());
                    for row in &layout {
                        if source.tracks.contains(&row.track) {
                            let top = rows_top + row.top - down;
                            let span = Rect::from_min_max(
                                pos2(x, top + row.band),
                                pos2(column(to + source.span()), top + row.height),
                            );
                            cells_painter.rect_stroke(
                                span,
                                CornerRadius::ZERO,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                        }
                    }
                    cells_painter.text(
                        pos2(x + pad / 2.0, below.top() + pad),
                        Align2::LEFT_TOP,
                        format!("+ {}", self.anim_ui.unit.show(to, fps)),
                        micro.clone(),
                        theme.text,
                    );
                } else {
                    ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
                }
                if !held {
                    if let Some((_, to)) = target {
                        actions.push(Action::CopyCelsTo(to));
                    }
                    self.anim_ui.press = None;
                }
            } else if let Some((low, high)) = press.key {
                // Where the cel would start: a line and its frame.
                let to = at.clamp(low, high);
                let x = column(to);
                cells_painter.vline(x, below.y_range(), Stroke::new(thick, theme.focus()));
                cells_painter.text(
                    pos2(x + pad / 2.0, below.top() + pad),
                    Align2::LEFT_TOP,
                    self.anim_ui.unit.show(to, fps),
                    micro.clone(),
                    theme.text,
                );
                if !held {
                    if let Some(row) = layout.get(press.track) {
                        actions.push(Action::MoveKey {
                            track: row.track,
                            from: press.frame,
                            to,
                        });
                    }
                    self.anim_ui.press = None;
                }
            } else if press.moving {
                if let Some(selection) = &selection {
                    let to = (i64::from(selection.start) + i64::from(at) - i64::from(press.frame))
                        .max(0) as u32;
                    let x = column(to);
                    cells_painter.vline(x, below.y_range(), Stroke::new(thick, theme.focus()));
                    cells_painter.text(
                        pos2(x + pad / 2.0, below.top() + pad),
                        Align2::LEFT_TOP,
                        self.anim_ui.unit.show(to, fps),
                        micro.clone(),
                        theme.text,
                    );
                    if !held {
                        actions.push(Action::MoveTo(to));
                        self.anim_ui.press = None;
                    }
                } else {
                    self.anim_ui.press = None;
                }
            } else {
                let (low, high) = (press.track.min(row_now), press.track.max(row_now));
                let tracks: Vec<usize> = layout[low..=high.min(layout.len() - 1)]
                    .iter()
                    .filter(|row| row.kind != Kind::Audio)
                    .map(|row| row.track)
                    .collect();
                if (at != press.frame || row_now != press.track || !held) && !tracks.is_empty() {
                    self.anim_ui.selection = Some(Selection::dragged(
                        tracks.clone(),
                        press.frame.min(length - 1),
                        at.min(length - 1),
                    ));
                }
                if !held {
                    self.anim_ui.press = None;
                    if let Some(selection) = self.anim_ui.selection.clone()
                        && selection.span() > 1
                    {
                        actions.push(Action::Select(selection));
                    }
                }
            }
        }

        // ----- Insert Frame's Preview: the frames it adds, outlined.
        if previewing && let Some((from, count)) = self.insert_preview() {
            let added = Rect::from_min_max(
                pos2(column(from), below.top()),
                pos2(column(from + count), below.bottom()),
            );
            painter.rect_filled(added, CornerRadius::ZERO, theme.fill_selected());
            painter.rect_stroke(
                added,
                CornerRadius::ZERO,
                Stroke::new(thick, theme.focus()),
                egui::StrokeKind::Inside,
            );
        }

        // ----- The frame shown: a bar down the frames in the accent, its
        // number in the head.
        let current = Rect::from_min_size(
            pos2(column(frame), half_ruler),
            vec2(step.max(half_pad), frames_area.bottom() - half_ruler),
        );
        painter.rect_filled(
            Rect::from_min_size(current.min, vec2(thick, current.height())),
            CornerRadius::ZERO,
            theme.border_active,
        );
        // Its number in whichever of the text and the panel colors reads
        // best on the head's fill.
        let ink = if wm_ui::contrast(theme.text, theme.border_active)
            >= wm_ui::contrast(theme.panel, theme.border_active)
        {
            theme.text
        } else {
            theme.panel
        };
        let number = painter.layout_no_wrap(self.anim_ui.unit.show(frame, fps), micro, ink);
        let width = current
            .width()
            .max(row_size)
            .max(number.size().x + 2.0 * half_pad);
        if let Some(head) = playhead_tab(ruler_rect, current.left(), width) {
            painter.rect_filled(
                head,
                CornerRadius::same(theme.radius(wm_ui::Radius::Xs) as u8),
                theme.border_active,
            );
            let label = Align2::CENTER_CENTER.anchor_size(head.center(), number.size());
            painter.galley(label.min, number, ink);
        }

        timeline_scrollbars(
            ui,
            &mut self.timeline_view,
            below,
            (length, shown),
            (content - ruler, area.height() - ruler),
            theme,
        );
        if let Some((track, to)) = audio_drop {
            actions.push(Action::AudioTo(track, to));
        }
        if let Some((start, to)) = drag_marker {
            self.drag_play_marker(cx, start, to);
        }
        if end_marker {
            self.end_play_marker(cx);
        }
        for action in actions {
            self.timeline_action(cx, action);
        }
        if let Some(command) = menu_picked {
            self.run(&command, cx);
        }
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;

    #[test]
    fn ticks_keep_phase_under_scrolling_cuts_and_fractional_holds() {
        let rate = Rate::FPS_60;
        let span = Span::new(2, 32, 12).unwrap();
        assert!(visible_ticks(span, rate, 5..17).eq([7, 12]));
        assert!(visible_ticks(span, rate, 17..38).eq([17, 22, 27]));
        assert!(visible_ticks(span, rate, 31..32).next().is_none());
        assert!(visible_ticks(span, rate, 0..2).next().is_none());
        let cut = Span { start: 14, ..span };
        assert!(visible_ticks(cut, rate, 12..27).eq([14, 17, 22]));
        let other = Span::new(7, 20, 24).unwrap();
        assert!(visible_ticks(other, rate, 11..19).eq([12, 15, 17]));
    }
}

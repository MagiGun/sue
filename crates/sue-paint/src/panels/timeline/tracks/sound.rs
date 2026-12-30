//! The clips on an audio track, chosen, moved, trimmed and faded right
//! where they are drawn. A drag draws the very clip it will leave.

use super::super::Action;
use super::super::audio::clip_sound;
use super::super::forms::AudioClipForm;
use super::{Kind, Row};
use crate::anim::audio::clips::{self, Op, Place};
use crate::anim::audio::mix::Strip;
use crate::anim::{self, AUDIO};
use crate::canvas::marks;
use crate::studio::SuePaint;
use egui::{Align2, CursorIcon, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2};
use std::borrow::Cow;
use sue_core::{EntityId, Time};
use sue_model::{Clip, Sequence};
use sue_wm::ui::{Density, Space, TextRole};
use sue_wm::{AppletContext, Theme, ui as wm_ui};

/// How much of its color a clip's body keeps: what lies under it shows.
const SEE_THROUGH: f32 = 0.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    Body,
    Start,
    End,
    FadeIn,
    FadeOut,
}

impl Grip {
    fn cursor(self, held: bool) -> CursorIcon {
        match self {
            Self::Body if held => CursorIcon::Grabbing,
            Self::Body => CursorIcon::Grab,
            _ => CursorIcon::ResizeHorizontal,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    place: Place,
    grip: Grip,
    from: Pos2,
    /// The picture's revision, so another edit ends the drag.
    revision: u64,
    op: Option<Op>,
}

/// The audio clip that is chosen, and the drag that changes it.
#[derive(Default)]
pub(crate) struct Clips {
    chosen: Option<(EntityId, Place)>,
    drag: Option<Drag>,
}

impl Clips {
    pub(crate) fn choose(&mut self, picture: EntityId, place: Option<Place>) {
        self.chosen = place.map(|place| (picture, place));
        self.drag = None;
    }

    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// The chosen clip, as long as it is still there.
    pub(crate) fn chosen<'a>(
        &self,
        picture: EntityId,
        sequence: &'a Sequence,
    ) -> Option<(Place, &'a Clip)> {
        let (_, place) = self.chosen.filter(|(owner, _)| *owner == picture)?;
        let track = sequence.tracks.get(place.0)?;
        let clip = track.clip(place.1).filter(|_| track.kind == AUDIO)?;
        Some((place, clip))
    }
}

/// Where the frames area shows time.
pub(super) struct Grid<'a> {
    pub picture: EntityId,
    pub sequence: &'a Sequence,
    pub rows: &'a [Row],
    /// The top of the first row on screen.
    pub top: f32,
    pub below: Rect,
    pub origin: f32,
    pub step: f32,
    /// Nothing can be taken hold of now.
    pub inert: bool,
}

/// A clip as it is drawn now.
struct Bar<'a> {
    clip: Cow<'a, Clip>,
    rect: Rect,
}

impl Grid<'_> {
    fn x(&self, time: Time) -> f32 {
        let frames = time.seconds() * self.sequence.rate.as_f64();
        self.below.left() + (frames as f32 - self.origin) * self.step
    }

    fn seconds(&self, width: f32) -> f64 {
        f64::from(width / self.step) / self.sequence.rate.as_f64()
    }

    /// `time` moved over whole frames. It lands on a frame line even
    /// when it was between two, but a drag back to its place undoes it.
    fn moved(&self, time: Time, frames: i64) -> Time {
        let rate = self.sequence.rate;
        if frames == 0 {
            return time;
        }
        Time::from_frames(anim::frame_index(time, rate).saturating_add(frames), rate)
    }

    /// The unlocked audio track drawn at `y`.
    fn track_at(&self, y: f32) -> Option<usize> {
        self.rows
            .iter()
            .filter(|row| row.kind == Kind::Audio && !self.sequence.tracks[row.track].locked)
            .find(|row| (self.top + row.top..self.top + row.top + row.height).contains(&y))
            .map(|row| row.track)
    }

    /// What dragging `clip` from `drag.from` to `to` asks for.
    fn asked(&self, drag: &Drag, clip: &Clip, to: Pos2) -> Op {
        let frames = ((to.x - drag.from.x) / self.step).round() as i64;
        // A drag leaves a frame to take hold of. Exact cuts can go below.
        let one = Time::from_frames(1, self.sequence.rate).min(clip.duration);
        let [rise, fall] = anim::audio::fades(clip);
        let span = clip.duration.seconds();
        let along = self.seconds(to.x - drag.from.x);
        // Hundredths of a second, and the two never cross.
        let fade = |from: f64, by: f64, other: f64| {
            let length = ((from.min(span) + by) * 100.0).round() / 100.0;
            length.clamp(0.0, (span - other).max(0.0))
        };
        match drag.grip {
            Grip::Body => Op::Move {
                track: self.track_at(to.y).unwrap_or(drag.place.0),
                start: self.moved(clip.start, frames),
            },
            Grip::Start => Op::Start(self.moved(clip.start, frames).min(clip.end() - one)),
            Grip::End => Op::End(self.moved(clip.end(), frames).max(clip.start + one)),
            Grip::FadeIn => Op::Fades([fade(rise, along, fall), fall]),
            Grip::FadeOut => Op::Fades([rise, fade(fall, -along, rise)]),
        }
    }

    /// The handles of the fades, a little inside the clip so that its
    /// ends stay free to trim. None on a clip too narrow for them.
    fn fade_handles(&self, bar: &Bar<'_>, top: f32, reach: f32) -> Option<[Pos2; 2]> {
        let rect = bar.rect;
        if rect.width() < reach * 5.0 {
            return None;
        }
        let [rise, fall] = anim::audio::fades(&bar.clip)
            .map(|s| (s * self.sequence.rate.as_f64()) as f32 * self.step);
        let inside = rect.left() + reach..=rect.right() - reach;
        let at = |x: f32| pos2(x.clamp(*inside.start(), *inside.end()), top);
        Some([at(rect.left() + rise), at(rect.right() - fall)])
    }

    /// The clip under `pos` and the part of it: the chosen one before
    /// the others, then the one drawn on top.
    fn hit(
        &self,
        bars: &[Bar<'_>],
        chosen: Option<u64>,
        (pos, top, reach): (Pos2, f32, f32),
    ) -> Option<(u64, Grip)> {
        bars.iter().rev().find_map(|bar| {
            let rect = bar.rect;
            let edge = reach.min(rect.width() / 3.0);
            // A press just outside an end still takes that end.
            if !rect.expand2(Vec2::X * edge / 2.0).contains(pos) {
                return None;
            }
            let id = bar.clip.id;
            let ends = [
                (Grip::Start, (pos.x - rect.left()).abs()),
                (Grip::End, (pos.x - rect.right()).abs()),
            ]
            .into_iter()
            .filter(|(_, away)| *away <= edge);
            let handles = (chosen == Some(id))
                .then(|| self.fade_handles(bar, top, reach))
                .flatten()
                .into_iter()
                .flat_map(|at| [(Grip::FadeIn, at[0]), (Grip::FadeOut, at[1])])
                .map(|(grip, at)| (grip, at.distance(pos)))
                .filter(|(_, away)| *away <= reach);
            let grip = ends
                .chain(handles)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(Grip::Body, |(grip, _)| grip);
            (grip != Grip::Body || rect.contains(pos)).then_some((id, grip))
        })
    }
}

impl SuePaint {
    /// The clip Split Clip and Delete Audio Clip work on.
    pub(crate) fn chosen_sound<'a>(&self, sequence: &'a Sequence) -> Option<(Place, &'a Clip)> {
        self.anim_ui.clips.chosen(self.picture()?, sequence)
    }

    /// Ends the drag when Escape, another edit or a lost pointer says so.
    pub(super) fn settle_sound_drag(&mut self, ui: &Ui, grid: &Grid<'_>, revision: u64) {
        let (held, escape) = ui.input(|input| {
            let pointer = &input.pointer;
            (
                pointer.primary_down() || pointer.primary_released(),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let there = |drag: &Drag| {
            let track = grid.sequence.tracks.get(drag.place.0);
            track.is_some_and(|track| track.clip(drag.place.1).is_some())
        };
        if escape || !held || grid.inert {
            self.anim_ui.clips.drag = None;
        }
        self.anim_ui
            .clips
            .drag
            .take_if(|drag| drag.revision != revision || !there(drag));
    }

    /// One audio track: its clips, and what the pointer does to them.
    /// Returns the command picked in its menu.
    pub(super) fn sound_row(
        &mut self,
        ui: &Ui,
        grid: &Grid<'_>,
        (row, cells): (Row, Rect),
        actions: &mut Vec<Action>,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Option<String> {
        let density = Density::of(ui);
        let reach = marks::grab_reach(density) / 1.5;
        let pad = theme.space(Space::P8);
        let half_row = density.row() / 2.0;
        let track = &grid.sequence.tracks[row.track];
        let arena = &cx.world.arena;
        let picture = grid.picture;
        let area = Rect::from_min_max(
            pos2(cells.left(), cells.top() + pad / 2.0),
            pos2(cells.right(), cells.bottom() - pad / 2.0),
        );
        let wave_top = area.top() + half_row;
        let response = ui.interact(
            cells.intersect(grid.below),
            egui::Id::unique(("timeline-sounds", picture, row.track)),
            Sense::click_and_drag(),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &track.name));

        // Follow the pointer first, so what is drawn is where it is now.
        if let Some(mut drag) = self
            .anim_ui
            .clips
            .drag
            .filter(|drag| drag.place.0 == row.track)
            && let Some(clip) = track.clip(drag.place.1)
            && let Some((pcm, _)) = clip_sound(arena, clip.source)
        {
            if let Some(pos) = response.interact_pointer_pos() {
                let op = grid.asked(&drag, clip, pos);
                let moves = matches!(op, Op::Move { track, .. } if track != row.track);
                let changes = moves || clips::shaped(clip, pcm, op) != *clip;
                drag.op = changes.then_some(op);
            }
            self.anim_ui.clips.drag = Some(drag);
        }

        let bars = self.sound_bars(grid, row.track, area, cx);
        let chosen = self
            .chosen_sound(grid.sequence)
            .map(|(place, _)| place)
            .filter(|place| place.0 == row.track)
            .map(|place| place.1);
        let hit = |pos: Pos2| grid.hit(&bars, chosen, (pos, wave_top, reach));
        let held = self.anim_ui.clips.drag;
        if let Some(drag) = held.filter(|_| response.dragged()) {
            ui.ctx().set_cursor_icon(drag.grip.cursor(true));
        } else if !grid.inert
            && response.hovered()
            && let Some((_, grip)) = response.hover_pos().and_then(hit)
        {
            let grip = if track.locked { Grip::Body } else { grip };
            ui.ctx().set_cursor_icon(grip.cursor(false));
        }
        let origin = ui.input(|input| input.pointer.press_origin());
        if response.drag_started_by(egui::PointerButton::Primary) && !grid.inert {
            response.request_focus();
            self.anim_ui.audio_track = Some(row.track);
            let from = origin.or_else(|| response.interact_pointer_pos());
            let taken = from.and_then(|from| Some((from, hit(from)?)));
            let place = taken.map(|(_, (id, _))| (row.track, id));
            self.anim_ui.clips.choose(picture, place);
            if let Some((from, (id, grip))) = taken.filter(|_| !track.locked)
                && let Ok(entity) = arena.get_by_id(picture)
            {
                self.anim_ui.clips.drag = Some(Drag {
                    place: (row.track, id),
                    grip,
                    from,
                    revision: entity.revision(),
                    op: None,
                });
            }
        }
        let here = response
            .interact_pointer_pos()
            .or_else(|| ui.input(|input| input.pointer.interact_pos()));
        if (response.clicked() || response.secondary_clicked())
            && let Some(pos) = here
        {
            response.request_focus();
            self.anim_ui.audio_track = Some(row.track);
            if self.mixer_strip(arena).is_some() {
                self.pick_strip(arena, Strip::Track(row.track));
            }
            let mut place = hit(pos).map(|(id, _)| id);
            // Another click reaches a clip that lies under the chosen one.
            if response.clicked() && !response.double_clicked() && place == chosen {
                let under = bars.iter().rev().filter(|bar| bar.rect.contains(pos));
                let other = under.map(|bar| bar.clip.id).find(|id| Some(*id) != chosen);
                place = other.or(place);
            }
            let place = place.map(|id| (row.track, id));
            self.anim_ui.clips.choose(picture, place);
            if response.double_clicked() && place.is_some() {
                actions.push(Action::AudioSettings(row.track));
            }
        }

        let painter = ui.painter().with_clip_rect(cells.intersect(grid.below));
        for (index, bar) in bars.iter().enumerate() {
            let id = bar.clip.id;
            let grip = held.filter(|drag| drag.place.1 == id && drag.op.is_some());
            let picked = chosen == Some(id) || grip.is_some();
            let ink = if track.muted || !bar.clip.enabled {
                theme.text_disabled(theme.panel)
            } else {
                theme.text
            };
            self.sound_bar(&painter, bar, wave_top, (picked, ink), cx, theme);
            let label = match grip.and_then(|drag| self.sound_amount(grid, drag, &bar.clip)) {
                Some(amount) => amount,
                None => {
                    let volume = AudioClipForm::decibels(anim::volume_of(&bar.clip));
                    let volume = tr!("volume-db", value = format!("{volume:+.1}"));
                    format!("{}  {volume}", track.name)
                }
            };
            // A name ends where a clip on top of it begins.
            let mut shown = bar.rect.intersect(grid.below);
            for other in &bars[index + 1..] {
                if other.rect.right() > shown.left() {
                    shown.max.x = shown.max.x.min(other.rect.left());
                }
            }
            // Clear of the handle of the fade in.
            painter.with_clip_rect(shown).text(
                pos2(shown.left() + pad * 2.0, area.top() + half_row / 2.0),
                Align2::LEFT_CENTER,
                label,
                theme.text_font(TextRole::Caption),
                ink,
            );
            if picked && !track.locked && !grid.inert {
                let lit = |side| held.is_some_and(|drag| drag.place.1 == id && drag.grip == side);
                if let Some([rise, fall]) = grid.fade_handles(bar, wave_top, reach) {
                    marks::handle(&painter, rise, lit(Grip::FadeIn), theme);
                    marks::handle(&painter, fall, lit(Grip::FadeOut), theme);
                }
            }
        }
        if response.has_focus() && wm_ui::focus_visible(ui.ctx()) {
            let round = theme.radius(wm_ui::Radius::Xs);
            wm_ui::paint_focus_ring(&painter, cells.shrink(1.0), round, 1.0, theme);
        }

        // The edit follows this frame, which still shows the drag's end.
        if response.drag_stopped()
            && let Some(drag) = self
                .anim_ui
                .clips
                .drag
                .take_if(|drag| drag.place.0 == row.track)
            && let Some(op) = drag.op
        {
            actions.push(Action::Sound(drag.place, op));
        }

        let items = self.cell_menu(cx, picture, grid.sequence, row);
        let registry = crate::commands::registry();
        let facts = sue_wm::Facts::of(cx);
        wm_ui::context_menu(
            ui,
            &response,
            &items,
            &|name| registry.state(self, &facts, name),
            theme,
        )
    }

    /// The clips `track` shows now, the chosen one last and on top.
    fn sound_bars<'a>(
        &self,
        grid: &Grid<'a>,
        track: usize,
        area: Rect,
        cx: &AppletContext<'_>,
    ) -> Vec<Bar<'a>> {
        let held = self
            .anim_ui
            .clips
            .drag
            .and_then(|drag| Some((drag.place, drag.op?)));
        let shaped = held.and_then(|(place, op)| {
            let clip = grid.sequence.tracks[place.0].clip(place.1)?;
            let (pcm, _) = clip_sound(&cx.world.arena, clip.source)?;
            let to = match op {
                Op::Move { track, .. } => track,
                _ => place.0,
            };
            Some((place, to, clips::shaped(clip, pcm, op)))
        });
        let top = self.chosen_sound(grid.sequence).map(|(place, _)| place);
        let still = |clip: &&Clip| {
            let place = (track, clip.id);
            Some(place) != top && shaped.as_ref().is_none_or(|(held, ..)| *held != place)
        };
        let mut clips: Vec<Cow<'a, Clip>> = grid.sequence.tracks[track]
            .clips()
            .iter()
            .filter(still)
            .map(Cow::Borrowed)
            .collect();
        match shaped {
            Some((_, to, clip)) => clips.extend((to == track).then_some(Cow::Owned(clip))),
            None => clips.extend(
                top.filter(|place| place.0 == track)
                    .and_then(|place| grid.sequence.tracks[track].clip(place.1))
                    .map(Cow::Borrowed),
            ),
        }
        clips
            .into_iter()
            .map(|clip| {
                let left = grid.x(clip.start);
                let right = grid.x(clip.end()).max(left + 1.0);
                Bar {
                    rect: Rect::from_x_y_ranges(left..=right, area.y_range()),
                    clip,
                }
            })
            .collect()
    }

    /// The clip's body, waveform and fades. A body lets what is under it
    /// through, so two clips that overlap show both sounds.
    fn sound_bar(
        &mut self,
        painter: &egui::Painter,
        bar: &Bar<'_>,
        wave_top: f32,
        (picked, ink): (bool, egui::Color32),
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) {
        let rect = bar.rect;
        if !painter.clip_rect().intersects(rect) {
            return;
        }
        let round = theme.radius(wm_ui::Radius::Sm);
        let line = theme.hairline();
        let edge = if picked { theme.focus_stroke() } else { line };
        let body = theme.surface(2).gamma_multiply(SEE_THROUGH);
        painter.rect(rect, round, body, edge, egui::StrokeKind::Inside);
        let half_pad = theme.space(Space::P2);
        let wave = Rect::from_min_max(pos2(rect.left(), wave_top), rect.max);
        self.waveform(
            painter,
            wave.shrink2(Vec2::Y * half_pad),
            &bar.clip,
            cx,
            ink,
        );
        let [rise, fall] = anim::audio::fades(&bar.clip)
            .map(|s| (s / bar.clip.duration.seconds()).min(1.0) as f32 * rect.width());
        let ramp = Stroke::new(line.width, theme.focus());
        if rise > 0.0 {
            let top = pos2(rect.left() + rise, wave.top());
            painter.line_segment([wave.left_bottom(), top], ramp);
        }
        if fall > 0.0 {
            let top = pos2(rect.right() - fall, wave.top());
            painter.line_segment([top, wave.right_bottom()], ramp);
        }
    }

    /// What a drag has changed so far, in place of the clip's name.
    fn sound_amount(&self, grid: &Grid<'_>, drag: Drag, clip: &Clip) -> Option<String> {
        let fps = grid.sequence.rate.as_f64().round().max(1.0) as u32;
        let frame = |time: Time| {
            let index = anim::frame_index(time, grid.sequence.rate).max(0);
            self.anim_ui.unit.show(index as u32, fps)
        };
        let [rise, fall] = anim::audio::fades(clip);
        let seconds = |name: String, length: f64| format!("{name}  {length:.2} s");
        Some(match drag.op? {
            Op::Move { .. } | Op::Start(_) => frame(clip.start),
            Op::End(_) => frame(clip.end() - Time::from_frames(1, grid.sequence.rate)),
            Op::Fades(_) if drag.grip == Grip::FadeIn => seconds(tr!("fade-in"), rise),
            Op::Fades(_) => seconds(tr!("fade-out"), fall),
            Op::Split(_) | Op::Delete => return None,
        })
    }
}

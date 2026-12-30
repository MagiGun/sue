//! The Audio Mixer palette: a strip for each audio track, for Dialogue,
//! Music and Effects, and for Master at the right.
//!
//! A fader and a dial are heard while they are held and kept as one undo
//! step when they are let go. The strip picked last is the one the
//! timeline's key commands and its graph editor work on, until a layer is
//! picked. A strip's effects are in a small popup of their own.

use egui::{Align2, CornerRadius, Rect, Sense, Ui, pos2, vec2};
use sue_core::{Arena, EntityId, Time};
use sue_model::{Sequence, SequenceEdit};
use sue_wm::ui::{self as wm_ui, Density, Space, TextRole};
use sue_wm::{AppletContext, Theme};

use super::icon;
use crate::anim;
use crate::anim::audio::Mixer;
use crate::anim::audio::effects::{self, Effects};
use crate::anim::audio::mix::{self, Group, LEVEL, LOUDEST, PAN, SILENT, Strip};
use crate::anim::motion;
use crate::studio::SuePaint;

mod popup;
#[cfg(test)]
mod tests;

/// How fast a meter falls, in decibels a second.
const FALL: f64 = 26.0;
/// The longest stretch measured at once: longer, the playhead jumped.
const STRETCH: u64 = 9_600;

/// What a strip's meter shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Meter {
    level: [f32; 2],
    /// The mix went over full scale since playback started.
    over: bool,
}

/// What was current when a strip was picked: the row of the layer on the
/// timeline, so another drawing of the same row changes nothing, or the
/// layer itself.
#[derive(Clone, Copy, PartialEq)]
enum Beside {
    Row(usize),
    Layer(Option<EntityId>),
}

/// The palette's own state. Nothing of it is saved.
#[derive(Default)]
pub(crate) struct MixerUi {
    /// The strip picked last and the picture it is in. Picking a layer
    /// lets go of it.
    picked: Option<(EntityId, Strip, Beside)>,
    meters: Vec<(Strip, Meter)>,
    /// The mix sample the meters were read up to.
    read: Option<u64>,
    /// The control that is held.
    holds: Option<egui::Id>,
    /// The strip whose effects are shown.
    effects: Option<Strip>,
}

impl super::AnimUi {
    /// The Audio Mixer closes: nothing of it is held or picked any more.
    pub(crate) fn close_mixer(&mut self) {
        self.mixer.let_go();
        self.mixer.effects = None;
        self.sound.held = None;
    }
}

impl MixerUi {
    /// The next key commands are for the layer again.
    pub(crate) fn let_go(&mut self) {
        self.picked = None;
    }

    fn meter(&self, strip: Strip) -> Meter {
        self.meters
            .iter()
            .find(|(known, _)| *known == strip)
            .map_or_else(Meter::default, |(_, meter)| *meter)
    }
}

/// What a group is called.
pub(super) fn group_name(group: Group) -> String {
    match group {
        Group::Dialogue => tr!("mixer-dialogue"),
        Group::Music => tr!("mixer-music"),
        Group::Effects => tr!("mixer-effects"),
    }
}

pub(super) fn strip_name(sequence: &Sequence, strip: Strip) -> String {
    match strip {
        Strip::Track(track) => sequence.tracks[track].name.clone(),
        Strip::Group(group) => group_name(group),
        Strip::Master => tr!("mixer-master"),
    }
}

/// Where a pan points, as short as it goes.
fn pan_text(pan: f64) -> String {
    let side = (pan.abs() * 100.0).round();
    if side == 0.0 {
        tr!("mixer-center")
    } else if pan < 0.0 {
        tr!("mixer-left", value = side)
    } else {
        tr!("mixer-right", value = side)
    }
}

/// How high a level stands on a fader or a meter, from 0 to 1.
fn height_of(level: f64) -> f32 {
    ((level - SILENT) / (LOUDEST - SILENT)).clamp(0.0, 1.0) as f32
}

fn decibels(peak: f32) -> f64 {
    f64::from(peak.max(1e-6)).log10() * 20.0
}

/// How the parts of a strip stand over each other.
struct Layout {
    width: f32,
    line: f32,
    dial: f32,
    control: f32,
    gap: f32,
}

impl Layout {
    fn new(density: Density, theme: &Theme) -> Self {
        let control = density.control_height();
        let gap = theme.space(Space::P4);
        let width = control + 60.0;
        Self {
            width,
            line: theme.text_font(TextRole::Caption).size * 1.5,
            dial: (control * 1.6).min(width - gap * 2.0 - control),
            control,
            gap,
        }
    }

    /// Everything but the fader.
    fn fixed(&self) -> f32 {
        self.line * 2.0 + self.dial + self.control * 4.0 + self.gap * 9.0
    }

    fn least(&self) -> f32 {
        self.fixed() + self.control * 4.0
    }
}

/// What a strip asked for.
enum Ask {
    Pick(Strip),
    /// Held at a value by this control, not let go yet.
    Hold(egui::Id, Strip, &'static str, f64),
    Set(Strip, &'static str, f64),
    Mute(Strip, bool),
    Solo(Strip, bool),
    /// Show its effects, or put them away.
    Effects(Strip, bool),
    Send(usize, Option<Group>),
    /// Key the strip at the frame shown, or take its key there away.
    Key(Strip, bool),
}

impl SuePaint {
    /// The mixer strip that keys and the graph editor work on now.
    pub(crate) fn mixer_strip(&self, arena: &Arena) -> Option<Strip> {
        let (picture, strip, beside) = self.anim_ui.mixer.picked?;
        let sequence = anim::timeline(arena, picture)?;
        if self.picture() != Some(picture) || self.beside(arena, sequence) != beside {
            return None;
        }
        match strip {
            Strip::Track(track) => sequence
                .tracks
                .get(track)
                .is_some_and(|track| track.kind == anim::AUDIO)
                .then_some(strip),
            _ => Some(strip),
        }
    }

    fn beside(&self, arena: &Arena, sequence: &Sequence) -> Beside {
        let layer = self.layer();
        layer
            .and_then(|layer| anim::track_for_layer(arena, sequence, layer))
            .map_or(Beside::Layer(layer), Beside::Row)
    }

    /// Makes `strip` the one that keys work on.
    pub(crate) fn pick_strip(&mut self, arena: &Arena, strip: Strip) {
        self.anim_ui.mixer.picked = self
            .picture()
            .and_then(|picture| Some((picture, anim::timeline(arena, picture)?)))
            .map(|(picture, sequence)| (picture, strip, self.beside(arena, sequence)));
        if let Strip::Track(track) = strip {
            self.anim_ui.audio_track = Some(track);
        }
    }

    /// Shows the Audio Mixer with the strip of the audio track picked on
    /// the timeline.
    pub(crate) fn open_mixer(&mut self, cx: &mut AppletContext<'_>) {
        let Some((_, sequence, _)) = self.current_timeline(&cx.world.arena) else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        if let Some(track) = self
            .anim_ui
            .audio_track
            .filter(|track| anim::audio_tracks(sequence).contains(track))
        {
            self.pick_strip(&cx.world.arena, Strip::Track(track));
        }
        let mixer = crate::dock::Palette::Mixer;
        if self.bare {
            // Simple Mode has the timeline on a sheet and no palettes.
            self.sheet = Some(crate::phone::Sheet::Desktop(mixer));
        } else {
            self.show_palette(mixer);
        }
    }

    /// Keys the strip picked in the mixer at the frame shown.
    pub(crate) fn key_strip_here(&mut self, cx: &mut AppletContext<'_>, strip: Strip) {
        let arena = &cx.world.arena;
        let (_, time) = self.frame_time(arena);
        let edit = self
            .current_timeline(arena)
            .filter(|(_, sequence, _)| !strip.locked(sequence))
            .and_then(|(picture, sequence, _)| {
                strip.key_here(arena, picture, sequence, time, self.creation_ease(arena))
            });
        match edit {
            Some(edit) => {
                Self::apply(cx, edit);
            }
            None => cx.fail(tr!("timeline-locked-rows")),
        }
    }

    /// The palette under its header.
    pub(crate) fn mixer_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let touch = sue_wm::widgets::is_touch(ui.ctx());
        let density = if touch {
            Density::Touch
        } else {
            Density::of(ui)
        };
        density.scope(ui, |ui| self.mixer_strips(ui, body, density, cx, theme));
    }

    fn mixer_strips(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        density: Density,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let arena = &cx.world.arena;
        let Some((_, sequence, _)) = self
            .current_timeline(arena)
            .filter(|(_, sequence, _)| mix::has_tracks(sequence))
        else {
            self.anim_ui.mixer.meters.clear();
            let galley = ui.painter().layout(
                tr!("mixer-empty"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
                (body.width() - theme.space(Space::P16) * 2.0).max(1.0),
            );
            let at = Align2::CENTER_CENTER.anchor_size(body.center(), galley.size());
            ui.painter().galley(at.min, galley, theme.text_muted());
            return;
        };
        self.anim_ui
            .mixer
            .read_meters(ui, &self.anim_ui.sound, cx.transport, sequence);
        let (_, time) = self.frame_time(arena);
        let layout = Layout::new(density, theme);
        let picked = self.mixer_strip(arena);
        let held = self.anim_ui.sound.held;
        let mixer = &self.anim_ui.mixer;
        let holds = mixer.holds.filter(|_| held.is_some());
        let mut asks = Vec::new();
        let mut strip_at = |ui: &mut Ui, rect: Rect, strip: Strip| {
            let shown = Shown {
                strip,
                sequence,
                arena,
                time,
                picked: picked == Some(strip),
                held,
                holds,
                meter: mixer.meter(strip),
                effects: mixer.effects == Some(strip),
            };
            shown.draw(ui, rect, &layout, &mut asks, theme);
        };

        // Master stays in sight at the right while the others scroll.
        let pad = theme.space(Space::P4);
        let bar = theme.space(Space::P12);
        let inner = body.shrink(pad);
        let tall = (inner.height() - bar).max(layout.least());
        let mut host = crate::panels::child(ui, inner, "audio-mixer");
        egui::ScrollArea::vertical()
            .id_salt("audio-mixer-tall")
            .auto_shrink([false, false])
            .show(&mut host, |ui| {
                let (_, area) = ui.allocate_space(vec2(inner.width(), tall));
                let master = Rect::from_min_max(
                    pos2((area.right() - layout.width).max(area.left()), area.top()),
                    area.max,
                );
                let rest = Rect::from_min_max(
                    area.min,
                    pos2(master.left() - pad * 2.0, area.bottom() + bar),
                );
                strip_at(ui, master, Strip::Master);
                if rest.width() < 1.0 {
                    return;
                }
                ui.painter()
                    .vline(master.left() - pad, master.y_range(), theme.hairline());
                let strips: Vec<Strip> = Strip::all(sequence)
                    .into_iter()
                    .filter(|strip| *strip != Strip::Master)
                    .collect();
                let mut row = crate::panels::child(ui, rest, "audio-mixer-row");
                egui::ScrollArea::horizontal()
                    .id_salt("audio-mixer-wide")
                    .auto_shrink([false, false])
                    .show(&mut row, |ui| {
                        let step = layout.width + pad * 2.0;
                        let (_, room) =
                            ui.allocate_space(vec2(step * strips.len() as f32, area.height()));
                        for (index, strip) in strips.into_iter().enumerate() {
                            let rect = Rect::from_min_size(
                                pos2(room.left() + step * index as f32, room.top()),
                                vec2(layout.width, room.height()),
                            );
                            if strip == Strip::Group(Group::Dialogue) {
                                ui.painter().vline(
                                    rect.left() - pad,
                                    rect.y_range(),
                                    theme.hairline(),
                                );
                            }
                            if ui.is_rect_visible(rect) {
                                strip_at(ui, rect, strip);
                            }
                        }
                    });
            });
        // Nothing holds it any more: the control went away under the pointer.
        if held.is_some()
            && !asks
                .iter()
                .any(|ask| matches!(ask, Ask::Hold(..) | Ask::Set(..)))
        {
            self.anim_ui.sound.held = None;
        }
        for ask in asks {
            self.mixer_ask(cx, ask);
        }
    }

    fn mixer_ask(&mut self, cx: &mut AppletContext<'_>, ask: Ask) {
        let arena = &cx.world.arena;
        let Some((picture, sequence, _)) = self.current_timeline(arena) else {
            return;
        };
        let (_, time) = self.frame_time(arena);
        let mut after = sequence.clone();
        let label = match ask {
            Ask::Pick(strip) => {
                self.pick_strip(arena, strip);
                return;
            }
            Ask::Hold(id, strip, channel, value) => {
                self.anim_ui.sound.held = Some((strip, channel, value));
                self.anim_ui.mixer.holds = Some(id);
                self.pick_strip(arena, strip);
                return;
            }
            Ask::Effects(strip, open) => {
                self.anim_ui.mixer.effects = open.then_some(strip);
                if open {
                    self.pick_strip(arena, strip);
                }
                return;
            }
            Ask::Set(strip, name, value) if effects::ALL.contains(&name) => {
                self.anim_ui.sound.held = None;
                self.pick_strip(arena, strip);
                strip.set_effect(&mut after, name, value);
                tr!("mixer-change-effect", name = popup::name(name))
            }
            Ask::Set(strip, channel, value) => {
                self.anim_ui.sound.held = None;
                self.pick_strip(arena, strip);
                let [level, pan] = strip.values(arena, sequence, time);
                if value == if channel == PAN { pan } else { level } {
                    return;
                }
                let edit = strip.set(
                    arena,
                    picture,
                    sequence,
                    channel,
                    value,
                    time,
                    self.creation_ease(arena),
                );
                if let Some(edit) = edit {
                    Self::apply(cx, edit);
                }
                return;
            }
            Ask::Key(strip, true) => {
                self.pick_strip(arena, strip);
                self.key_strip_here(cx, strip);
                return;
            }
            Ask::Key(strip, false) => {
                self.pick_strip(arena, strip);
                self.delete_key_here(cx);
                return;
            }
            Ask::Mute(strip, on) => {
                strip.set_muted(&mut after, on);
                match (strip, on) {
                    (Strip::Track(_), true) => tr!("mute-audio"),
                    (Strip::Track(_), false) => tr!("unmute-audio"),
                    (_, true) => tr!("mixer-mute", name = strip_name(sequence, strip)),
                    (_, false) => tr!("mixer-unmute", name = strip_name(sequence, strip)),
                }
            }
            Ask::Solo(strip, on) => {
                strip.set_solo(&mut after, on);
                tr!("mixer-solo", name = strip_name(sequence, strip))
            }
            Ask::Send(track, group) => {
                mix::set_group(&mut after, track, group);
                tr!("mixer-send")
            }
        };
        if let Some(edit) = SequenceEdit::between(picture, label, sequence, &after) {
            Self::apply(cx, edit);
        }
    }
}

impl MixerUi {
    /// Reads how loud each strip was since the last pass from the mix that
    /// plays. The meters fall back to nothing when it stops.
    fn read_meters(
        &mut self,
        ui: &Ui,
        sound: &super::preview_audio::Preview,
        transport: &sue_wm::Transport,
        sequence: &Sequence,
    ) {
        let strips = Strip::all(sequence);
        self.meters.retain(|(strip, _)| strips.contains(strip));
        let Some((mix, now)) = sound.playing(transport) else {
            self.read = None;
            let fall = 10_f64.powf(-FALL * f64::from(ui.input(|input| input.stable_dt)) / 20.0);
            let mut moving = false;
            for (_, meter) in &mut self.meters {
                for level in &mut meter.level {
                    *level *= fall as f32;
                    moving |= decibels(*level) > SILENT;
                }
            }
            if moving {
                ui.ctx().request_repaint();
            }
            return;
        };
        self.measure(&mix, now, strips);
        ui.ctx().request_repaint();
    }

    /// Moves the meters on to sample `now` of `mix`.
    fn measure(&mut self, mix: &Mixer, now: u64, strips: Vec<Strip>) {
        let from = match self.read {
            Some(read) if (read..=read + STRETCH).contains(&now) => read,
            // Playback starts, or went back to its first frame.
            Some(_) => now,
            None => {
                self.meters.clear();
                now
            }
        };
        self.read = Some(now);
        let passed = (now - from) as f64 / f64::from(anim::MIX_RATE);
        let fall = 10_f64.powf(-FALL * passed / 20.0) as f32;
        let peaks = mix.peaks(from..now);
        for strip in strips {
            let mut meter = self.meter(strip);
            let peak = peaks.of(strip);
            for (level, peak) in meter.level.iter_mut().zip(peak) {
                *level = (*level * fall).max(peak);
            }
            meter.over |= strip == Strip::Master && peak.iter().any(|peak| *peak > 1.0);
            match self.meters.iter_mut().find(|(known, _)| *known == strip) {
                Some((_, known)) => *known = meter,
                None => self.meters.push((strip, meter)),
            }
        }
    }
}

/// One strip as it is drawn.
struct Shown<'a> {
    strip: Strip,
    sequence: &'a Sequence,
    arena: &'a Arena,
    time: Time,
    picked: bool,
    held: Option<super::preview_audio::Held>,
    /// The control that holds it.
    holds: Option<egui::Id>,
    meter: Meter,
    /// Its effects are shown.
    effects: bool,
}

impl Shown<'_> {
    fn salt(&self, part: &'static str) -> (&'static str, Strip) {
        (part, self.strip)
    }

    /// The value of a control: held, or as it is kept.
    fn value(&self, channel: &str, kept: f64) -> f64 {
        self.held
            .filter(|(strip, held, _)| *strip == self.strip && *held == channel)
            .map_or(kept, |(_, _, value)| value)
    }

    /// What a control asks for after it was shown.
    fn ask(
        &self,
        response: &egui::Response,
        channel: &'static str,
        value: f64,
        asks: &mut Vec<Ask>,
    ) {
        let holds = self.holds == Some(response.id);
        let down = response.is_pointer_button_down_on() || response.dragged();
        if down && (response.changed() || holds) {
            asks.push(Ask::Hold(response.id, self.strip, channel, value));
        } else if response.changed() || holds {
            asks.push(Ask::Set(self.strip, channel, value));
        }
    }

    fn draw(&self, ui: &mut Ui, rect: Rect, layout: &Layout, asks: &mut Vec<Ask>, theme: &Theme) {
        let Layout {
            line,
            dial,
            control,
            gap,
            ..
        } = *layout;
        let (strip, sequence) = (self.strip, self.sequence);
        let name = strip_name(sequence, strip);
        let locked = strip.locked(sequence);
        let heard = strip.heard(sequence);
        let ink = if heard {
            theme.text
        } else {
            theme.text_disabled(theme.panel)
        };
        // Picking the strip: its name, and the empty room around the rest.
        let response = ui.interact(
            rect,
            ui.scope_id().with(self.salt("mixer-strip")),
            Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::RadioButton, true, self.picked, &name)
        });
        if response.clicked() {
            asks.push(Ask::Pick(strip));
        }
        if self.picked {
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, theme.fill_selected());
        }
        let area = rect.shrink2(egui::Vec2::RIGHT * gap);
        let mut top = area.top() + gap;
        let take = |top: &mut f32, height: f32| {
            let from = *top;
            *top = from + height + gap;
            Rect::from_min_max(pos2(area.left(), from), pos2(area.right(), from + height))
        };

        let title = take(&mut top, line);
        let mut job = egui::text::LayoutJob::simple_singleline(
            name.clone(),
            theme.text_font(TextRole::Caption),
            ink,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(title.width());
        let galley = ui.painter().layout_job(job);
        let at = Align2::CENTER_CENTER.anchor_size(title.center(), galley.size());
        ui.painter().galley(at.min, galley, ink);
        wm_ui::tooltip(response, &wm_ui::Tip::new(&name), theme);

        let [level, pan] = strip.values(self.arena, sequence, self.time);
        // Pan, with the key button beside it.
        let row = take(&mut top, dial);
        let side = control.min(row.height());
        let mut value = self.value(PAN, pan) * 100.0;
        let knob = Rect::from_min_size(row.min, vec2(dial, dial));
        let response = wm_ui::knob(self.salt("mixer-pan"), &mut value, -100.0..=100.0)
            .label(&tr!("mixer-pan-of", name = name.as_str()))
            .default_value(0.0)
            .step(1.0)
            .enabled(!locked)
            .show_at(ui, knob, theme)
            .response;
        self.ask(&response, PAN, value / 100.0, asks);
        let keyed = strip
            .entity(sequence)
            .is_some_and(|id| motion::key_times(self.arena, id).contains(&self.time));
        let key = Rect::from_center_size(
            pos2(row.right() - side / 2.0, row.center().y),
            vec2(side, side),
        );
        if wm_ui::icon_button(
            self.salt("mixer-key"),
            icon("keyframe-add"),
            &if keyed {
                tr!("delete-keyframe")
            } else {
                tr!("add-keyframe")
            },
        )
        .selected(keyed)
        .enabled(!locked)
        .show_at(ui, key, theme)
        .clicked()
        {
            asks.push(Ask::Key(strip, !keyed));
        }
        let text = take(&mut top, line);
        ui.painter().text(
            pos2(knob.center().x, text.center().y),
            Align2::CENTER_CENTER,
            pan_text(value / 100.0),
            theme.text_font(TextRole::Caption),
            theme.text_muted(),
        );

        // Mute and Solo. Master cannot be soloed.
        let row = take(&mut top, control);
        let half = (row.width() - gap) / 2.0;
        let muted = strip.muted(sequence);
        let mute = Rect::from_min_size(row.min, vec2(half, row.height()));
        if wm_ui::toggle_button(self.salt("mixer-mute"), &tr!("mixer-mute-letter"), muted)
            .hint(&tr!("mixer-mute-help"))
            .show_at(ui, mute, theme)
            .clicked()
        {
            asks.push(Ask::Mute(strip, !muted));
        }
        if strip != Strip::Master {
            let solo = strip.solo(sequence);
            let place = Rect::from_min_size(
                pos2(row.right() - half, row.top()),
                vec2(half, row.height()),
            );
            if wm_ui::toggle_button(self.salt("mixer-solo"), &tr!("mixer-solo-letter"), solo)
                .hint(&tr!("mixer-solo-help"))
                .show_at(ui, place, theme)
                .clicked()
            {
                asks.push(Ask::Solo(strip, !solo));
            }
        }

        let row = take(&mut top, control);
        self.effects_button(ui, row, &name, asks, theme);

        // The fader and its meter, on one scale.
        let foot = control * 2.0 + gap * 3.0;
        let from = top;
        let run = take(&mut top, (area.bottom() - from - foot).max(control));
        let mut value = self.value(LEVEL, level);
        let lane = Rect::from_min_max(run.min, pos2(run.center().x, run.bottom()));
        let track = wm_ui::tall_track(ui, lane);
        self.paint_meter(ui, run, track, ink, theme);
        let response = wm_ui::tall_slider(self.salt("mixer-level"), &mut value, SILENT..=LOUDEST)
            .label(&tr!("mixer-level-of", name = name.as_str()))
            .decimals(1)
            .step(0.5)
            .default_value(0.0)
            .enabled(!locked)
            .show_at(ui, lane, theme);
        self.ask(&response, LEVEL, value, asks);

        let mut value = self.value(LEVEL, level);
        let field = take(&mut top, control);
        let response = wm_ui::number_field(self.salt("mixer-level-field"), &mut value)
            .label(&tr!("mixer-level-of", name = name.as_str()))
            .range(SILENT..=LOUDEST)
            .decimals(1)
            .step(0.5)
            .suffix("dB")
            .default_value(0.0)
            .enabled(!locked)
            .show_at(ui, field, theme);
        self.ask(&response, LEVEL, value, asks);

        if let Strip::Track(track) = strip {
            let row = take(&mut top, control);
            let now = Group::of(sequence, track);
            let mut names = vec![tr!("mixer-master")];
            names.extend(Group::ALL.map(group_name));
            let mut chosen = now.map_or(0, |group| group as usize + 1);
            let before = chosen;
            // The wheel scrolls the strips.
            wm_ui::input::dropdown_wheel_on_focus(ui, |ui| {
                wm_ui::dropdown(self.salt("mixer-group"), &mut chosen, &names)
                    .narrow()
                    .label(&tr!("mixer-goes-to", name = name.as_str()))
                    .enabled(!locked)
                    .show_at(ui, row, theme);
            });
            if chosen != before {
                let group = chosen.checked_sub(1).map(|index| Group::ALL[index]);
                asks.push(Ask::Send(track, group));
            }
        } else if strip == Strip::Master && self.meter.over {
            // The mark on the meter in words.
            let row = take(&mut top, control);
            let mut words = egui::text::LayoutJob::simple_singleline(
                tr!("mixer-too-loud"),
                theme.text_font(TextRole::Caption),
                theme.danger(),
            );
            words.wrap = egui::text::TextWrapping::truncate_at_width(row.width());
            let galley = ui.painter().layout_job(words);
            let at = Align2::CENTER_CENTER.anchor_size(row.center(), galley.size());
            ui.painter().galley(at.min, galley, theme.danger());
            let response = ui.interact(row, ui.scope_id().with("mixer-over-words"), Sense::hover());
            wm_ui::tooltip(response, &wm_ui::Tip::new(&tr!("mixer-overload")), theme);
        }
    }

    /// The scale, the two sides and, on Master, the overload mark.
    fn paint_meter(&self, ui: &Ui, run: Rect, track: Rect, ink: egui::Color32, theme: &Theme) {
        let painter = ui.painter();
        let y = |level: f64| egui::lerp(track.bottom()..=track.top(), height_of(level));
        let font = theme.text_font(TextRole::Caption);
        let bar = (run.width() * 0.07).round().max(3.0);
        let right = run.right();
        for level in [12.0, 0.0, -12.0, -24.0, -36.0, -48.0] {
            painter.text(
                pos2(right - bar * 2.0 - 5.0, y(level)),
                Align2::RIGHT_CENTER,
                format!("{level:.0}"),
                font.clone(),
                theme.text_muted(),
            );
        }
        for (side, peak) in self.meter.level.into_iter().enumerate() {
            let left = right - (2 - side) as f32 * (bar + 1.0);
            let rail =
                Rect::from_min_max(pos2(left, track.top()), pos2(left + bar, track.bottom()));
            painter.rect_filled(rail, CornerRadius::ZERO, theme.fill_hover());
            let lit = decibels(peak);
            if lit > SILENT {
                painter.rect_filled(
                    Rect::from_min_max(pos2(left, y(lit)), rail.max),
                    CornerRadius::ZERO,
                    ink,
                );
                if peak > 1.0 {
                    painter.rect_filled(
                        Rect::from_min_max(pos2(left, y(lit)), pos2(left + bar, y(0.0))),
                        CornerRadius::ZERO,
                        theme.danger(),
                    );
                }
            }
        }
        if self.strip == Strip::Master && self.meter.over {
            let mark = Rect::from_min_max(
                pos2(right - bar * 2.0 - 1.0, track.top() - bar * 2.0),
                pos2(right, track.top() - 2.0),
            );
            painter.rect_filled(mark, CornerRadius::ZERO, theme.danger());
            let response = ui.interact(
                mark.expand(4.0),
                ui.scope_id().with("mixer-over"),
                Sense::hover(),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Label, true, tr!("mixer-overload"))
            });
            wm_ui::tooltip(response, &wm_ui::Tip::new(&tr!("mixer-overload")), theme);
        }
    }
}

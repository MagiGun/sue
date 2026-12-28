//! A selected stretch of one or more rows can run on a different beat
//! without changing the clock, the camera, the audio or the master keys.
use super::{Dialog, Outcome};
use crate::{
    anim::{
        self,
        cadence::{self, Lane, Request, Span},
        editing::Selection,
    },
    studio::SuePaint,
};
use egui::{RichText, Ui};
use sue_core::{Arena, EntityId, Rate};
use sue_wm::{AppletContext, Theme, ui as wm};

#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    revision: u64,
    label: String,
    rate: Rate,
    length: u32,
    selection: Selection,
    allow_drawings: bool,
    first: u32,
    last: u32,
    grid: Choice,
    motion: Choice,
    respace: bool,
    expanded: [bool; 2],
    cached: Option<(Request, Result<Summary, String>)>,
}

#[derive(Clone, Debug)]
struct Summary {
    changes: usize,
    assigned: usize,
    examples: Vec<(u32, u32)>,
    changed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Choice {
    Keep,
    Master,
    Local(u32),
    Custom(u32),
}

fn rate_text(rate: Rate) -> String {
    if rate.denominator() == 1 {
        rate.numerator().to_string()
    } else {
        format!("{:.3}", rate.as_f64())
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}

impl Choice {
    fn hz(self) -> Option<u32> {
        match self {
            Self::Keep => None,
            Self::Master => Some(0),
            Self::Local(fps) | Self::Custom(fps) => Some(fps),
        }
    }
}

impl Form {
    fn open(arena: &Arena, picture: EntityId, selection: Selection) -> Result<Self, String> {
        let seq = anim::timeline(arena, picture)
            .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
        let length = anim::length(arena, picture);
        if selection.tracks.is_empty()
            || selection.tracks.len() > 64
            || selection.span() == 0
            || selection.end > length
        {
            return Err(tr!("actor-timing-invalid"));
        }
        let mut allow_drawings = true;
        let mut names = Vec::new();
        for &row in &selection.tracks {
            let track = seq
                .tracks
                .get(row)
                .ok_or_else(|| tr!("actor-timing-invalid"))?;
            let id = cadence::owner(arena, picture, track)
                .ok_or_else(|| tr!("actor-timing-unsupported"))?;
            if !anim::editing::range::editable(arena, track)
                || !anim::editing::range::layer_editable(arena, id)
            {
                return Err(tr!("timeline-locked-rows"));
            }
            allow_drawings &= track.kind == anim::CELS;
            names.push(
                arena
                    .get_by_id(id)
                    .map_or(track.name.as_str(), |e| e.name()),
            );
        }
        let label = if names.len() > 1 {
            tr!("actor-timing-rows", count = names.len())
        } else {
            names[0].to_owned()
        };
        let rate = seq.rate;
        let mut first = selection.start + 1;
        let mut last = selection.end;
        // A single click picks the existing beat under it, or starts a
        // new range here. Dragging any longer range always wins.
        if selection.span() == 1 {
            let row = &seq.tracks[selection.tracks[0]];
            let here = selection.start..selection.end;
            let span = if allow_drawings {
                cadence::visible(row, Lane::Drawings, here.clone()).next()
            } else {
                None
            }
            .or_else(|| cadence::visible(row, Lane::Motion, here).next());
            if let Some(span) = span.filter(|_| selection.tracks.len() == 1) {
                first = span.start + 1;
                last = span.end.min(length);
            } else {
                last = length;
            }
        }
        // Start with both lanes unchanged. Choosing one must not restart the
        // other lane at a new anchor or overwrite mixed timing on a range.
        let mut out = Self {
            picture,
            revision: arena.revision(),
            rate,
            length,
            label,
            selection,
            allow_drawings,
            first,
            last,
            grid: Choice::Keep,
            motion: Choice::Keep,
            respace: false,
            expanded: [false, false],
            cached: None,
        };
        out.review(arena);
        Ok(out)
    }

    fn request(&self) -> Request {
        let drawings = self.allow_drawings.then(|| self.grid.hz()).flatten();
        Request {
            tracks: self.selection.tracks.clone(),
            frames: self.first.saturating_sub(1)..self.last,
            drawings,
            motion: self.motion.hz(),
            respace: drawings.is_some() && self.respace,
        }
    }
    fn review(&mut self, arena: &Arena) {
        let req = self.request();
        if self.cached.as_ref().is_some_and(|(prev, _)| *prev == req) {
            return;
        }
        let result = if req.drawings.is_none() && req.motion.is_none() {
            Err(tr!("actor-timing-choose"))
        } else {
            cadence::plan(arena, self.picture, &req).map(|p| Summary {
                changes: p.shifted,
                assigned: p.drawings,
                examples: p
                    .changes
                    .iter()
                    .take(4)
                    .map(|c| (c.from + 1, c.to + 1))
                    .collect(),
                changed: p.edit.is_some(),
            })
        };
        self.cached = Some((req, result));
    }
    pub(super) fn can_apply(&self) -> bool {
        self.cached
            .as_ref()
            .is_some_and(|(_, result)| result.as_ref().is_ok_and(|summary| summary.changed))
    }
    fn inspect(&self, arena: &Arena, lane: Lane) -> String {
        let Some(seq) = anim::timeline(arena, self.picture) else {
            return String::new();
        };
        let mut common = None;
        for &i in &self.selection.tracks {
            let row = &seq.tracks[i];
            let start = self.first.saturating_sub(1);
            let hz = cadence::fps(row, lane, start);
            let mut at = start;
            for part in cadence::visible(row, lane, start..self.last) {
                if part.start > at || Some(part.fps) != hz {
                    return tr!("actor-timing-mixed");
                }
                at = part.end;
            }
            if (hz.is_some() && at < self.last) || common.is_some_and(|v| v != hz) {
                return tr!("actor-timing-mixed");
            }
            common = Some(hz);
        }
        common
            .flatten()
            .map_or_else(|| rate_text(self.rate), |v| v.to_string())
    }
    fn controls(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) {
        let label = tr!(
            "actor-timing-heading",
            name = self.label.as_str(),
            fps = rate_text(self.rate)
        );
        ui.add(
            egui::Label::new(
                RichText::new(label.clone())
                    .font(theme.text_font(wm::TextRole::BodyStrong))
                    .color(theme.text),
            )
            .truncate(),
        )
        .on_hover_text(label);
        ui.horizontal_wrapped(|ui| {
            number(
                ui,
                theme,
                "from",
                &tr!("actor-timing-first"),
                &mut self.first,
                self.length,
            );
            number(
                ui,
                theme,
                "to",
                &tr!("actor-timing-last"),
                &mut self.last,
                self.length,
            );
            if wm::button("timing-range", &tr!("actor-timing-selection"))
                .show(ui, theme)
                .clicked()
            {
                self.first = self.selection.start + 1;
                self.last = self.selection.end;
            }
            if wm::button("timing-shot", &tr!("actor-timing-whole"))
                .show(ui, theme)
                .clicked()
            {
                self.first = 1;
                self.last = self.length;
            }
        });
        if self.allow_drawings {
            let now = self.inspect(arena, Lane::Drawings);
            choose(
                ui,
                theme,
                "grid",
                &tr!("actor-timing-grid", fps = now),
                self.rate,
                &mut self.grid,
                &mut self.expanded[0],
            );
        }
        let now = self.inspect(arena, Lane::Motion);
        choose(
            ui,
            theme,
            "motion",
            &tr!("actor-timing-motion", fps = now),
            self.rate,
            &mut self.motion,
            &mut self.expanded[1],
        );
        if self.allow_drawings {
            let can = self.grid != Choice::Keep;
            if wm::checkbox("respace", &tr!("actor-timing-respace"), can && self.respace)
                .enabled(can)
                .show(ui, theme)
                .clicked()
            {
                self.respace = !self.respace;
            }
            if !can {
                self.respace = false;
            }
            note(
                ui,
                theme,
                if self.respace {
                    tr!("actor-timing-anchor")
                } else {
                    tr!("actor-timing-existing")
                },
            );
        }
        note(ui, theme, tr!("actor-timing-live"));
        self.review(arena);
        let Some((req, result)) = &self.cached else {
            return;
        };
        match result {
            Err(why) => {
                ui.add(egui::Label::new(why.as_str()).wrap());
            }
            Ok(summary) => {
                for (lane, v) in [(Lane::Drawings, req.drawings), (Lane::Motion, req.motion)] {
                    if let Some(v) = v {
                        let fps = if v == 0 {
                            self.rate.as_f64().ceil() as u32
                        } else {
                            v
                        };
                        if let Some(span) = Span::new(req.frames.start, req.frames.end, fps) {
                            let sample = span
                                .ticks(self.rate)
                                .take(7)
                                .map(|i| (i + 1).to_string())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let line = match lane {
                                Lane::Drawings => tr!("actor-timing-draw-beats", frames = sample),
                                Lane::Motion => tr!("actor-timing-move-beats", frames = sample),
                            };
                            ui.add(egui::Label::new(line).wrap());
                        }
                    }
                }
                if !summary.changed {
                    note(ui, theme, tr!("actor-timing-same"));
                } else if req.respace {
                    let text = tr!(
                        "actor-timing-changing",
                        count = summary.changes,
                        total = summary.assigned
                    );
                    let examples = summary
                        .examples
                        .iter()
                        .map(|(a, b)| tr!("actor-timing-example", first = *a, last = *b))
                        .collect::<Vec<_>>()
                        .join(", ");
                    note(ui, theme, format!("{text}  {examples}"));
                }
            }
        }
    }
    pub(super) fn ui(&mut self, ui: &mut Ui, theme: &Theme, arena: &Arena) -> Outcome {
        if self.revision != arena.revision() {
            self.cached = None;
            note(ui, theme, tr!("actor-timing-stale"));
            return Outcome::Invalid;
        }
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .id_salt("actor-timing-panel")
            .max_height(ui.available_height())
            .show(ui, |ui| self.controls(ui, theme, arena));
        if self.can_apply() {
            Outcome::Open
        } else {
            Outcome::Invalid
        }
    }
}

fn note(ui: &mut Ui, theme: &Theme, text: String) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(theme.text_font(wm::TextRole::Caption))
                .color(theme.text_muted()),
        )
        .wrap(),
    );
}

fn number(ui: &mut Ui, theme: &Theme, key: &str, label: &str, v: &mut u32, max: u32) {
    ui.label(label);
    let mut value = f64::from(*v);
    let width = theme.space(wm::Space::P48) + theme.space(wm::Space::P16);
    if wm::number_field(key, &mut value)
        .label(label)
        .decimals(0)
        .range(1.0..=f64::from(max))
        .width(width)
        .show(ui, theme)
        .changed()
    {
        *v = (value.round() as u32).clamp(1, max);
    }
}
fn choose(
    ui: &mut Ui,
    theme: &Theme,
    salt: &str,
    label: &str,
    rate: Rate,
    choice: &mut Choice,
    expanded: &mut bool,
) {
    ui.push_id(salt, |ui| {
        ui.add(
            egui::Label::new(RichText::new(label).font(theme.text_font(wm::TextRole::BodyStrong)))
                .wrap(),
        );
        let limit = (rate.as_f64().floor() as u32).clamp(1, 240);
        let room = ui.available_width();
        let gap = theme.space(wm::Space::P4);
        let h = wm::Density::of(ui).control_height();
        let wide = room >= theme.space(wm::Space::P48) * 7.;
        let common = if limit > 12 { 12 } else { (limit / 2).max(1) };
        let show_second = wide && rate.as_f64() > 24.;
        let mut options = vec![(Some(Choice::Keep), tr!("actor-timing-keep"), 1.)];
        if limit > 1 {
            options.push((Some(Choice::Local(common)), common.to_string(), 0.9));
            if show_second {
                options.push((Some(Choice::Local(24)), "24".to_string(), 0.9));
            }
        }
        options.push((
            Some(Choice::Master),
            tr!("actor-timing-full", fps = rate_text(rate)),
            1.5,
        ));
        let other = !options.iter().any(|item| item.0 == Some(*choice));
        if limit > 1 {
            let name = if other && !*expanded {
                choice.hz().unwrap_or(limit).to_string()
            } else {
                tr!("actor-timing-more")
            };
            options.push((None, name, 1.));
        }
        let total = options.iter().map(|v| v.2).sum::<f32>();
        let step = (room - gap * (options.len() - 1) as f32) / total;
        let row = ui.allocate_space(egui::vec2(room, h)).1;
        let mut left = row.left();
        for (i, (option, name, weight)) in options.iter().enumerate() {
            let edge = if i + 1 == options.len() {
                row.right()
            } else {
                left + step * weight
            };
            let rect = egui::Rect::from_min_max(
                egui::pos2(left, row.top()),
                egui::pos2(edge, row.bottom()),
            );
            let on = option.map_or(other || *expanded, |v| v == *choice);
            if wm::toggle_button(("timing", i), name, on)
                .show_at(ui, rect, theme)
                .clicked()
            {
                if let Some(value) = option {
                    *choice = *value;
                    *expanded = false;
                } else {
                    *expanded = !*expanded;
                }
            }
            left = edge + gap;
        }
        if *expanded {
            ui.horizontal_wrapped(|ui| {
                for n in [8, 12, 15, 20, 24, 30, 48].into_iter().filter(|&v| {
                    f64::from(v) < rate.as_f64() && v != common && !(show_second && v == 24)
                }) {
                    if wm::toggle_button(("local", n), &n.to_string(), *choice == Choice::Local(n))
                        .show(ui, theme)
                        .clicked()
                    {
                        *choice = Choice::Local(n);
                    }
                }
                if wm::toggle_button(
                    "custom",
                    &tr!("actor-timing-custom"),
                    matches!(*choice, Choice::Custom(_)),
                )
                .show(ui, theme)
                .clicked()
                {
                    *choice = Choice::Custom(choice.hz().filter(|&v| v > 0).unwrap_or(limit));
                }
                if let Choice::Custom(value) = choice {
                    number(
                        ui,
                        theme,
                        "custom-fps",
                        &tr!("actor-timing-fps"),
                        value,
                        limit,
                    );
                }
            });
        }
    });
}

impl SuePaint {
    pub(crate) fn ask_actor_timing(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some((picture, sequence)) = self
            .picture()
            .and_then(|p| anim::timeline(arena, p).map(|seq| (p, seq)))
        else {
            cx.fail(tr!("make-timeline-first-animation-timeline-new"));
            return;
        };
        let selection = self.timeline_selection(arena, sequence);
        match Form::open(arena, picture, selection) {
            Ok(form) => {
                if let Some(doc) = self.doc_mut() {
                    doc.playing = None;
                }
                self.dialog = Some(Dialog::ActorTiming(Box::new(form)));
            }
            Err(e) => cx.fail(e),
        }
    }
    pub(super) fn actor_timing_ok(&mut self, cx: &mut AppletContext<'_>, form: Form) {
        if form.revision != cx.world.arena.revision() || self.picture() != Some(form.picture) {
            cx.fail(tr!("actor-timing-stale"));
            return;
        }
        let req = form.request();
        match cadence::plan(&cx.world.arena, form.picture, &req) {
            Err(reason) => cx.fail(reason),
            Ok(plan) => {
                if let Some(edit) = plan.edit
                    && Self::apply(cx, edit)
                {
                    self.timeline_on = true;
                    self.clear_cel_lock();
                    self.go_to_frame(&cx.world.arena, i64::from(req.frames.start));
                    self.anim_ui.selection_picture = Some(form.picture);
                    self.anim_ui.selection = Some(Selection {
                        tracks: req.tracks,
                        start: req.frames.start,
                        end: req.frames.end,
                    });
                }
            }
        }
    }
}

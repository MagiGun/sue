//! The keys of an audio track's level and pan, in a band over its clips.
//! They are picked, dragged, copied and deleted as a layer's.

use egui::{CornerRadius, Rect, Sense, Stroke, Ui, Vec2, pos2};
use sue_core::EntityId;
use sue_model::Track;
use sue_wm::ui::{self as wm_ui, Space};
use sue_wm::{AppletContext, MenuItem, Theme};

use super::sound::Grid;
use super::{Action, Press, Row, key_mark};
use crate::anim::audio::mix::{self, Strip};
use crate::anim::editing::Selection;
use crate::anim::motion::{self, Ease};
use crate::anim::{self, frame_index};
use crate::studio::SuePaint;

/// The keys an audio track shows, if it has some that count.
pub(super) fn of(arena: &sue_core::Arena, track: &Track) -> Option<EntityId> {
    let strip = mix::of_track(track)?;
    (arena.get_by_id(strip).is_ok_and(motion::keyframes_on)
        && !motion::key_times(arena, strip).is_empty())
    .then_some(strip)
}

impl SuePaint {
    /// Draws the band and does what the pointer asks for. `preview` is how
    /// far a drag has taken the picked keys. Returns the command picked in
    /// the band's menu.
    #[expect(clippy::too_many_arguments, reason = "one row of the timeline")]
    pub(super) fn strip_keys(
        &mut self,
        ui: &Ui,
        grid: &Grid<'_>,
        (index, row, band): (usize, Row, Rect),
        strip: EntityId,
        (length, preview): (u32, Option<i64>),
        actions: &mut Vec<Action>,
        cx: &AppletContext<'_>,
        theme: &Theme,
    ) -> Option<String> {
        let arena = &cx.world.arena;
        let rate = grid.sequence.rate;
        let pad = theme.space(Space::P8);
        let shown = band.intersect(grid.below);
        let painter = ui.painter().with_clip_rect(shown);
        painter.hline(band.x_range(), band.bottom(), theme.hairline());
        let size = (band.height() / 2.0).min(grid.step.max(pad));
        let column = |frame: i64| grid.below.left() + (frame as f32 - grid.origin) * grid.step;
        let marks: Vec<_> = motion::key_times(arena, strip)
            .into_iter()
            .map(|time| {
                let frame = frame_index(time, rate).max(0);
                let center = pos2(column(frame) + grid.step / 2.0, band.center().y);
                let ease = motion::ease_at(arena, strip, time).unwrap_or(Ease::Linear);
                let spot = Rect::from_center_size(center, Vec2::splat(size.max(pad)));
                (frame as u32, spot, ease)
            })
            .collect();
        for &(frame, spot, ease) in &marks {
            if !spot.intersects(shown) {
                continue;
            }
            key_mark(&painter, spot.center(), size, ease, theme.text);
            if self.anim_ui.picked_keys.contains(&(strip, frame)) {
                painter.rect_stroke(
                    spot.expand(pad / 4.0),
                    CornerRadius::ZERO,
                    Stroke::new(theme.hairline().width * 2.0, theme.focus()),
                    egui::StrokeKind::Inside,
                );
                if let Some(by) = preview.filter(|by| *by != 0) {
                    let to = pos2(
                        column(i64::from(frame) + by) + grid.step / 2.0,
                        spot.center().y,
                    );
                    key_mark(&painter, to, size, ease, theme.focus());
                }
            }
        }

        let response = ui.interact(
            shown,
            Self::strip_keys_id(grid.picture, row.track),
            Sense::click_and_drag(),
        );
        let name = tr!(
            "mixer-keys-of",
            name = &grid.sequence.tracks[row.track].name
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, &name));
        let at = |pos: egui::Pos2| {
            let frame = (grid.origin + (pos.x - grid.below.left()) / grid.step).max(0.0) as u32;
            frame.min(length.saturating_sub(1))
        };
        let hit = |pos: egui::Pos2| {
            marks
                .iter()
                .rev()
                .find(|(_, spot, _)| spot.contains(pos))
                .map(|(frame, ..)| *frame)
        };
        if grid.inert {
            return None;
        }
        let track = row.track;
        let shift = ui.input(|input| input.modifiers.shift);
        let pick = |keys: &mut anim::editing::range::Keyframes, frame: u32, keep: bool| {
            if !keep {
                keys.clear();
            }
            keys.insert((strip, frame));
        };
        if response.drag_started_by(egui::PointerButton::Primary)
            && let Some(frame) = ui.input(|input| input.pointer.press_origin()).and_then(hit)
        {
            response.request_focus();
            let had = self.anim_ui.picked_keys.contains(&(strip, frame));
            pick(&mut self.anim_ui.picked_keys, frame, had);
            self.anim_ui.selection_picture = Some(grid.picture);
            self.anim_ui.selection = Some(Selection::dragged(vec![track], frame, frame));
            self.anim_ui.press = Some(Press {
                track: index,
                frame,
                moving: false,
                copy_cels: false,
                key: None,
                keyframe: Some((strip, ui.input(|input| input.modifiers.alt))),
            });
            actions.push(Action::GoKey { track, frame });
        }
        if (response.clicked() || response.secondary_clicked())
            && let Some(pos) = response.interact_pointer_pos()
        {
            response.request_focus();
            let key = hit(pos);
            let frame = key.unwrap_or_else(|| at(pos));
            match key {
                Some(frame) => pick(&mut self.anim_ui.picked_keys, frame, shift),
                None => self.anim_ui.picked_keys.clear(),
            }
            self.anim_ui.selection_picture = Some(grid.picture);
            self.anim_ui.selection = Some(Selection::dragged(vec![track], frame, frame));
            actions.push(Action::GoKey { track, frame });
        }
        if response.has_focus() && wm_ui::focus_visible(ui.ctx()) {
            let round = theme.radius(wm_ui::Radius::Xs);
            wm_ui::paint_focus_ring(&painter, shown.shrink(1.0), round, 1.0, theme);
        }

        let registry = crate::commands::registry();
        let item = |command: &str| {
            let label = registry
                .label(command)
                .unwrap_or_else(|| command.to_owned());
            MenuItem::action(label, command).key(self.command_keys(command, &cx.world.rice))
        };
        let items = [
            item("anim.key.layer"),
            MenuItem::Sub {
                label: tr!("keyframe-interpolation"),
                items: Ease::ALL
                    .iter()
                    .map(|ease| item(&format!("anim.key.ease.{}", ease.name())))
                    .collect(),
            },
            item("anim.key.layer_delete"),
            MenuItem::Separator,
            item("anim.graph"),
            item("anim.audio.mixer"),
        ];
        let facts = sue_wm::Facts::of(cx);
        wm_ui::context_menu(
            ui,
            &response,
            &items,
            &|name| registry.state(self, &facts, name),
            theme,
        )
    }

    /// What holds the keyboard while the keys of audio track `track` do.
    fn strip_keys_id(picture: EntityId, track: usize) -> egui::Id {
        egui::Id::unique(("timeline-strip-keys", picture, track))
    }

    /// Delete on a key of an audio track takes that key away. `true` when
    /// the keyboard was there.
    pub(super) fn delete_strip_key(
        &mut self,
        focus: Option<egui::Id>,
        tracks: &[usize],
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let Some(picture) = self.picture() else {
            return false;
        };
        let Some(&track) = tracks
            .iter()
            .find(|&&track| focus == Some(Self::strip_keys_id(picture, track)))
        else {
            return false;
        };
        if self.anim_ui.press.is_none() {
            self.pick_strip(&cx.world.arena, Strip::Track(track));
            self.run("anim.key.layer_delete", cx);
        }
        true
    }
}

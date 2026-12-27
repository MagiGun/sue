//! Object mode in the handheld Studio column. Read the same pose curves
//! as Tool Property, including individual joints added in the graph.

use super::{GLYPH, Icon, Rect, Space, TARGET, Theme, Ui, ui};
use crate::anim::motion::figure::{self, Timing};
use crate::studio::SuePaint;
use crate::tools::{PICKS_3D, Tool};
use sue_core::{Arena, EntityId};

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(crate) enum PoseKey {
    First,
    Auto,
    Partial,
    Here,
}

impl PoseKey {
    pub(crate) fn at(timing: Option<Timing>) -> Self {
        match timing {
            None => Self::First,
            Some(keys) if keys.here.is_none() => Self::Auto,
            Some(keys) if keys.partial => Self::Partial,
            Some(_) => Self::Here,
        }
    }

    pub(crate) fn keyed(self) -> bool {
        matches!(self, Self::Here | Self::Partial)
    }

    pub(crate) fn icon(self) -> Icon {
        match self {
            Self::Here => Icon::Keyframe,
            Self::Auto => Icon::Keyframes,
            Self::First | Self::Partial => Icon::KeyframeAdd,
        }
    }

    fn caption(self) -> String {
        match self {
            Self::First => tr!("figure-key-short"),
            Self::Auto => tr!("auto"),
            Self::Partial => tr!("pose-rail-part"),
            Self::Here => tr!("pose-rail-keyed"),
        }
    }

    fn help(self, frame: u32) -> String {
        match self {
            Self::First => tr!("pose-rail-first", frame = frame),
            Self::Auto => tr!("figure-key-active", frame = frame),
            Self::Partial => tr!("pose-rail-partial", frame = frame),
            Self::Here => tr!("pose-rail-here", frame = frame),
        }
    }
}

pub(super) struct Rail {
    layer: EntityId,
    frame: u32,
    state: PoseKey,
    writable: bool,
    previous: bool,
    next: bool,
    enabled: bool,
    pub(super) fit: Fit,
}

/// Menu, previous, current, next always take precedence. Give the optional
/// tools back their places as the usable height grows. Lasso and Object
/// share Studio's usual bottom row and Menu overflow.
#[derive(Clone, Copy)]
pub(super) struct Fit {
    pub(super) pen: bool,
    pub(super) swap: bool,
    pub(super) swatch: bool,
    pub(super) selection: usize,
    header: bool,
}

impl Fit {
    pub(super) fn spacing(height: f32) -> (f32, f32) {
        let pad = Space::P4.pt();
        let gap = Space::P2.pt();
        if height < 4. * TARGET + 2. * pad + 3. * gap {
            (0., 0.)
        } else {
            (pad, gap)
        }
    }

    fn new(height: f32) -> Self {
        let (pad, gap) = Self::spacing(height);
        let slots = ((height - pad * 2. + gap) / (TARGET + gap)).floor() as usize;
        Self {
            header: slots >= 5,
            pen: slots >= 6,
            swap: slots >= 7,
            swatch: slots >= 8,
            selection: slots.saturating_sub(8).min(super::SELECTION.len()),
        }
    }
}

impl SuePaint {
    pub(super) fn pose_rail(&self, arena: &Arena, column: Rect) -> Option<Rail> {
        if self.toolbox.tool() != Tool::Operation
            || self.toolbox.current().mode != 0
            || self.toolbox.current().objects & PICKS_3D == 0
            || self.light_tool
            || self.surface_tool.move_objects
            || self.warp.is_some()
            || self.transform.is_some()
        {
            return None;
        }
        let layer = self.active_figure(arena)?;
        if self.surface_tool.paint
            && self.surface_tool.model == crate::three::model_of(arena, layer)
        {
            return None;
        }
        let time = self.timeline_time_3d(arena)?;
        let doc = self.doc()?;
        let timing = figure::timing(arena, layer, time);
        let keys = timing.unwrap_or_default();
        let writable = figure::editable(arena, layer);
        if !writable && keys.previous.is_none() && keys.next.is_none() {
            return None;
        }
        Some(Rail {
            layer,
            frame: doc.frame + 1,
            state: PoseKey::at(timing),
            writable,
            previous: keys.previous.is_some(),
            next: keys.next.is_some(),
            enabled: self.ready
                && self.gesture.is_none()
                && doc.playing.is_none()
                && self.dialog.is_none()
                && self.sheet.is_none()
                && !self.files.dialog_open()
                && !self.menubar.is_open()
                && !self.checking_cels()
                && !self.touch.actions.is_some_and(|band| band.open()),
            fit: Fit::new(column.height()),
        })
    }
}

impl Rail {
    pub(super) fn show(
        self,
        ui: &Ui,
        theme: &Theme,
        mut slot: impl FnMut() -> Rect,
    ) -> Option<&'static str> {
        let number = self.frame.to_string();
        let help = self.state.help(self.frame);
        let mut picked = None;
        if self.fit.header {
            let rect = slot();
            ui.painter()
                .hline(rect.x_range(), rect.top(), theme.hairline());
            if ui::icon_button(
                ("studio-go-frame", self.layer),
                Icon::PaletteTimeline,
                &tr!("go-to-frame"),
            )
            .caption(&number)
            .min_icon_size(GLYPH)
            .enabled(self.enabled)
            .show_at(ui, rect, theme)
            .clicked()
            {
                picked = Some("anim.goto");
            }
        }
        let (caption, hint) = if self.writable {
            (
                self.state.caption(),
                format!("{help}\n{}", tr!("figure-key-help")),
            )
        } else {
            (
                tr!("pose-rail-locked"),
                tr!("pose-rail-protected", frame = self.frame),
            )
        };
        let key_caption = if self.fit.header || !self.writable {
            caption
        } else {
            tr!("pose")
        };
        for (command, icon, title, caption, enabled) in [
            (
                "figure.key.previous",
                Icon::ChevronLeft,
                tr!("figure-key-prev"),
                tr!("pose-rail-prev"),
                self.previous,
            ),
            (
                "figure.key",
                self.state.icon(),
                hint,
                key_caption,
                self.writable,
            ),
            (
                "figure.key.next",
                Icon::ChevronRight,
                tr!("figure-key-next"),
                tr!("pose-touch-next"),
                self.next,
            ),
        ] {
            let mut button = ui::icon_button(
                ("studio-pose", self.layer, self.frame, command),
                icon,
                &title,
            )
            .caption(&caption)
            .min_icon_size(GLYPH)
            .enabled(self.enabled && enabled);
            if command == "figure.key" {
                button = button.selected(self.state.keyed());
            }
            if button.show_at(ui, slot(), theme).clicked() {
                picked = Some(command);
            }
        }
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::motion::Ease;

    #[test]
    fn automatic_edits_do_not_light_the_current_key_between_poses() {
        let unkeyed = PoseKey::at(None);
        assert_eq!(unkeyed, PoseKey::First);
        let mut timing = Timing::default();
        let between = PoseKey::at(Some(timing));
        assert_eq!(between, PoseKey::Auto);
        assert!(!between.keyed());
        assert_ne!(unkeyed.icon(), between.icon());
        timing.here = Some(Ease::Hold);
        timing.mixed = true;
        let keyed = PoseKey::at(Some(timing));
        assert!(keyed.keyed());
        assert_eq!(keyed, PoseKey::Here);
        timing.partial = true;
        let joint = PoseKey::at(Some(timing));
        assert!(joint.keyed());
        assert_eq!(joint, PoseKey::Partial);
    }

    #[test]
    fn pose_targets_fit_the_safe_column_in_portrait_and_short_landscape() {
        for height in 176..=844 {
            let height = height as f32;
            let fit = Fit::new(height);
            let (pad, gap) = Fit::spacing(height);
            let optional = [fit.header, fit.pen, fit.swap, fit.swatch];
            let count = 4 + fit.selection + optional.into_iter().filter(|&shown| shown).count();
            let used = pad * 2. + (TARGET + gap) * count as f32 - gap;
            assert!(used <= height, "{count} controls need {used} in {height}");
        }
        let landscape = Fit::new(286.);
        assert!(landscape.header && landscape.pen);
        assert_eq!(landscape.selection, 0);
        assert!(Fit::new(265.).header);
        assert!(!Fit::new(200.).header);
        let portrait = Fit::new(740.);
        assert!(portrait.header && portrait.pen && portrait.swap && portrait.swatch);
        assert_eq!(portrait.selection, 2);
    }
}

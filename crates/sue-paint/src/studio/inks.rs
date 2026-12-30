//! The inks of the picture on show while a printer profile is loaded:
//! its separation, which the proof draws with, the plate looked at, and
//! the colors picked with the C, M, Y and K sliders.

use sue_core::{Arena, EntityId};
use sue_io::press::{ExactColor, Inks, Plate, Separation};
use sue_wm::{AppletContext, ArenaEdit};

use super::SuePaint;

/// What the open picture prints with.
struct Now {
    picture: EntityId,
    exact: Vec<ExactColor>,
    separation: Separation,
}

/// View, Color Profile: the plate shown and the separation it is of.
#[derive(Default)]
pub(crate) struct PictureInks {
    now: Option<Now>,
    /// The plate the preview shows.
    pub(crate) plate: Plate,
    /// Colors picked by their inks that no picture has yet.
    picked: Vec<ExactColor>,
    /// The picture last seen and the steps its history had.
    seen: Option<(EntityId, usize)>,
}

/// Inks of whole percents, as the sliders show them.
fn inks_of(percent: [f32; 4]) -> Inks {
    percent.map(|ink| (ink.round().clamp(0.0, 100.0) * 655.35).round() as u16)
}

impl PictureInks {
    /// Forgets the separation: the profile or its settings changed.
    pub(crate) fn reset(&mut self) {
        self.now = None;
    }

    pub(crate) fn separation(&self) -> Option<&Separation> {
        self.now.as_ref().map(|now| &now.separation)
    }

    /// The inks `rgb` prints with, in percent; `None` without a printer
    /// profile.
    pub(crate) fn percent(&self, rgb: [u8; 3]) -> Option<[f32; 4]> {
        let separation = self.separation()?;
        let picked = || self.picked.iter().find(|color| color.rgb == rgb);
        let inks = separation
            .exact_of(rgb)
            .or_else(|| picked().map(|color| color.inks))
            .unwrap_or_else(|| separation.inks_of(rgb));
        Some(inks.map(|ink| f32::from(ink) / 655.35))
    }

    /// How inks of `percent` print; `None` without a printer profile.
    pub(crate) fn shown(&self, percent: [f32; 4]) -> Option<[u8; 3]> {
        Some(self.separation()?.press().color_of(inks_of(percent)))
    }

    /// The color to draw with for inks of `percent`. Of the colors picked
    /// before, only those in `used` keep their inks. `None` without a
    /// printer profile.
    pub(crate) fn pick(&mut self, percent: [f32; 4], used: &[[u8; 3]]) -> Option<[u8; 3]> {
        let separation = &self.now.as_ref()?.separation;
        let inks = inks_of(percent);
        self.picked.retain(|color| used.contains(&color.rgb));
        let rgb = separation.color_for(&self.picked, inks);
        if self.picked.iter().all(|color| color.rgb != rgb) {
            self.picked.push(ExactColor { rgb, inks });
        }
        Some(rgb)
    }
}

impl SuePaint {
    /// Keeps the separation of the open picture up to date: its exact
    /// colors come and go with undo.
    pub(crate) fn follow_inks(&mut self, arena: &Arena) {
        let picture = self
            .picture()
            .filter(|_| self.proof_settings.active().is_some());
        let Some(picture) = picture else {
            self.inks.now = None;
            return;
        };
        let exact = crate::inks::exact(arena, picture);
        if self
            .inks
            .now
            .as_ref()
            .is_some_and(|now| now.picture == picture && now.exact == exact)
        {
            return;
        }
        if let Some(separation) = self.proof_settings.separation(&exact) {
            self.inks.now = Some(Now {
                picture,
                exact,
                separation,
            });
            self.proof_cache.invalidate();
        }
    }

    /// Keeps the inks of a color picked by them on the picture once
    /// something was drawn with it, as part of the step that did.
    pub(crate) fn keep_picked_inks(&mut self, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let step = cx.history.cursor();
        let seen = match self.inks.seen {
            Some((at, steps)) if at == picture => steps,
            _ => step.index(),
        };
        self.inks.seen = Some((picture, seen.max(step.index())));
        if step.index() <= seen || self.inks.now.is_none() {
            return;
        }
        let used = [self.main, self.sub];
        let mut picked = self.inks.picked.clone();
        picked.retain(|color| used.contains(&color.rgb));
        let Some(add) = crate::inks::add(&cx.world.arena, picture, &picked) else {
            return;
        };
        let Some(before) = cx.history.parent(step) else {
            return;
        };
        let label = cx.history.label(step).unwrap_or_default().to_owned();
        if cx.apply(ArenaEdit(add)).is_ok() {
            crate::commands::fold_since(cx, before, label);
            self.inks.seen = Some((picture, cx.history.cursor().index()));
        }
    }

    /// The name of the profile on show, and of its plate if not all are.
    pub(crate) fn shown_profile(&self) -> String {
        let name = self.proof_settings.name();
        let plate = match self.inks.plate {
            _ if self.proof_settings.active().is_none() => return name,
            Plate::One(0) => tr!("plate-cyan"),
            Plate::One(1) => tr!("plate-magenta"),
            Plate::One(2) => tr!("plate-yellow"),
            Plate::One(_) => tr!("plate-black"),
            Plate::Over(_) => tr!("plate-over"),
            Plate::All => return name,
        };
        format!("{name}, {plate}")
    }

    /// Shows `plate`, or all the inks when it was on show already.
    pub(crate) fn show_plate(&mut self, plate: Plate) {
        let shown = self.proof_on && self.inks.plate == plate;
        self.inks.plate = if shown { Plate::All } else { plate };
        self.proof_on = true;
        self.proof_cache.invalidate();
    }
}

/// Loads the test press, as View, Color Profile, Preview Settings does.
#[cfg(test)]
pub(crate) fn load_press(paint: &mut SuePaint) {
    let bytes = include_bytes!("../../../sue-io/src/press/test-press.icc").to_vec();
    paint.proof_settings.loaded = Some(super::proof::LoadedPress {
        name: "press.icc".to_owned(),
        profile: sue_io::press::PressProfile::from_icc(bytes).unwrap(),
    });
    paint.proof_settings.selected = crate::proof::PROFILES.len();
}

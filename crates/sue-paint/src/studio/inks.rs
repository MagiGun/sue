//! The inks of the picture on show while a printer profile is loaded:
//! its separation, which the proof draws with, and the plate looked at.

use sue_core::{Arena, EntityId};
use sue_io::press::{ExactColor, Plate, Separation};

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
}

impl PictureInks {
    /// Forgets the separation: the profile or its settings changed.
    pub(crate) fn reset(&mut self) {
        self.now = None;
    }

    pub(crate) fn separation(&self) -> Option<&Separation> {
        self.now.as_ref().map(|now| &now.separation)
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

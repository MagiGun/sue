//! The built-in applets, installed into the Launchpad at runtime.
//! Packages add more through the same `Launchpad::register` call; each
//! applet's manifest decides where it shows up (the workspace, a window)
//! and in which order.
//!
//! Sue is one application now, with one workspace (Sue Paint) that will
//! take on more layouts. Sue Writer and Sue VE wait to be folded into it:
//! their crates still build and their own tests still run, but Sue does
//! not register them, so they show up nowhere (no menu, no Settings page,
//! no command, no key, no file they claim). [`FOLDED_STUDIOS`] is the one
//! switch that brings them back as studios of their own.

use sue_wm::{Launchpad, WmError};

use crate::settings::Settings;

/// Registers Sue Writer and Sue VE as studios of their own. Off: they are
/// built and tested, never shown, until they are folded into Sue.
pub const FOLDED_STUDIOS: bool = false;

/// The ids of the studios [`FOLDED_STUDIOS`] keeps out.
pub const FOLDED: [&str; 2] = [sue_writer::ID, sue_ve::ID];

/// `true` for a rice section of a studio [`FOLDED_STUDIOS`] keeps out
/// (`sue_writer`, `sue_writer_keys`, `sue_ve`, `sue_ve_keys`): the shipped
/// settings file still holds them, so they are back as they were when
/// the studios are, but Settings shows none of them meanwhile.
#[must_use]
pub fn folded_section(section: &str) -> bool {
    !FOLDED_STUDIOS
        && FOLDED.iter().any(|id| {
            let own = id.replace('-', "_");
            section == own
                || section
                    .strip_prefix(own.as_str())
                    .is_some_and(|rest| rest.starts_with('_'))
        })
}

/// A launchpad with every built-in applet installed.
///
/// # Errors
/// If two applets share an id (a build error).
pub fn launchpad() -> Result<Launchpad, WmError> {
    launchpad_with(FOLDED_STUDIOS)
}

/// A launchpad with every built-in applet, and Sue Writer and Sue VE as
/// studios of their own when `folded` is `true`.
///
/// # Errors
/// If two applets share an id (a build error).
pub fn launchpad_with(folded: bool) -> Result<Launchpad, WmError> {
    let mut launchpad = Launchpad::new();
    // The workspace.
    launchpad.register(|| Box::new(sue_paint::SuePaint::default()))?;
    if folded {
        launchpad.register(|| Box::new(sue_writer::SueWriter::default()))?;
        launchpad.register(|| Box::new(sue_ve::SueVe::default()))?;
    }
    // Windows.
    launchpad.register(|| Box::new(Settings::default()))?;
    // Hidden: the design system's gallery, only in `sue --gallery`.
    crate::gallery::install(&mut launchpad)?;
    Ok(launchpad)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_and_ve_are_built_but_not_registered_until_folded_in() {
        let shown: Vec<String> = launchpad()
            .unwrap()
            .manifests()
            .map(|manifest| manifest.id.as_str().to_owned())
            .collect();
        for id in FOLDED {
            assert!(!shown.iter().any(|known| known == id), "{id} is hidden");
        }
        assert!(shown.iter().any(|known| known == sue_paint::ID));
        // The switch still builds them: both register when it is on.
        let all: Vec<String> = launchpad_with(true)
            .unwrap()
            .manifests()
            .map(|manifest| manifest.id.as_str().to_owned())
            .collect();
        for id in FOLDED {
            assert!(all.iter().any(|known| known == id), "{id} builds");
        }
        // Their settings sections stay in the file but out of Settings.
        for section in ["sue_writer", "sue_writer_keys", "sue_ve", "sue_ve_keys"] {
            assert!(folded_section(section), "{section}");
        }
        for section in ["sue_paint", "sue_paint_keys", "general", "sue_vector"] {
            assert!(!folded_section(section), "{section}");
        }
    }
}

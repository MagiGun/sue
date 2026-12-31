//! What the About Sue dialog says that no language file or setting may
//! change: the copyright, the author's attribution, where the source is,
//! and the license and notice texts themselves.
//!
//! Sue is licensed under the GNU Affero General Public License, version 3
//! or later, with an additional term under its section 7(b): every
//! version shows the attribution [`ATTRIBUTION`] in its Appropriate Legal
//! Notices, on a screen of the interface. That screen is the About Sue
//! dialog the shell draws (`shell/about.rs`); these are its fixed lines,
//! kept here in code and in one place, so a translation cannot drop them.

/// The program's name, as the dialog shows it under the logo.
pub const NAME: &str = "Sue";

/// What the name stands for, under it.
pub const LONG_NAME: &str = "Singular Unified Environment";

/// The copyright notice.
pub const COPYRIGHT: &str = "Copyright (C) 2026 Sayn";

/// The author's attribution, on a line of its own.
pub const ATTRIBUTION: &str = "Sayn was here";

/// Where Sue's source code is, opened in the system's browser.
pub const SOURCE: &str = "https://github.com/MagiGun/sue";

/// The repository's `NOTICE`, built in so the dialog shows it offline.
pub const NOTICE: &str = include_str!("../../../NOTICE");

/// The repository's `LICENSE`, built in so the dialog shows it offline.
pub const LICENSE: &str = include_str!("../../../LICENSE");

/// Licenses for the additional faces embedded in every application.
pub const FONT_LICENSES: &str = concat!(
    "Inter\n",
    include_str!("../assets/fonts/Inter-OFL.txt"),
    "\n\nM PLUS 1p\n",
    include_str!("../assets/fonts/MPLUS1p-OFL.txt"),
);

/// The repository's `CONTRIBUTORS.md`, which `packaging/contributors.py`
/// writes before each release.
const CONTRIBUTORS: &str = include_str!("../../../CONTRIBUTORS.md");

/// Who helped make Sue, by what they did: each heading of the list with
/// the names under it.
#[must_use]
pub fn contributors() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in CONTRIBUTORS.lines() {
        if let Some(title) = line.strip_prefix("## ") {
            groups.push((title.trim(), Vec::new()));
        } else if let Some(name) = line.strip_prefix("- ")
            && let Some((_, names)) = groups.last_mut()
        {
            names.push(name.trim());
        }
    }
    groups.retain(|(_, names)| !names.is_empty());
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_in_the_list_is_named_once() {
        let groups = contributors();
        assert_eq!(groups[0].0, "Code");
        let mut names: Vec<_> = groups.into_iter().flat_map(|(_, names)| names).collect();
        assert!(names.contains(&"propaneko"));
        // The script never writes an address.
        assert!(names.iter().all(|name| !name.contains('@')));
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
    }

    #[test]
    fn the_about_texts_are_built_in() {
        assert_eq!(ATTRIBUTION, "Sayn was here");
        assert_eq!(COPYRIGHT, "Copyright (C) 2026 Sayn");
        assert!(!NOTICE.trim().is_empty());
        assert!(!LICENSE.trim().is_empty());
        assert!(FONT_LICENSES.contains("The M+ Project Authors"));
        assert!(FONT_LICENSES.contains("The Inter Project Authors"));
    }
}

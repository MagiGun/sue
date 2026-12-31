//! What a page file says about itself: which save it is, whose, and every
//! save it was made from. Two files are told apart by that alone, never by
//! a clock: one that names the other among its saves is newer, and two
//! that do not name each other were made side by side.

use std::collections::BTreeMap;
use std::fmt;

use sue_core::{Properties, SueFile, Value};
use sue_platform::fs::project::Stamp;

const VERSION: &str = "shared.version";
const HISTORY: &str = "shared.history";
const PERSON: &str = "shared.person";
const COMPUTER: &str = "shared.computer";
const AT: &str = "shared.at";
/// What the page tells of its cuts, for the lists of the others.
pub(super) const CARD: &str = "shared.cuts";

/// One save of a page: the opening it was made in, and which of its saves
/// it was.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// The opening ([`Session`]): 16 hex digits nobody else has.
    pub by: String,
    /// From 1 on.
    pub number: u32,
}

impl Version {
    /// The version named `text`, as its [`Display`](fmt::Display) wrote it.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (by, number) = text.rsplit_once('-')?;
        let named = by.len() == 16 && by.bytes().all(|byte| byte.is_ascii_hexdigit());
        Some(Self {
            by: named.then(|| by.to_owned())?,
            number: number.parse().ok().filter(|number| *number > 0)?,
        })
    }

    /// The version of a file Sue did not number: named by its content, so
    /// everybody gives it the same name.
    fn of_content(bytes: &[u8]) -> Self {
        Self {
            by: name_of(bytes),
            number: 1,
        }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.by, self.number)
    }
}

/// 16 hex digits that stand for `bytes`.
fn name_of(bytes: &[u8]) -> String {
    let note = Stamp::of_bytes(bytes).note();
    let digest = note.split_once(':').map_or("", |(_, digest)| digest);
    digest.chars().take(16).collect()
}

/// One opening of a page in one Sue. Its saves follow each other, so the
/// last one stands for all of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// 16 hex digits.
    pub id: String,
    saves: u32,
}

impl Session {
    /// A new opening, with a name nobody else has.
    #[must_use]
    pub fn begin() -> Self {
        let unique = sue_core::EntityId::new().to_string();
        Self {
            id: name_of(unique.as_bytes()),
            saves: 0,
        }
    }

    /// An opening whose name follows from `seed`, for tests that repeat.
    #[cfg(test)]
    pub(super) fn named(seed: &str) -> Self {
        Self {
            id: name_of(seed.as_bytes()),
            saves: 0,
        }
    }

    /// The version the next save makes. Never the same twice, also when a
    /// save failed.
    pub fn next_version(&mut self) -> Version {
        self.saves += 1;
        Version {
            by: self.id.clone(),
            number: self.saves,
        }
    }
}

/// Every save a page was made from: the last one of each opening.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History(BTreeMap<String, u32>);

impl History {
    fn parse(text: &str) -> Self {
        let mut history = Self::default();
        for version in text.split_whitespace().filter_map(Version::parse) {
            history.add(&version);
        }
        history
    }

    fn text(&self) -> String {
        let words: Vec<String> = self
            .0
            .iter()
            .map(|(by, number)| format!("{by}-{number}"))
            .collect();
        words.join(" ")
    }

    /// Puts `version`, and with it every earlier save of its opening, in.
    pub fn add(&mut self, version: &Version) {
        let last = self.0.entry(version.by.clone()).or_default();
        *last = version.number.max(*last);
    }

    /// Puts everything of `other` in.
    pub fn join(&mut self, other: &Self) {
        for (by, number) in &other.0 {
            let last = self.0.entry(by.clone()).or_default();
            *last = (*number).max(*last);
        }
    }

    /// `true` when the page was made from `version`, or is it.
    #[must_use]
    pub fn holds(&self, version: &Version) -> bool {
        self.0
            .get(&version.by)
            .is_some_and(|last| *last >= version.number)
    }

    /// `true` when nothing in `other` is missing here.
    #[must_use]
    pub fn holds_all(&self, other: &Self) -> bool {
        other
            .0
            .iter()
            .all(|(by, number)| self.0.get(by).is_some_and(|last| last >= number))
    }

    /// How many saves lead here. Grows with every save, so of two pages
    /// one made from the other, that one has fewer.
    #[must_use]
    pub fn saves(&self) -> u64 {
        self.0.values().map(|number| u64::from(*number)).sum()
    }
}

/// What a page file says about its save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    /// Which save it is.
    pub version: Version,
    /// Every save it was made from, itself too.
    pub history: History,
    /// Who saved it; empty when the file does not say.
    pub person: String,
    /// On which computer.
    pub computer: String,
    /// When, by that computer's clock, in seconds since 1970. Shown, never
    /// decided by.
    pub at: u64,
}

impl Saved {
    /// What the file's own properties `meta` say, if Sue numbered it.
    #[must_use]
    pub fn read(meta: &Properties) -> Option<Self> {
        let text = |key: &str| meta.str(key).unwrap_or_default().to_owned();
        let version = Version::parse(meta.str(VERSION)?)?;
        let mut history = History::parse(meta.str(HISTORY)?);
        history.add(&version);
        Some(Self {
            version,
            history,
            person: text(PERSON),
            computer: text(COMPUTER),
            at: meta
                .get(AT)
                .and_then(Value::as_i64)
                .and_then(|at| u64::try_from(at).ok())
                .unwrap_or(0),
        })
    }

    /// What `file` says.
    #[must_use]
    pub fn of(file: &SueFile) -> Option<Self> {
        Self::read(&file.meta().ok()?)
    }

    /// What `file`, whose bytes are `bytes`, says; a file without a number
    /// (put into the folder by hand) is numbered by its content.
    #[must_use]
    pub fn of_opened(file: &SueFile, bytes: &[u8]) -> Self {
        Self::of(file).unwrap_or_else(|| Self::of_content(bytes))
    }

    pub(super) fn of_content(bytes: &[u8]) -> Self {
        Self::plain(Version::of_content(bytes))
    }

    /// All that is known of a version nobody numbered.
    pub(super) fn plain(version: Version) -> Self {
        let mut history = History::default();
        history.add(&version);
        Self {
            version,
            history,
            person: String::new(),
            computer: String::new(),
            at: 0,
        }
    }

    /// Writes it into `file`.
    pub fn put(&self, file: &mut SueFile) {
        // Properties this Sue cannot read stay as they are; the file then
        // counts as one without a number.
        let Ok(mut meta) = file.meta() else {
            return;
        };
        meta.set(VERSION, Value::Text(self.version.to_string()));
        meta.set(HISTORY, Value::Text(self.history.text()));
        meta.set(PERSON, Value::Text(self.person.clone()));
        meta.set(COMPUTER, Value::Text(self.computer.clone()));
        meta.set(AT, Value::Int(i64::try_from(self.at).unwrap_or(i64::MAX)));
        file.set_meta(&meta);
    }

    /// Takes it out of `file` again: a project saved elsewhere is no page
    /// of a shared folder.
    pub fn take_out(file: &mut SueFile) {
        let Ok(mut meta) = file.meta() else {
            return;
        };
        if meta.remove(VERSION).is_some() {
            for key in [HISTORY, PERSON, COMPUTER, AT, CARD] {
                meta.remove(key);
            }
            file.set_meta(&meta);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(by: &str, number: u32) -> Version {
        Version {
            by: by.repeat(16),
            number,
        }
    }

    #[test]
    fn versions_read_back_and_nothing_else_does() {
        let one = version("a", 7);
        assert_eq!(Version::parse(&one.to_string()), Some(one));
        for wrong in [
            "",
            "a-1",
            "aaaaaaaaaaaaaaaa-0",
            "aaaaaaaaaaaaaaaa",
            "gggggggggggggggg-1",
        ] {
            assert_eq!(Version::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn every_save_of_an_opening_has_its_own_number() {
        let (mut one, mut two) = (Session::begin(), Session::begin());
        assert_ne!(one.id, two.id);
        assert_ne!(one.next_version(), one.next_version());
        assert_ne!(one.next_version().by, two.next_version().by);
    }

    #[test]
    fn a_history_knows_what_it_was_made_from() {
        let mut ann = History::default();
        ann.add(&version("a", 3));
        let mut bob = ann.clone();
        bob.add(&version("b", 1));
        ann.add(&version("a", 4));
        assert!(bob.holds(&version("a", 2)) && !bob.holds(&version("a", 4)));
        assert!(!ann.holds_all(&bob) && !bob.holds_all(&ann), "side by side");
        ann.join(&bob);
        assert!(ann.holds_all(&bob) && ann.saves() == 5);
        assert_eq!(History::parse(&ann.text()), ann);
    }

    #[test]
    fn what_a_file_says_survives_the_file() {
        let mut history = History::default();
        history.add(&version("c", 2));
        let saved = Saved {
            version: version("c", 2),
            history,
            person: "Ann".to_owned(),
            computer: "STUDIO".to_owned(),
            at: 1_790_000_000,
        };
        let mut file = SueFile::new();
        file.set_meta(&Properties::new().with("other", true));
        saved.put(&mut file);
        let bytes = file.to_bytes();
        let mut file = SueFile::from_bytes(&bytes).unwrap();
        assert_eq!(Saved::of(&file), Some(saved.clone()));
        assert_eq!(Saved::of_opened(&file, &bytes), saved);
        Saved::take_out(&mut file);
        assert_eq!(Saved::of(&file), None);
        assert_eq!(file.meta().unwrap().get("other"), Some(&Value::Bool(true)));
        // Without a number, by its content.
        let plain = Saved::of_opened(&file, b"abc");
        assert_eq!(plain, Saved::of_opened(&SueFile::new(), b"abc"));
        assert!(plain.history.holds(&plain.version));
    }
}

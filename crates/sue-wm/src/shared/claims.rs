//! Who has a page open. Every Sue with a page of the folder open keeps a
//! small text file there and counts it up once a minute. A computer that
//! vanished stops counting, and its file means nothing any more: whether
//! one still counts is seen by the reader's own watch, so clocks that
//! disagree do not matter.

use std::collections::HashMap;
use std::time::Duration;

use sue_core::clock::Instant;

/// How often a Sue counts its file up.
pub const BEAT: Duration = Duration::from_secs(60);

/// How long a file may stand still before its computer counts as gone: a
/// few beats, and the time a cloud folder takes to bring them.
pub const GONE: Duration = Duration::from_secs(600);

/// One page open in one Sue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    /// The opening ([`super::Session::id`]).
    pub session: String,
    /// Who.
    pub person: String,
    /// On which computer.
    pub computer: String,
    /// The page's file name.
    pub page: String,
    /// When it was opened, and when the file was last counted up, by that
    /// computer's clock, in seconds since 1970.
    pub opened: u64,
    /// See [`Self::opened`].
    pub beat: u64,
    /// Counts up.
    pub count: u32,
}

impl Claim {
    /// How long the page has been open, in seconds: both ends are of one
    /// clock.
    #[must_use]
    pub fn open_for(&self) -> u64 {
        self.beat.saturating_sub(self.opened)
    }

    pub(super) fn text(&self) -> String {
        format!(
            "person {}\ncomputer {}\npage {}\nopened {}\nbeat {}\ncount {}\n",
            self.person, self.computer, self.page, self.opened, self.beat, self.count
        )
    }

    /// The claim in `text`; nothing for a file not whole yet.
    pub(super) fn read(session: &str, text: &str) -> Option<Self> {
        let find = |key: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix(' '))
        };
        // The last line ends with a line break, so half a number does not
        // pass for a whole one.
        text.ends_with('\n').then_some(())?;
        Some(Self {
            session: session.to_owned(),
            person: find("person")?.to_owned(),
            computer: find("computer")?.to_owned(),
            page: find("page").filter(|page| !page.is_empty())?.to_owned(),
            opened: find("opened")?.parse().ok()?,
            beat: find("beat")?.parse().ok()?,
            count: find("count")?.parse().ok()?,
        })
    }
}

/// A claim as it lay in the folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimSeen {
    /// The claim.
    pub claim: Claim,
    /// When its file changed, in seconds since 1970, if the folder tells.
    pub modified: Option<u64>,
}

/// Which claims still count up, as this Sue saw them.
#[derive(Debug, Default)]
pub struct Presence {
    /// The count last seen of each, and since when; no time for one that
    /// was old when it was first seen.
    seen: HashMap<String, (u32, Option<Instant>)>,
}

impl Presence {
    /// The claims of `found` whose Sue is there, at `now` by this
    /// computer's watch and `clock` by its clock (seconds since 1970).
    pub fn live(&mut self, found: &[ClaimSeen], now: Instant, clock: u64) -> Vec<Claim> {
        self.seen
            .retain(|session, _| found.iter().any(|seen| seen.claim.session == *session));
        let mut live = Vec::new();
        for ClaimSeen { claim, modified } in found {
            let entry = self.seen.get(&claim.session).copied();
            let since = match entry {
                Some((count, since)) if count == claim.count => since,
                // It counts, whatever its clock says.
                Some(_) => Some(now),
                // Never seen before: only its times can tell. A time to
                // come is a clock that is wrong, not an old file.
                None => {
                    let age = |then: u64| clock.saturating_sub(then);
                    let age = modified.map_or(u64::MAX, age).min(age(claim.beat));
                    (age < GONE.as_secs()).then_some(now)
                }
            };
            self.seen
                .insert(claim.session.clone(), (claim.count, since));
            if since.is_some_and(|since| now.saturating_duration_since(since) < GONE) {
                live.push(claim.clone());
            }
        }
        live
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    fn claim(count: u32, beat: u64) -> ClaimSeen {
        ClaimSeen {
            claim: Claim {
                session: "0123456789abcdef".to_owned(),
                person: "Ann Lee".to_owned(),
                computer: "STUDIO PC".to_owned(),
                page: "Page 003.sue".to_owned(),
                opened: beat - 500,
                beat,
                count,
            },
            modified: Some(beat),
        }
    }

    #[test]
    fn a_claim_reads_back_and_half_a_one_does_not() {
        let whole = claim(12, 40 * DAY).claim;
        let text = whole.text();
        assert_eq!(Claim::read(&whole.session, &text), Some(whole.clone()));
        for cut in 0..text.len() {
            assert_eq!(Claim::read(&whole.session, &text[..cut]), None, "{cut}");
        }
        assert_eq!(whole.open_for(), 500);
    }

    #[test]
    fn a_claim_that_stops_counting_goes_stale_by_itself() {
        let mut presence = Presence::default();
        let start = Instant::now();
        let clock = 100 * DAY;
        assert_eq!(presence.live(&[claim(1, clock)], start, clock).len(), 1);
        // It counts on.
        let later = start + Duration::from_secs(500);
        assert_eq!(presence.live(&[claim(9, clock)], later, clock).len(), 1);
        // The computer vanished.
        let still = later + GONE - Duration::from_secs(1);
        assert_eq!(presence.live(&[claim(9, clock)], still, clock).len(), 1);
        let gone = later + GONE;
        assert_eq!(presence.live(&[claim(9, clock)], gone, clock).len(), 0);
        // And is back.
        let back = gone + Duration::from_secs(5);
        assert_eq!(presence.live(&[claim(10, clock)], back, clock).len(), 1);
    }

    #[test]
    fn clocks_hours_apart_neither_hide_a_person_nor_keep_a_ghost() {
        let start = Instant::now();
        let clock = 100 * DAY;
        for theirs in [clock - 5 * 3_600, clock + 5 * 3_600, clock + 400 * DAY] {
            let mut presence = Presence::default();
            // At the first look an early clock may pass for an old file,
            // and the next beat puts that right.
            presence.live(&[claim(1, theirs)], start, clock);
            let next = start + BEAT;
            assert_eq!(
                presence.live(&[claim(2, theirs + 60)], next, clock).len(),
                1
            );
            let gone = next + GONE;
            assert_eq!(
                presence.live(&[claim(2, theirs + 60)], gone, clock).len(),
                0
            );
        }
        // An old file from a computer long gone is no person from the start.
        let mut presence = Presence::default();
        assert!(
            presence
                .live(&[claim(3, clock - DAY)], start, clock)
                .is_empty()
        );
    }
}

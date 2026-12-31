//! The look a Sue takes at a shared folder once a minute: who has a page
//! open, and what became of the pages.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sue_core::clock::Instant;

use super::{BEAT, Claim, Look, Me, Page, Presence, SharedFolder, Version};

/// How long a version may be astray before it is put right: until then a
/// cloud folder may bring the rest by itself.
const SETTLED: Duration = Duration::from_secs(2 * BEAT.as_secs());

/// What this Sue saw in the folder so far.
#[derive(Debug, Default)]
pub struct Watch {
    presence: Presence,
    /// The versions found astray, by the page's name, and since when.
    astray: HashMap<(String, Version), Instant>,
}

/// A page as a round found it.
#[derive(Clone, Debug)]
pub struct PageSeen {
    /// The page.
    pub page: Page,
    /// What its versions say about it.
    pub look: Look,
    /// Who has it open now, this Sue not counted.
    pub open: Vec<Claim>,
}

/// The shared folder the open project is a page of, for a studio that
/// shows what else is in it.
#[derive(Clone, Debug)]
pub struct Pages {
    /// The page that is open here.
    pub open: PathBuf,
    /// Every page, in reading order.
    pub all: Vec<PageSeen>,
}

/// What a round found.
#[derive(Clone, Debug, Default)]
pub struct Round {
    /// The pages looked at, in reading order.
    pub pages: Vec<PageSeen>,
    /// Versions that got a file of their own: whose, and the file's name.
    pub beside: Vec<(String, String)>,
}

impl Watch {
    /// Who has the page at `path` open now, at `now` by this computer's
    /// watch. The same person on the same computer does not count: that is
    /// this Sue, or one that crashed.
    ///
    /// # Errors
    /// The file system's.
    pub fn others(
        &mut self,
        folder: &SharedFolder,
        path: &Path,
        me: &Me,
        now: Instant,
    ) -> std::io::Result<Vec<Claim>> {
        let live = self.presence.live(&folder.claims(me.clock)?, now, me.clock);
        Ok(on_page(&live, path, me))
    }
}

/// The claims of others in `claims` on the page at `path`.
fn on_page(claims: &[Claim], path: &Path, me: &Me) -> Vec<Claim> {
    claims
        .iter()
        .filter(|claim| path.file_name().is_some_and(|name| *name == *claim.page))
        .filter(|claim| (&claim.person, &claim.computer) != (&me.person, &me.computer))
        .cloned()
        .collect()
}

impl SharedFolder {
    /// One round of the person `me`: looks at the page `only`, or at every
    /// page. `now` is this computer's watch.
    ///
    /// # Errors
    /// The file system's, such as a drive that is not there.
    pub fn round(
        &self,
        watch: &mut Watch,
        me: &Me,
        only: Option<&Path>,
        now: Instant,
    ) -> std::io::Result<Round> {
        let claims = watch.presence.live(&self.claims(me.clock)?, now, me.clock);
        let versions = self.versions()?;
        let mut round = Round::default();
        for page in self.pages_at(only)? {
            let mut look = self.look(&versions, &page.path);
            let astray: Vec<&Version> = look
                .newer
                .iter()
                .chain(&look.apart)
                .map(|saved| &saved.version)
                .collect();
            watch
                .astray
                .retain(|(name, version), _| *name != page.name || astray.contains(&version));
            let mut due = Vec::new();
            for version in astray {
                let key = (page.name.clone(), version.clone());
                let since = *watch.astray.entry(key).or_insert(now);
                if now.saturating_duration_since(since) >= SETTLED {
                    due.push(version.clone());
                }
            }
            if !due.is_empty() {
                let made = self.mend(&page.path, &look, &|version| due.contains(version))?;
                round.beside.extend(made);
                look = self.look(&self.versions()?, &page.path);
            }
            let open = on_page(&claims, &page.path, me);
            round.pages.push(PageSeen { page, look, open });
        }
        Ok(round)
    }
}

//! One report for PDF export and the pages selected in Print. Work on
//! the page in view first, then check the others in short passes.

mod checks;
mod preview;
mod text;
mod view;

#[cfg(test)]
mod tests;

use std::time::Duration;

use sue_core::{Arena, EntityId, clock::Instant};
use sue_model::picture;
use sue_wm::{AppletContext, fonts};

use super::Dialog;
use crate::pages::publishing::PageSpec;
use crate::print::PrintSettings;
use crate::story;
use crate::studio::SuePaint;
use checks::{Finding, Page};
pub(super) use text::{canvas_bounds, visible_text};
pub(super) use view::print_report;

#[derive(Clone, Debug)]
pub(crate) struct Preflight {
    source: EntityId,
    revision: u64,
    all: bool,
    pages: Vec<Page>,
    reference: Option<(usize, PageSpec)>,
    selected: usize,
    issue: usize,
    scanned: usize,
    waiting: bool,
    target: f64,
    placement: Option<(Option<PrintSettings>, u32)>,
    preview: Option<preview::Preview>,
}

impl SuePaint {
    pub(crate) fn open_preflight(&mut self, arena: &Arena) {
        if let Some(id) = self.picture() {
            self.dialog = Some(Dialog::Preflight(Box::new(Preflight::new(arena, id, true))));
        }
    }
}

impl Preflight {
    /// Looks at a little more of the book each time it is called, for the
    /// list of another dialog: what was found so far with the page it is
    /// about, and whether that is all.
    pub(crate) fn listed(&mut self, arena: &Arena) -> (Vec<(EntityId, String)>, bool) {
        // That dialog measures the resolution at its own size.
        self.target = 0.0;
        self.advance(arena, None);
        let found = self
            .pages
            .iter()
            .flat_map(|page| {
                page.findings
                    .iter()
                    .map(|finding| (page.id, finding.message.clone()))
            })
            .collect();
        (found, self.ready())
    }

    pub(crate) fn new(arena: &Arena, source: EntityId, all: bool) -> Self {
        let ids = story::story_of(arena, source)
            .map(|book| story::pages(arena, book))
            .filter(|pages| pages.contains(&source))
            .unwrap_or_else(|| vec![source]);
        let numbers = story::numbers(arena, &ids);
        let pages: Vec<_> = ids
            .into_iter()
            .zip(numbers)
            .enumerate()
            .filter(|(_, (id, _))| all || *id == source)
            .map(|(index, (id, numbers))| Page::new(id, index, numbers))
            .collect();
        let selected = pages
            .iter()
            .position(|p| p.id == source)
            .unwrap_or_default();
        let reference = pages.iter().find_map(|p| {
            if story::is_spread(arena, p.id) {
                return None;
            }
            Some((p.number, PageSpec::read(arena, p.id)?))
        });
        Self {
            source,
            revision: arena.revision(),
            all,
            pages,
            reference,
            selected,
            issue: 0,
            scanned: 0,
            waiting: false,
            target: 300.,
            placement: None,
            preview: None,
        }
    }

    fn select(&mut self, index: usize) {
        if index != self.selected && index < self.pages.len() {
            self.selected = index;
            self.issue = 0;
        }
    }

    fn page(&self) -> &Page {
        &self.pages[self.selected]
    }

    fn finding(&self) -> Option<&Finding> {
        self.page().findings.get(self.issue)
    }

    fn advance(&mut self, arena: &Arena, print: Option<PrintSettings>) {
        let all = print.is_none_or(|p| p.all_pages);
        if self.revision != arena.revision() || self.all != all || (self.waiting && fonts::ready())
        {
            let previous = self.page().id;
            let target = self.target;
            *self = Self::new(arena, self.source, all);
            self.target = target;
            if let Some(index) = self.pages.iter().position(|p| p.id == previous) {
                self.select(index);
            }
        }
        let target = self.target.round() as u32;
        if self.placement != Some((print, target)) {
            for page in self.pages.iter_mut().filter(|p| p.checked) {
                page.place(print, target);
            }
            self.placement = Some((print, target));
        }
        let started = Instant::now();
        let mut check = |page: &mut Page| {
            if !page.checked {
                self.waiting |= page.check(arena, self.reference);
                page.place(print, target);
            }
        };
        check(&mut self.pages[self.selected]);
        while self.scanned < self.pages.len() && started.elapsed() < Duration::from_millis(4) {
            check(&mut self.pages[self.scanned]);
            self.scanned += 1;
        }
        self.issue = self.issue.min(self.page().findings.len().saturating_sub(1));
    }

    fn ready(&self) -> bool {
        self.scanned == self.pages.len() && !self.waiting
    }

    /// Walk every issue on the current page before advancing to another
    /// page. Skip pages with no issues and wrap around either end.
    fn step(&mut self, forward: bool) {
        if forward && self.issue + 1 < self.page().findings.len() {
            self.issue += 1;
            return;
        }
        if !forward && self.issue > 0 {
            self.issue -= 1;
            return;
        }
        let len = self.pages.len();
        for step in 1..=len {
            let i = (self.selected + if forward { step } else { len - step }) % len;
            let count = self.pages[i].findings.len();
            if count > 0 {
                self.selected = i;
                self.issue = if forward { 0 } else { count - 1 };
                return;
            }
        }
    }

    fn reveal(&self, paint: &mut SuePaint, cx: &mut AppletContext<'_>) {
        let page = self.page();
        let arena = &cx.world.arena;
        if arena
            .get_by_id(page.id)
            .ok()
            .and_then(picture::size)
            .is_none()
        {
            return;
        }
        let layer = self
            .finding()
            .and_then(|finding| finding.layer)
            .filter(|id| picture::picture_of(arena, *id) == Some(page.id));
        paint.go_to_page(cx, page.id);
        if let Some(view) = &mut paint.page_view {
            if view.docked {
                view.chosen = page.index;
                view.dragging = None;
            } else {
                paint.page_view = None;
            }
        }
        if let Some(id) = layer
            && let Some(doc) = paint.doc_mut()
            && doc.picture == page.id
        {
            doc.layer = Some(id);
            doc.picked.clear();
            doc.mask_edit = false;
        }
    }
}

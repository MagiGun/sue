//! Story Editor. Words stay here as drafts until OK checks the layers
//! again and applies their edits in one transaction.

mod exchange;
mod styles;
mod view;

#[cfg(test)]
mod tests;

use sue_core::{Arena, CHILD, EntityId};
use sue_model::TextMarks;
use sue_type::raster::{Ruby, TextMeasure, measure_runs};
use sue_wm::AppletContext;

use crate::dialogs::Dialog;
use crate::lettering::{self, Lettering};
use crate::studio::SuePaint;
use crate::{doc, story};

#[derive(Clone, Debug)]
struct Entry {
    page: EntityId,
    number: usize,
    ordinal: usize,
    size: [u32; 2],
    layer: EntityId,
    revision: u64,
    offset: [i64; 2],
    locked: bool,
    hidden: bool,
    stale: bool,
    original: String,
    readings: Vec<Ruby>,
    marks: TextMarks,
    fit: Option<lettering::Fitted>,
    draft: Lettering,
    staged: Option<styles::Staged>,
    language: exchange::Language,
    /// Original position for the page map. Only the active layer and
    /// edited drafts need their outlines measured.
    original_box: Option<[f32; 4]>,
    measured: Option<TextMeasure>,
}

impl Entry {
    fn title(&self) -> String {
        tr!(
            "story-text-place",
            number = self.number,
            index = self.ordinal
        )
    }

    fn changed(&self) -> bool {
        self.staged.is_some() || self.words_changed()
    }

    fn words_changed(&self) -> bool {
        self.draft.content != self.original || self.language.switched()
    }

    fn updated(&mut self) {
        if !self.words_changed() {
            self.draft.ruby.clone_from(&self.readings);
            self.draft.marks.clone_from(&self.marks);
            self.draft.fit.clone_from(&self.fit);
        }
        self.measured = Some(measure_runs(&self.draft.spec(), &self.draft.runs()));
    }

    fn reset(&mut self) {
        self.language.reset();
        if let Some(staged) = self.staged.take() {
            staged.before.put(&mut self.draft);
        }
        self.draft.content.clone_from(&self.original);
        self.updated();
    }

    fn page_box(&self) -> Option<[f32; 4]> {
        let [x, y] = self.offset.map(|n| n as f32);
        let [x0, y0, x1, y1] = match self.measured {
            Some(measure) => measure.bounds?,
            None => self.original_box?,
        };
        Some([x0 + x, y0 + y, x1 + x, y1 + y])
    }

    fn clipped(&self) -> bool {
        let outside = |[x0, y0, x1, y1]: [f32; 4]| {
            x0 < 0.0 || y0 < 0.0 || x1 > self.size[0] as f32 || y1 > self.size[1] as f32
        };
        // Ink can leave either its layer's raster or the page it is on.
        self.measured.and_then(|m| m.bounds).is_some_and(outside)
            || self.page_box().is_some_and(outside)
    }

    fn needs_review(&self) -> bool {
        self.stale
            || self.lost_readings()
            || self.outgrew_fit()
            || self.clipped()
            || self
                .measured
                .is_some_and(|m| m.missing > 0 || m.bounds.is_none())
    }

    fn matches(&self, query: &str) -> usize {
        if query.is_empty() {
            0
        } else {
            self.draft.content.matches(query).count()
        }
    }

    fn valid(&self, arena: &Arena) -> bool {
        !self.locked
            && arena
                .relations()
                .get(self.page, CHILD, self.layer)
                .is_some()
            && arena
                .get_by_id(self.page)
                .ok()
                .and_then(sue_model::picture::size)
                == Some(self.size)
            && arena
                .get_by_id(self.layer)
                .is_ok_and(|entity| entity.revision() == self.revision)
            && !lettering::locked(arena, self.layer)
            && (self.staged.is_none() || self.same_source(arena))
    }
}

/// The Story Editor opens on the active layer, with a list in page and
/// layer order and a map of where each block appears.
#[derive(Clone, Debug)]
pub(crate) struct StoryEditor {
    story: Option<EntityId>,
    entries: Vec<Entry>,
    current: usize,
    reveal: bool,
    find: String,
    replacement: String,
    /// Undo the most recent replacement without discarding earlier typing.
    previous: Vec<(usize, Lettering)>,
    exchange: Option<Box<exchange::Exchange>>,
    styles: Option<Box<styles::Workshop>>,
}

impl StoryEditor {
    pub(crate) fn open(
        arena: &Arena,
        page: Option<EntityId>,
        layer: Option<EntityId>,
    ) -> Option<Self> {
        let active = page?;
        let story = story::story_of(arena, active);
        let pages = story.map_or_else(|| vec![active], |story| story::pages(arena, story));
        let mut entries = Vec::new();
        for (index, page) in pages.into_iter().enumerate() {
            let Some(size) = arena
                .get_by_id(page)
                .ok()
                .and_then(sue_model::picture::size)
            else {
                continue;
            };
            let mut ordinal = 0;
            for info in doc::layers(arena, page) {
                let Ok(entity) = arena.get_by_id(info.id) else {
                    continue;
                };
                let Some(draft) = Lettering::of(entity) else {
                    continue;
                };
                ordinal += 1;
                let hidden = !info.style.visible
                    || doc::folders_around(arena, info.id).iter().any(|id| {
                        arena
                            .get_by_id(*id)
                            .is_ok_and(|folder| !sue_model::picture::LayerStyle::of(folder).visible)
                    });
                entries.push(Entry {
                    page,
                    number: index + 1,
                    ordinal,
                    size,
                    layer: info.id,
                    revision: info.revision,
                    offset: info.style.offset,
                    locked: lettering::locked(arena, info.id),
                    hidden,
                    stale: false,
                    original: draft.content.clone(),
                    staged: None,
                    readings: draft.ruby.clone(),
                    marks: draft.marks.clone(),
                    fit: draft.fit.clone(),
                    language: exchange::Language::of(entity),
                    original_box: lettering::area_of(entity),
                    draft,
                    measured: None,
                });
            }
        }
        if entries.is_empty() {
            return None;
        }
        let current = entries
            .iter()
            .position(|row| Some(row.layer) == layer)
            .or_else(|| entries.iter().position(|row| row.page == active))
            .unwrap_or_default();
        let mut editor = Self {
            story,
            entries,
            current,
            reveal: true,
            find: String::new(),
            replacement: String::new(),
            previous: Vec::new(),
            exchange: None,
            styles: None,
        };
        editor.select(current);
        Some(editor)
    }

    fn select(&mut self, at: usize) {
        self.current = at;
        self.reveal = true;
        let row = &mut self.entries[at];
        if row.measured.is_none() {
            row.updated();
        }
    }

    /// With no query, navigate every layer. With a query, wrap from
    /// the last matching layer to the first (and vice versa).
    fn navigate(&mut self, backwards: bool) {
        let len = self.entries.len();
        for distance in 1..=len {
            let delta = if backwards { len - distance } else { distance };
            let at = (self.current + delta) % len;
            if self.entries[at].draft.content.contains(&self.find) {
                self.select(at);
                break;
            }
        }
    }

    fn replace(&mut self, all: bool) {
        if self.find.is_empty() || self.find == self.replacement {
            return;
        }
        let mut previous = Vec::new();
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if entry.locked
                || (!all && index != self.current)
                || !entry.draft.content.contains(&self.find)
            {
                continue;
            }
            previous.push((index, entry.draft.clone()));
            entry.draft.replace_words(&self.find, &self.replacement);
            entry.updated();
        }
        if let Some(&(first, ..)) = previous.first() {
            if !previous.iter().any(|(index, ..)| *index == self.current) {
                self.select(first);
            }
            self.previous = previous;
        }
    }

    fn undo_replacement(&mut self) {
        for (at, words) in self.previous.drain(..) {
            let row = &mut self.entries[at];
            row.draft.content = words.content;
            row.draft.ruby = words.ruby;
            row.draft.marks = words.marks;
            row.draft.fit = words.fit;
            row.updated();
        }
    }

    /// Refuse the entire batch if even one changed layer no longer has
    /// the identity, geometry and permissions it had when opened.
    fn edits(&self, arena: &Arena) -> Result<Option<doc::Edit>, usize> {
        let changed = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, row)| row.changed());
        for (index, entry) in changed.clone() {
            if !entry.valid(arena)
                || story::story_of(arena, entry.page) != self.story
                || !entry.fit_valid(arena)
            {
                return Err(index);
            }
        }
        let mut edit = doc::Edit::new(tr!("story-editor"));
        let mut any = false;
        for (index, entry) in changed {
            let [width, height] = entry.size;
            let step =
                lettering::retext(arena, entry.layer, &entry.draft, width, height).ok_or(index)?;
            edit = edit.then(step);
            edit = entry.keep_language(edit);
            any = true;
        }
        Ok(any.then_some(edit))
    }
}

impl SuePaint {
    pub(in crate::dialogs) fn story_editor_ok(
        &mut self,
        cx: &mut AppletContext<'_>,
        mut editor: Box<StoryEditor>,
    ) {
        // The preview can only stage changes in this editor. The next OK
        // in the proofreading view commits all reviewed drafts together.
        if let Some(mut styles) = editor.styles.take() {
            if let Err(message) = styles.stage(&mut editor, &cx.world.arena) {
                styles.notice = Some(message);
                editor.styles = Some(styles);
            }
            self.dialog = Some(Dialog::StoryEditor(editor));
            return;
        }
        // Moving out of a language preview never applies anything to the
        // pages. Only the main proofreader can commit a reviewed draft.
        if editor.exchange.take().is_some() {
            self.dialog = Some(Dialog::StoryEditor(editor));
            return;
        }
        match editor.edits(&cx.world.arena) {
            Ok(None) => return,
            Ok(Some(edit)) => {
                if Self::apply(cx, edit) {
                    return;
                }
            }
            Err(at) => {
                if editor.entries[at].valid(&cx.world.arena)
                    && !editor.entries[at].fit_valid(&cx.world.arena)
                {
                    editor.select(at);
                    editor.lettering(cx);
                    if let Some(styles) = editor.styles.as_mut() {
                        styles.notice = Some(tr!("lettering-changed"));
                    }
                    self.dialog = Some(Dialog::StoryEditor(editor));
                    return;
                }
                editor.entries[at].stale = true;
                editor.entries[at].locked = true;
                editor.previous.clear();
                editor.select(at);
            }
        }
        self.dialog = Some(Dialog::StoryEditor(editor));
    }
}

//! Review the selected layer's actual typography and optionally shrink it.
//! A stage changes only Story Editor's draft. Its ordinary checked edit
//! writes the text, language, typography and new pixels in one undo step.

mod fit;
mod shelf;
#[cfg(test)]
mod tests;
mod view;

use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

use super::{Entry, Lettering, StoryEditor};
use crate::lettering::Look;
use fit::{Review, Target};
use shelf::Shelf;

#[derive(Clone, Debug)]
pub(super) struct Staged {
    pub before: Look,
    fit: Option<Target>,
}

impl Entry {
    pub(super) fn outgrew_fit(&self) -> bool {
        self.staged
            .as_ref()
            .and_then(|s| s.fit)
            .is_some_and(|target| {
                let room = target.frame(self);
                self.measured
                    .and_then(|m| m.bounds)
                    .is_none_or(|bounds| !room.contains_rect(fit::rect(bounds)))
            })
    }

    /// Revision checks cover normal edits. A reload can also replace
    /// the source under an otherwise identical id and revision.
    pub(super) fn same_source(&self, arena: &Arena) -> bool {
        let Ok(layer) = arena.get_by_id(self.layer) else {
            return false;
        };
        let Some(text) = Lettering::of(layer) else {
            return false;
        };
        let before = self
            .staged
            .as_ref()
            .map_or_else(|| Look::of(&self.draft), |s| s.before.clone());
        text.content == self.original
            && text.ruby == self.readings
            && text.marks == self.marks
            && text.at == self.draft.at
            && text.path == self.draft.path
            && Look::of(&text) == before
            && sue_model::picture::LayerStyle::of(layer).offset == self.offset
    }

    /// A later word or translation edit may invalidate a staged fit.
    /// Check the submitted size as-is. Never quietly shrink it again.
    pub(super) fn fit_valid(&self, arena: &Arena) -> bool {
        let Some(mut target) = self.staged.as_ref().and_then(|s| s.fit) else {
            return true;
        };
        target.shrink = false;
        target.matches(arena, self) && fit::review(self, &self.draft, target).safe(true)
    }
}

impl StoryEditor {
    pub(crate) fn lettering(&mut self, cx: &AppletContext<'_>) {
        let folder = crate::colorsets::folder(cx);
        let shelf = Shelf::load(folder.as_deref());
        let mut workshop = Workshop::new(&self.entries[self.current], &cx.world.arena);
        match shelf {
            Ok(presets) => workshop.shelf = presets,
            Err(message) => workshop.notice = Some(message),
        }
        self.styles = Some(Box::new(workshop));
    }
}

#[derive(Clone, Debug)]
pub(super) struct Workshop {
    layer: EntityId,
    source: Lettering,
    look: Look,
    target: Target,
    shelf: Shelf,
    selected: usize,
    name: String,
    keep_ink: bool,
    removing: bool,
    pub notice: Option<String>,
    proof: Option<view::Proof>,
}

impl Workshop {
    fn new(entry: &Entry, arena: &Arena) -> Self {
        let mut target = Target::new(arena, entry);
        if let Some(saved) = entry.staged.as_ref().and_then(|s| s.fit) {
            target.shrink = true;
            target.size = saved.size;
            target.minimum = saved.minimum;
            target.padding = saved.padding;
            target.use_balloon &= saved.use_balloon;
        }
        Self {
            layer: entry.layer,
            source: entry.draft.clone(),
            look: Look::of(&entry.draft),
            target,
            shelf: Shelf::default(),
            selected: 0,
            name: String::new(),
            keep_ink: false,
            removing: false,
            notice: None,
            proof: None,
        }
    }

    fn select(&mut self, selected: usize) {
        self.selected = selected;
        self.look = if selected == 0 {
            Look::of(&self.source)
        } else {
            self.shelf.0[selected - 1].1.clone()
        };
        self.removing = false;
        self.notice = None;
        self.proof = None;
    }

    fn proposed(&self, entry: &Entry) -> (Lettering, Review) {
        let mut draft = self.source.clone();
        self.look.put(&mut draft);
        // The anchor convention belongs to the destination, as do the
        // writing direction, curve, line breaks and pronunciation guides.
        draft.center = self.source.center;
        draft.vertical = self.source.vertical;
        if self.keep_ink {
            draft.rgb = self.source.rgb;
        }
        let result = fit::review(entry, &draft, self.target);
        draft.size = result.size;
        (draft, result)
    }

    pub(super) fn stage(&self, editor: &mut StoryEditor, arena: &Arena) -> Result<(), String> {
        let entry = &mut editor.entries[editor.current];
        if entry.locked {
            return Err(tr!("story-text-protected"));
        }
        if entry.layer != self.layer
            || self.source != entry.draft
            || !entry.valid(arena)
            || !entry.same_source(arena)
            || crate::story::story_of(arena, entry.page) != editor.story
            || (self.target.shrink
                && (!self.target.matches(arena, entry) || !self.source.path.is_empty()))
        {
            return Err(tr!("lettering-changed"));
        }
        let (draft, result) = self.proposed(entry);
        if !result.safe(self.target.shrink) {
            return Err(tr!("lettering-check-preview"));
        }
        let before = entry
            .staged
            .as_ref()
            .map_or_else(|| Look::of(&self.source), |s| s.before.clone());
        let proposed = Look::of(&draft);
        entry.staged = (before != proposed).then_some(Staged {
            before,
            fit: self.target.shrink.then_some(self.target),
        });
        proposed.put(&mut entry.draft);
        entry.updated();
        Ok(())
    }
}

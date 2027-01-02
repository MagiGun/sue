//! Undoing a transform puts the selection back that went with it, and
//! redoing it takes the selection along again. A selection made since then
//! stays: the steps only know the history it was moved in.

use std::sync::{Arc, Mutex, PoisonError, Weak};

use sue_core::{Arena, ReversibleTransaction, TxnError};
use sue_model::picture;

use crate::select::Selection;
use crate::studio::Doc;

/// The selection a step of undo went to last, until the document takes it.
type Gone = Mutex<Option<End>>;

/// A selection as it was at one end of a step.
#[derive(Clone, Debug)]
struct End(Option<Selection>);

/// Ties a document's selection to the steps that moved it. A selection
/// chosen anew gets a new one ([`Doc::set_selection`]).
#[derive(Debug, Default)]
pub(crate) struct SelectionHistory(Option<Arc<Gone>>);

/// The selection's part in the step of a transform.
pub(super) struct MoveSelection {
    owner: Weak<Gone>,
    before: End,
    after: End,
    label: String,
}

impl MoveSelection {
    fn goes(&self, to: &End) {
        if let Some(owner) = self.owner.upgrade() {
            *owner.lock().unwrap_or_else(PoisonError::into_inner) = Some(to.clone());
        }
    }
}

impl ReversibleTransaction<Arena> for MoveSelection {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        self.goes(&self.after);
        Ok(())
    }

    fn revert(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        self.goes(&self.before);
        Ok(())
    }

    fn held(&self) -> usize {
        let ends = [&self.before, &self.after].into_iter();
        ends.filter_map(|End(selection)| selection.as_ref())
            .map(Selection::kept_bytes)
            .sum()
    }
}

impl Doc {
    /// Replaces the selection by it where a transform put it. What it gives
    /// goes into the step of the transform; `None` when it stays the same.
    pub(super) fn move_selection(
        &mut self,
        moved: Option<Selection>,
        label: &str,
    ) -> Option<MoveSelection> {
        if self.selection == moved {
            return None;
        }
        let before = End(self.selection.clone());
        self.replace_selection(moved);
        let owner = self.selection_history.0.get_or_insert_with(Arc::default);
        Some(MoveSelection {
            owner: Arc::downgrade(owner),
            before,
            after: End(self.selection.clone()),
            label: label.to_owned(),
        })
    }

    /// Takes the selection undo or redo went to since the last time.
    pub(crate) fn follow_selection(&mut self, arena: &Arena) {
        let Some(owner) = &self.selection_history.0 else {
            return;
        };
        let gone = owner.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(End(selection)) = gone else {
            return;
        };
        let size = arena.get_by_id(self.picture).ok().and_then(picture::size);
        if (selection.as_ref()).is_none_or(|selection| Some(selection.size()) == size) {
            self.replace_selection(selection);
        }
    }
}

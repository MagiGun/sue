//! Keep a moved selection in the same undo step as the transformed pixels.
//! A document can replace its lasso independently of undo. The old edit
//! only owns a weak reference so it cannot overwrite a later selection.

use std::sync::{Arc, Mutex, Weak};

use sue_core::{Arena, ReversibleTransaction, TxnError};

use crate::select::{Selection, SelectionDelta};
use crate::studio::{Doc, SuePaint};

type Pending = Mutex<Vec<Arc<SelectionDelta>>>;

#[derive(Debug, Default)]
pub(crate) struct SelectionHistory(Option<Arc<Pending>>);

pub(super) struct MoveSelection {
    owner: Weak<Pending>,
    change: Arc<SelectionDelta>,
    label: String,
}

impl MoveSelection {
    fn queue(&self) {
        if let Some(owner) = self.owner.upgrade()
            && let Ok(mut moves) = owner.lock()
        {
            moves.push(Arc::clone(&self.change));
        }
    }
}

impl ReversibleTransaction<Arena> for MoveSelection {
    fn label(&self) -> String {
        self.label.clone()
    }

    fn apply(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        self.queue();
        Ok(())
    }

    fn revert(&mut self, _: &mut Arena) -> Result<(), TxnError> {
        self.queue();
        Ok(())
    }
}

impl Doc {
    /// Called while composing the artwork transaction. The editor already
    /// knows the destination, so only history navigation queues work.
    pub(super) fn move_lasso(
        &mut self,
        moved: Option<Selection>,
        label: &str,
    ) -> Option<MoveSelection> {
        let change = SelectionDelta::between(self.selection.as_ref()?, moved.as_ref())?;
        let owner = self.selection_history.0.get_or_insert_with(Arc::default);
        let step = MoveSelection {
            owner: Arc::downgrade(owner),
            change: Arc::new(change),
            label: label.to_owned(),
        };
        self.replace_selection(moved);
        Some(step)
    }

    pub(crate) fn follow_lasso(&mut self, arena: &Arena) {
        let Some(owner) = self.selection_history.0.as_ref() else {
            return;
        };
        let pending = owner
            .lock()
            .ok()
            .map(|mut moves| std::mem::take(&mut *moves));
        let Some(moves) = pending.filter(|m| !m.is_empty()) else {
            return;
        };
        let Some(size) = arena
            .get_by_id(self.picture)
            .ok()
            .and_then(sue_model::picture::size)
        else {
            return;
        };
        for change in moves {
            let Some(next) = change.other(self.selection.as_ref(), size) else {
                self.selection_history = SelectionHistory::default();
                return;
            };
            self.replace_selection(Some(next));
        }
    }
}

impl SuePaint {
    pub(crate) fn follow_lasso(&mut self, arena: &Arena) {
        if let Some(doc) = self.doc_mut() {
            doc.follow_lasso(arena);
        }
    }
}

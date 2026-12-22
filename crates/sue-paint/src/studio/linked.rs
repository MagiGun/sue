//! Project-local artwork links. The clipboard stores only a stable source
//! id. Pasting and changing links touch only the destination history.

use sue_core::{Arena, EntityId};
use sue_model::picture;
use sue_wm::AppletContext;

use super::SuePaint;
use crate::doc::linked;

impl SuePaint {
    pub(crate) fn copied_source(&self, arena: &Arena) -> Option<EntityId> {
        self.copied_artwork
            .filter(|id| linked::artwork(arena, *id).is_some())
    }

    pub(crate) fn copy_layer_link(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some(id) = self
            .layer()
            .filter(|id| linked::artwork(arena, *id).is_some())
        else {
            cx.fail(tr!("linked-source-invalid"));
            return;
        };
        self.copied_artwork = Some(id);
        if let Ok(entity) = arena.get_by_id(id) {
            cx.notify(tr!("linked-copied", name = entity.name()));
        }
    }

    fn choose_artwork(&mut self, id: EntityId) {
        if let Some(doc) = self.doc_mut() {
            doc.layer = Some(id);
            doc.picked.clear();
            doc.mask_edit = false;
        }
        self.layer_palette.reveal = Some(id);
        self.layer_palette.search = None;
    }

    pub(crate) fn paste_layer_link(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some(picture) = self.picture() else {
            cx.fail(tr!("open-make-canvas-first"));
            return;
        };
        let Some(from) = self.copied_source(arena) else {
            cx.fail(tr!("linked-copy-first"));
            return;
        };
        match linked::paste(arena, picture, self.layer(), from) {
            Ok((edit, id)) => {
                if Self::apply(cx, edit) {
                    self.choose_artwork(id);
                    cx.notify(tr!("linked-pasted"));
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    pub(crate) fn show_link_source(&mut self, cx: &mut AppletContext<'_>) {
        let arena = &cx.world.arena;
        let Some(source) = self
            .layer()
            .and_then(|id| linked::source(arena, id))
            .filter(|id| linked::artwork(arena, *id).is_some())
        else {
            cx.fail(tr!("linked-missing"));
            return;
        };
        if let Some(picture) = picture::picture_of(arena, source) {
            self.activate(arena, picture);
            self.choose_artwork(source);
        }
    }

    pub(crate) fn change_layer_link(&mut self, cx: &mut AppletContext<'_>, detach: bool) {
        let Some(id) = self.layer() else {
            return;
        };
        let to = if detach {
            None
        } else if let Some(source) = self.copied_source(&cx.world.arena) {
            Some(source)
        } else {
            cx.fail(tr!("linked-copy-first"));
            return;
        };
        match linked::reconnect(&cx.world.arena, id, to) {
            Ok(edit) => {
                if Self::apply(cx, edit) {
                    cx.notify(if detach {
                        tr!("linked-detached")
                    } else {
                        tr!("linked-reconnected")
                    });
                }
            }
            Err(error) => cx.fail(error),
        }
    }
}

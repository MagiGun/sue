//! Resolve the selected shot only on activation. Picking a bookmark
//! from the list or typing a name never changes the camera by itself.
use super::{SuePaint, world};
use crate::anim;
use crate::panels::tool_property::world::shots::Request;
use sue_core::EntityId;
use sue_wm::AppletContext;
use world::shots;

impl SuePaint {
    pub(super) fn apply_shot(
        &mut self,
        cx: &mut AppletContext<'_>,
        world: EntityId,
        request: Request,
    ) {
        let arena = &cx.world.arena;
        if let Request::Jump(forward) = request {
            let frame = self.world_frame();
            let keys = shots::key_frames(arena, world);
            let next = if forward {
                keys.iter().find(|&&f| f > frame)
            } else {
                keys.iter().rev().find(|&&f| f < frame)
            };
            if let Some(&index) = next {
                self.go_to_frame(arena, i64::from(index));
            }
            return;
        }
        let now = self.timeline_time_3d(arena);
        let Some(view) = self.view3d_now(arena, world) else {
            return;
        };
        let library = &self.extras.world.shots;
        let result = (|| {
            let list = shots::list(arena, world)?;
            let name = library.text.trim();
            let name = if request == Request::Remember && name.is_empty() {
                (1..=shots::MAX_SHOTS + 1)
                    .map(|number| tr!("world-shots-number", number = number))
                    .find(|s| list.iter().all(|v| v.name != *s))
                    .ok_or_else(|| tr!("world-shot-full"))?
            } else {
                name.to_owned()
            };
            Ok::<_, String>(match request {
                Request::Remember => (
                    shots::remember(arena, world, &name, &view)?,
                    Some(list.len()),
                ),
                Request::Replace(index) => {
                    (shots::replace(arena, world, index, &view)?, Some(index))
                }
                Request::Rename(index) => (shots::rename(arena, world, index, &name)?, Some(index)),
                Request::Delete(index) => (
                    shots::delete(arena, world, index)?,
                    Some(index.saturating_sub(1)),
                ),
                Request::Recall(index) => (
                    shots::recall(arena, world, index, now, library.ease())?,
                    None,
                ),
                Request::Cut(index) => {
                    let t = now.ok_or_else(|| tr!("world-shot-frame"))?;
                    let shot = list.get(index).ok_or_else(|| tr!("world-shot-missing"))?;
                    (shots::cut(arena, world, t, &shot.view(view))?, None)
                }
                Request::Jump(_) => return Err(tr!("world-shot-frame")),
            })
        })();
        let (edit, selected) = match result {
            Ok(done) => done,
            Err(message) => return cx.fail(message),
        };
        if Self::apply(cx, edit) {
            if let Some(index) = selected {
                self.extras.world.shots.saved(index);
            } else {
                self.extras.world.back = None;
                if let Some(pic) = self.picture()
                    && let Some(row) = anim::timeline(&cx.world.arena, pic)
                        .and_then(|seq| anim::setup::track_of_layer(seq, world))
                    && let Some(doc) = self.doc_mut()
                {
                    doc.track = row;
                }
            }
        }
    }
}

//! The Text tool and the picked text layer: Tool Property shows how the
//! layer is lettered, and what changes there letters its words anew
//! without typing into them.

use sue_core::EntityId;
use sue_wm::AppletContext;

use super::{Lettering, Look, TEXT};
use crate::studio::SuePaint;
use crate::tools::Tool;

/// The text layer Tool Property shows, as it was when it was read.
#[derive(Clone, Debug)]
pub(crate) struct Follow {
    /// The layer and its revision, and the tool and sub tool that show it.
    key: (EntityId, u64, usize, usize),
    look: Look,
}

impl SuePaint {
    /// With the Text tool and nothing being typed: reads the picked text
    /// layer into Tool Property when either is new, else letters the layer
    /// as Tool Property says now. A drag there is one undo step: the words
    /// are typed over quietly until it ends.
    pub(super) fn follow_text(&mut self, cx: &mut AppletContext<'_>) {
        let was = self.text_follow.take();
        if self.toolbox.tool() != Tool::Text || self.dialog.is_some() {
            return;
        }
        let Some((layer, revision, lettering)) = self
            .doc()
            .and_then(|doc| doc.layer)
            .and_then(|layer| cx.world.arena.get_by_id(layer).ok())
            .filter(|entity| entity.class() == TEXT)
            .and_then(|entity| Some((entity.id(), entity.revision(), Lettering::of(entity)?)))
        else {
            return;
        };
        let picked = self.toolbox.picked(Tool::Text);
        let key = (layer, revision, self.toolbox.current_slot(), picked);
        let now = self.text_look();
        if let Some(mut was) = was.filter(|was| was.key == key) {
            // A new drawing color is for what is drawn next.
            was.look.rgb = now.rgb;
            if was.look != now {
                self.begin_typing(cx, Some(layer), lettering, None);
                if let Some(typing) = &mut self.typing {
                    typing.quiet = true;
                    now.show(self.toolbox.current_mut());
                }
            } else {
                self.text_follow = Some(was);
            }
            return;
        }
        Look::of(&lettering).show(self.toolbox.current_mut());
        let look = self.text_look();
        self.text_follow = Some(Follow { key, look });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc;
    use sue_model::picture;

    /// A frame of the canvas with the primary button down or not.
    fn frame(paint: &mut SuePaint, cx: &mut AppletContext<'_>, ctx: &egui::Context, down: bool) {
        let input = egui::RawInput {
            events: vec![egui::Event::PointerButton {
                pos: egui::pos2(5.0, 5.0),
                button: egui::PointerButton::Primary,
                pressed: down,
                modifiers: egui::Modifiers::NONE,
            }],
            ..Default::default()
        };
        let output = ctx.run_ui(input, |ui| {
            let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 300.0));
            paint.typing_ui(ui, viewport, [80, 40], cx);
        });
        output.drop_without_applying_deltas();
    }

    #[test]
    fn tool_property_letters_the_picked_text_layer() {
        crate::canvas::with_test_layers(Vec::new(), |paint, cx, _| {
            let page = paint.picture().unwrap();
            let mut words = Lettering::new([3.0, 4.0], [1, 2, 3]);
            words.content = "Title".to_owned();
            words.size = 12.0;
            let layer = crate::lettering::text_layer(&words, 80, 40).unwrap();
            let title = layer.id();
            assert!(paint.land_layer(cx, layer).is_some());
            let of = |cx: &AppletContext<'_>| {
                Lettering::of(cx.world.arena.get_by_id(title).unwrap()).unwrap()
            };
            paint.toolbox.pick(Tool::Text);
            paint.toolbox.current_mut().tip.size = 48.0;
            let ctx = egui::Context::default();
            frame(paint, cx, &ctx, false);
            assert_eq!(paint.toolbox.current().tip.size, 12.0, "the layer's size");
            let depth = cx.history.depth();
            // Another drawing color is for the next words.
            paint.main = [200, 0, 0];
            frame(paint, cx, &ctx, false);
            assert_eq!((of(cx).rgb, cx.history.depth()), ([1, 2, 3], depth));
            // A drag over the size is one step, kept when it ends.
            for size in [14.0, 17.0, 20.0] {
                paint.toolbox.current_mut().tip.size = size;
                frame(paint, cx, &ctx, true);
                assert!(paint.typing.as_ref().is_some_and(|typing| typing.quiet));
            }
            assert_eq!(of(cx).size, 12.0);
            frame(paint, cx, &ctx, false);
            assert!(paint.typing.is_none());
            assert_eq!((of(cx).size, of(cx).rgb), (20.0, [1, 2, 3]));
            assert_eq!(cx.history.depth(), depth + 1);
            // Undone, Tool Property shows the size before.
            assert!(cx.undo(false).unwrap());
            frame(paint, cx, &ctx, false);
            assert_eq!(of(cx).size, 12.0);
            assert_eq!(paint.toolbox.current().tip.size, 12.0);
            // A locked layer stays as it is, and Tool Property with it.
            assert!(SuePaint::apply(cx, doc::set(title, picture::LOCKED, true)));
            frame(paint, cx, &ctx, false);
            paint.toolbox.current_mut().tip.size = 30.0;
            frame(paint, cx, &ctx, false);
            frame(paint, cx, &ctx, false);
            assert!(paint.typing.is_none());
            assert_eq!(of(cx).size, 12.0);
            assert_eq!(paint.toolbox.current().tip.size, 12.0);
            assert_eq!(paint.picture(), Some(page));
        });
    }
}

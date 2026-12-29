//! Map the AccessKit tree to the layers and scroll clips used for input.
//! A popup can escape its parent's clip, even inside the top modal.
use egui::{
    Context, Rect,
    accesskit::{Node, TreeUpdate},
    emath::TSTransform,
    pos2,
};
use std::collections::{HashMap, hash_map::Entry};

#[derive(Clone, Copy)]
struct Placement {
    clip: Rect,
    to_global: TSTransform,
}

impl Placement {
    fn bounds(self, node: &Node) -> Option<Rect> {
        // Response::widget_info uses the full local rect. Sue's segmented
        // controls also enlarge their touch targets. Keep only the visible
        // part of the named control, never the extra touch padding.
        let b = node.bounds()?;
        let rect = Rect::from_min_max(
            pos2(b.x0 as f32, b.y0 as f32),
            pos2(b.x1 as f32, b.y1 as f32),
        )
        .intersect(self.clip);
        rect.is_positive().then(|| self.to_global * rect)
    }
}

/// Accessible nodes with visible bounds and the tree's current focus.
/// The caller lists only named nodes with a positive rectangle.
pub(super) fn visible_nodes<'a>(
    ctx: &Context,
    update: &'a TreeUpdate,
) -> impl Iterator<Item = (&'a Node, Option<Rect>, bool)> {
    // prev_pass generated this very tree. Avoid calling back into the
    // context while the viewport or memory is locked.
    let mut layers: HashMap<_, _> = ctx.viewport(|v| {
        v.prev_pass
            .widgets
            .layer_ids()
            .map(|id| (id, None))
            .collect()
    });
    ctx.memory(|m| {
        let modal = m.top_modal_layer().is_some();
        for (&id, transform) in &mut layers {
            if !modal || m.allows_interaction(id) {
                *transform = Some(m.to_global.get(&id).copied().unwrap_or_default());
            }
        }
    });
    // None means the modal blocks this widget. Unknown nodes without a
    // widget ancestor still use their own AccessKit bounds.
    let mut widgets = HashMap::with_capacity(update.nodes.len());
    ctx.viewport(|v| {
        for (layer, group) in v.prev_pass.widgets.layers() {
            let transform = layers[layer];
            for w in group {
                widgets.insert(
                    w.id.accesskit_id(),
                    transform.map(|to_global| Placement {
                        clip: w.interact_rect,
                        to_global,
                    }),
                );
            }
        }
    });

    // Synthetic children such as text runs inherit the nearest widget's
    // placement. Never override a real widget (including popup contents).
    let mut children = HashMap::new();
    let mut pending = Vec::new();
    for (id, node) in &update.nodes {
        if node
            .children()
            .iter()
            .any(|child| !widgets.contains_key(child))
        {
            children.insert(*id, node.children());
            if let Some(&placement) = widgets.get(id) {
                pending.push((*id, placement));
            }
        }
    }
    while let Some((id, placement)) = pending.pop() {
        if let Some(ids) = children.remove(&id) {
            for &child in ids {
                if let Entry::Vacant(slot) = widgets.entry(child) {
                    slot.insert(placement);
                    pending.push((child, placement));
                }
            }
        }
    }

    let fallback = Some(Placement {
        clip: Rect::EVERYTHING,
        to_global: TSTransform::IDENTITY,
    });
    update.nodes.iter().filter_map(move |(id, node)| {
        let placement = widgets.get(id).copied().unwrap_or(fallback)?;
        Some((node, placement.bounds(node), *id == update.focus))
    })
}

#[cfg(test)]
mod tests {
    use super::super::readable_label;
    use super::*;
    use egui::{Id, Modal, Popup, RawInput, Role, ScrollArea, vec2};

    fn scene(ctx: &Context, depth: usize, popup: bool) -> TreeUpdate {
        ctx.enable_accesskit();
        let mut tree = None;
        // Let the areas finish measuring and settle into their stacking order.
        for _ in 0..3 {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(640., 480.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                ui.label("Canvas");
                let _ = ui.button("Zoom In");
                let _ = ui.button("Zoom In");
                for i in 0..depth {
                    Modal::new(Id::unique(("dialog", i))).show(ctx, |ui| {
                        ScrollArea::vertical().max_height(140.).show(ui, |ui| {
                            ui.label(format!("Dialog {i}"));
                            let anchor = ui.button("Zoom In");
                            let _ = ui.add_enabled(false, egui::Button::new("Apply"));
                            if popup && i + 1 == depth {
                                Popup::from_response(&anchor).open(true).show(|ui| {
                                    let _ = ui.button("Popup option");
                                });
                            }
                        });
                    });
                }
            });
            tree = output.platform_output.accesskit_update.take();
            output.drop_without_applying_deltas();
        }
        tree.unwrap()
    }

    fn names<'a>(ctx: &'a Context, tree: &'a TreeUpdate) -> Vec<&'a str> {
        visible_nodes(ctx, tree)
            .filter_map(|(node, _, _)| readable_label(node))
            .collect()
    }

    fn bounds(ctx: &Context, tree: &TreeUpdate, name: &str) -> Option<Rect> {
        visible_nodes(ctx, tree)
            .find(|(node, _, _)| readable_label(node) == Some(name))
            .and_then(|(_, bounds, _)| bounds)
    }

    #[test]
    fn clipped_segment_center_clicks_twos_instead_of_the_dialog_footer() {
        use egui::{Event, Modifiers, PointerButton, Sense, WidgetInfo};
        use sue_wm::ui::{Density, segmented};
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut rice = sue_rice::RiceSchema::new();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = sue_wm::Theme::from_rice(&rice);
        theme.apply(&ctx, None, None);
        // The 360 x 740 Generate Inbetweens dialog. Only a narrow strip
        // of the timing controls remains above the fixed footer.
        let clip = Rect::from_min_max(pos2(17., 69.), pos2(333., 671.));
        let strip = Rect::from_min_size(pos2(17., 664.40625), vec2(316., 44.));
        let footer = Rect::from_min_max(pos2(181., 679.), pos2(263., 723.));
        let small = Rect::from_min_size(pos2(20., 90.), vec2(16., 16.));
        let frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360., 740.))),
                events,
                ..Default::default()
            };
            let mut picked = None;
            let mut generated = false;
            let mut output = ctx.run_ui(input, |ui| {
                Density::Touch.scope(ui, |ui| {
                    ui.set_clip_rect(clip);
                    picked = segmented("cadence", &["Ones", "Twos", "Threes"], Some(0))
                        .full_width()
                        .show_at(ui, strip, &theme)
                        .picked;
                });
                let button = ui.interact(footer, Id::unique("generate"), Sense::click());
                button.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Generate"));
                generated = button.clicked();
                let padded = ui.interact(small.expand(14.), Id::unique("small"), Sense::click());
                padded
                    .with_new_rect(small)
                    .widget_info(|| WidgetInfo::labeled(Role::Button, true, "Small"));
            });
            let tree = output.platform_output.accesskit_update.take().unwrap();
            output.drop_without_applying_deltas();
            assert!(!generated);
            (tree, picked)
        };
        let (tree, _) = frame(vec![]);
        let twos = bounds(&ctx, &tree, "Twos").unwrap();
        assert_eq!((twos.top(), twos.bottom()), (strip.top(), clip.bottom()));
        assert!((twos.width() - strip.width() / 3.).abs() < 0.001);
        assert_eq!(bounds(&ctx, &tree, "Generate"), Some(footer));
        assert_eq!(bounds(&ctx, &tree, "Small"), Some(small));
        let pos = twos.center();
        let press = |pressed| Event::PointerButton {
            pos,
            pressed,
            button: PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        let _ = frame(vec![Event::PointerMoved(pos)]);
        let _ = frame(vec![press(true)]);
        assert_eq!(frame(vec![press(false)]).1, Some(1));
    }

    #[test]
    fn scroll_clips_labels_and_controls_before_mapping_to_viewport_points() {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let transform = TSTransform::new(vec2(27., 13.), 1.5);
        let mut expected = Rect::NOTHING;
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            ctx.set_transform_layer(ui.layer_id(), transform);
            ScrollArea::vertical().max_height(64.).show(ui, |ui| {
                let text = ui.label("Caption");
                expected = transform * text.interact_rect;
                ui.add_space(100.);
                ui.label("Offscreen note");
                let _ = ui.button("Hidden action");
            });
        });
        let tree = output.platform_output.accesskit_update.take().unwrap();
        output.drop_without_applying_deltas();
        assert!(expected.is_positive());
        assert_eq!(bounds(&ctx, &tree, "Caption"), Some(expected));
        assert_eq!(bounds(&ctx, &tree, "Offscreen note"), None);
        assert_eq!(bounds(&ctx, &tree, "Hidden action"), None);
    }

    #[test]
    fn modal_owns_the_zoom_button_until_dismissed() {
        let ctx = Context::default();
        let tree = scene(&ctx, 1, false);
        let shown = names(&ctx, &tree);
        assert!(!shown.contains(&"Canvas"));
        assert!(shown.contains(&"Dialog 0"));
        assert_eq!(shown.iter().filter(|&&s| s == "Zoom In").count(), 1);
        assert!(
            visible_nodes(&ctx, &tree)
                .any(|(n, _, _)| readable_label(n) == Some("Apply") && n.is_disabled())
        );
        assert!(bounds(&ctx, &tree, "Apply").is_some());

        let tree = scene(&ctx, 0, false);
        let shown = names(&ctx, &tree);
        assert!(shown.contains(&"Canvas"));
        assert_eq!(shown.iter().filter(|&&s| s == "Zoom In").count(), 2);
        assert_eq!(visible_nodes(&ctx, &tree).count(), tree.nodes.len());
    }

    #[test]
    fn top_dialog_keeps_its_scrolled_content_and_popup() {
        let ctx = Context::default();
        let tree = scene(&ctx, 2, true);
        let shown = names(&ctx, &tree);
        assert!(!shown.contains(&"Canvas"));
        assert!(!shown.contains(&"Dialog 0"));
        assert!(shown.contains(&"Dialog 1"));
        assert!(shown.contains(&"Popup option"));
        assert!(bounds(&ctx, &tree, "Popup option").is_some_and(|r| r.is_positive()));
        assert_eq!(shown.iter().filter(|&&s| s == "Zoom In").count(), 1);
    }

    #[test]
    fn synthetic_labels_follow_their_widget_when_known() {
        let ctx = Context::default();
        let mut tree = scene(&ctx, 1, false);
        for (parent, name) in [
            ("Canvas", "Behind"),
            ("Dialog 0", "Inside"),
            ("", "Unattached"),
        ] {
            let id = Id::unique(name).accesskit_id();
            let mut node = Node::new(Role::Label);
            node.set_value(name);
            node.set_bounds(egui::accesskit::Rect {
                x0: 0.,
                y0: 0.,
                x1: 640.,
                y1: 480.,
            });
            if !parent.is_empty() {
                let (_, owner) = tree
                    .nodes
                    .iter_mut()
                    .find(|(_, n)| readable_label(n) == Some(parent))
                    .unwrap();
                owner.push_child(id);
            }
            tree.nodes.push((id, node));
        }
        let shown = names(&ctx, &tree);
        assert!(!shown.contains(&"Behind"));
        assert!(shown.contains(&"Inside"));
        assert!(shown.contains(&"Unattached"));
        assert_eq!(
            bounds(&ctx, &tree, "Inside"),
            bounds(&ctx, &tree, "Dialog 0")
        );
        assert_eq!(
            bounds(&ctx, &tree, "Unattached"),
            Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(640., 480.)))
        );
    }
}

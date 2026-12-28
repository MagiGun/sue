//! AccessKit includes widgets behind a modal. Scope MCP to the layers egui
//! lets the user interact with, including any popup over the top dialog.
use egui::{
    Context,
    accesskit::{Node, NodeId, TreeUpdate},
};
use std::collections::{HashMap, HashSet};

pub(super) fn visible_nodes<'a>(
    ctx: &'a Context,
    update: &'a TreeUpdate,
) -> impl Iterator<Item = &'a Node> {
    let blocked = blocked_nodes(ctx, update);
    update
        .nodes
        .iter()
        .filter_map(move |(id, node)| (!blocked.contains(id)).then_some(node))
}

fn blocked_nodes(ctx: &Context, update: &TreeUpdate) -> HashSet<NodeId> {
    if ctx.memory(|m| m.top_modal_layer().is_none()) {
        return HashSet::new();
    }

    // After run_ui, prev_pass is the pass that produced this tree. Compare
    // every widget layer, even those that aren't registered as Areas. The
    // viewport and memory callbacks lock the context, so keep them separate.
    let mut behind = ctx.viewport(|v| v.prev_pass.widgets.layer_ids().collect::<HashSet<_>>());
    ctx.memory(|m| behind.retain(|&layer| !m.allows_interaction(layer)));

    let mut blocked = HashSet::new();
    let mut allowed = HashSet::new();
    ctx.viewport(|v| {
        for (layer, widgets) in v.prev_pass.widgets.layers() {
            let ids = if behind.contains(layer) {
                &mut blocked
            } else {
                &mut allowed
            };
            ids.extend(widgets.iter().map(|w| w.id.accesskit_id()));
        }
    });

    // Synthetic children can lack a widget of their own. Inherit the
    // closest widget's layer, stopping at an accessible popup even when it
    // is parented to a blocked node. Unknown ancestry stays available.
    let children: HashMap<_, _> = update
        .nodes
        .iter()
        .filter(|(_, node)| !node.children().is_empty())
        .map(|(id, node)| (*id, node.children()))
        .collect();
    let mut pending: Vec<_> = children
        .keys()
        .filter(|id| blocked.contains(*id))
        .copied()
        .collect();
    while let Some(parent) = pending.pop() {
        if let Some(ids) = children.get(&parent) {
            for &child in *ids {
                if !allowed.contains(&child) && blocked.insert(child) {
                    pending.push(child);
                }
            }
        }
    }
    blocked
}

#[cfg(test)]
mod tests {
    use super::super::readable_label;
    use super::*;
    use egui::{Id, Modal, Popup, RawInput, Rect, Role, ScrollArea, pos2, vec2};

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
            .filter_map(readable_label)
            .collect()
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
                .any(|n| readable_label(n) == Some("Apply") && n.is_disabled())
        );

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
    }
}

//! What keeps a large graph in hand: groups, which are boxes with a name
//! around nodes that belong together, and nodes that are skipped to see
//! the picture without them.
//!
//! A group does nothing to the picture. It knows its place and its size
//! and not the nodes in it: what lies in the box belongs to it.

use super::*;

const GROUP: &str = "comp.group";
const WIDE: &str = "width";
const TALL: &str = "height";
/// How small and how large a box is.
const REACH: std::ops::RangeInclusive<f64> = 40.0..=100_000.0;

impl Nodes<'_> {
    /// `true` for a group, `false` for a node.
    #[must_use]
    pub fn is_group(&self, key: NodeKey) -> bool {
        (self.graph.node(key)).is_some_and(|node| node.node_type == GROUP)
    }

    /// How wide and how tall a group is.
    #[must_use]
    pub fn group_size(&self, key: NodeKey) -> Option<[f32; 2]> {
        let node = self.graph.node(key).filter(|_| self.is_group(key))?;
        Some([WIDE, TALL].map(|side| {
            let side = node.params.f64(side).filter(|side| side.is_finite());
            side.map_or(240.0, |side| side.clamp(*REACH.start(), *REACH.end())) as f32
        }))
    }

    /// The edit that adds a group, and its key.
    #[must_use]
    pub fn add_group(&self, position: [f32; 2], size: [f32; 2]) -> (Edit, NodeKey) {
        let mut node = Node::new(GROUP, position);
        for (side, long) in [WIDE, TALL].into_iter().zip(size) {
            node.params.set(side, f64::from(long));
        }
        let key = self.free();
        let label = tr!("node-add", name = tr!("node-group"));
        (self.change(label, vec![GraphOp::Add(key, node)]), key)
    }

    /// What gives a group another place and size.
    #[must_use]
    pub fn group_at(key: NodeKey, position: [f32; 2], [wide, tall]: [f32; 2]) -> Vec<GraphOp> {
        let side = |name: &str, long: f32| {
            GraphOp::SetParam(key, name.to_owned(), Value::Float(long.into()))
        };
        vec![
            GraphOp::Move(key, position),
            side(WIDE, wide),
            side(TALL, tall),
        ]
    }

    /// The edit that gives a group a name. `None` when it has it.
    #[must_use]
    pub fn rename_group(&self, key: NodeKey, name: &str) -> Option<Edit> {
        let name = name.trim();
        if !self.is_group(key) || name == self.name(key) {
            return None;
        }
        let label = tr!("node-rename", name = self.name(key));
        let name = Value::Text(name.to_owned());
        let op = GraphOp::SetParam(key, NAME.to_owned(), name);
        Some(self.change(label, vec![op]))
    }

    /// `true` if a node can be skipped: every one but the Output.
    #[must_use]
    pub fn can_skip(&self, key: NodeKey) -> bool {
        !matches!(self.kind(key), None | Some(Kind::Output))
    }

    /// `true` while a node is skipped: what goes into it comes out of it.
    #[must_use]
    pub fn skipped(&self, key: NodeKey) -> bool {
        self.can_skip(key) && self.flag(key, SKIP)
    }

    /// The edit that skips `keys`, which people know as `name`, or has
    /// them do their work again.
    #[must_use]
    pub fn skip(&self, keys: &[NodeKey], skip: bool, name: &str) -> Edit {
        let label = match skip {
            true => tr!("node-skip", name = name),
            false => tr!("node-use", name = name),
        };
        let keys = keys.iter().filter(|key| self.can_skip(**key));
        let ops = keys.map(|key| match skip {
            true => GraphOp::SetParam(*key, SKIP.to_owned(), Value::Bool(true)),
            false => GraphOp::ClearParam(*key, SKIP.to_owned()),
        });
        self.change(label, ops.collect())
    }

    /// What goes on in the place of a node that is skipped or deleted: the
    /// picture it changes. What went into a mask is a picture, not a mask.
    pub(super) fn through(&self, key: NodeKey) -> Option<NodeKey> {
        let mask = self.kind(key) == Some(Kind::Mask);
        let mut inputs = ["image", "bottom", "top"].into_iter().filter(|_| !mask);
        let link = inputs.find_map(|input| self.graph.input_link(key, input))?;
        Some(link.from)
    }

    /// The node whose picture `key` gives on: itself, or while it is
    /// skipped what went into it. `None` when that is nothing.
    pub(super) fn giving(&self, key: NodeKey) -> Option<NodeKey> {
        let mut key = key;
        // As often as there are nodes: a broken file may have a circle.
        for _ in self.graph.nodes() {
            if !self.skipped(key) {
                return Some(key);
            }
            key = self.through(key)?;
        }
        None
    }

    /// The node whose picture goes into `input` of `key`.
    pub(super) fn feeding(&self, key: NodeKey, input: &str) -> Option<NodeKey> {
        self.giving(self.graph.input_link(key, input)?.from)
    }
}

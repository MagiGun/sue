//! The Node Compositor: the graph of the picture, and beside it what the
//! picked node makes.
//!
//! The graph itself, its nodes and what they do are in `sue-picture`. This
//! is where it is seen and changed. The nodes lie on a layer of their own
//! that is drawn larger or smaller, so the controls in them are the ones
//! every other palette uses.

use std::borrow::Cow;
use std::collections::BTreeMap;

use egui::emath::TSTransform;
use egui::epaint::CubicBezierShape;
use egui::{
    Align2, CursorIcon, LayerId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder,
    Vec2, pos2, vec2,
};
use sue_core::{Arena, EntityId, ReversibleTransaction, Time};
use sue_model::{GraphOp, NodeKey};
use sue_wm::ui::{self as wm_ui, Density, MenuEvent, MenuRequest, MenuState, Space, TextRole, Tip};
use sue_wm::{AppletContext, ItemState, MenuItem, Theme, icons::Icon};

use crate::anim::{self, motion::Ease};
use crate::doc::{self, Edit};
use crate::filters::Filter;
use crate::nodes::{self, Kind, Nodes, Pass};
use crate::studio::SuePaint;

mod card;
mod group;
mod preview;
#[cfg(test)]
mod tests;

/// How wide a node is, and the room between two of them.
const WIDTH: f32 = 216.0;
const APART: f32 = 44.0;
/// How tall a node is taken to be until it was drawn once.
const TALL: f32 = 140.0;
/// How small and how large the graph is drawn.
const ZOOM: std::ops::RangeInclusive<f32> = 0.2..=2.0;
/// The words in the nodes are read down to this zoom, on a desk and on a
/// tablet or phone, which has finer points and is held closer.
const READ: [f32; 2] = [0.5, 0.42];
/// The zoom at which a graph that is larger opens and shows a part.
const PART: [f32; 2] = [0.5, 0.75];

/// The two lines of the graph's menu that are no kind of node.
const COPY_ALL: &str = "graph.copy";
const PASTE_ALL: &str = "graph.paste";
/// The line of the Add menu that is no kind of node either.
const GROUP: &str = "graph.group";

/// What Delete takes away and Add Node goes on from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Picked {
    Node(NodeKey),
    /// What feeds this input of a node.
    Wire(NodeKey, &'static str),
}

/// The end of a wire that stays where it is while the other is dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
enum End {
    Output(NodeKey),
    Input(NodeKey, &'static str),
}

/// What the pointer holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    /// A node, and how far it is from where it was. A group takes what
    /// lies in it along.
    Node(NodeKey, Vec2),
    /// A corner of a group: if it is at the right and at the bottom, and
    /// how far it is from where it was.
    Corner(NodeKey, [bool; 2], Vec2),
    /// A wire, and the input it was taken off.
    Wire(End, Option<(NodeKey, &'static str)>),
}

/// A value that is being changed and not kept yet.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    key: NodeKey,
    change: Change,
}

#[derive(Clone, Debug, PartialEq)]
enum Change {
    Value(nodes::Knob, f64),
    Filter(Box<Filter>),
}

impl Held {
    /// The edit that keeps it. `None` when nothing changed after all.
    fn edit(&self, nodes: &Nodes<'_>, time: Option<Time>, ease: Ease) -> Option<Edit> {
        nodes.graph().node(self.key)?;
        match &self.change {
            Change::Value(knob, value) => (nodes.value(self.key, knob, time) != *value)
                .then(|| nodes.set(self.key, &[(knob.name, *value)], time, ease)),
            Change::Filter(filter) => (nodes.filter(self.key, time) != **filter)
                .then(|| nodes.set_filter(self.key, filter, time, ease)),
        }
    }
}

/// What the window asks for once it is drawn.
enum Ask {
    Keep(Edit),
    Refuse(String),
    /// A picture from a file.
    File(ForFile),
}

/// Where the picture that is being chosen goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ForFile {
    /// Into a new node at this place.
    New([f32; 2]),
    /// Into this node, for the one it has.
    Node(NodeKey),
}

impl Default for ForFile {
    fn default() -> Self {
        Self::New([0.0; 2])
    }
}

/// The window's own state. Nothing of it is saved.
#[derive(Default)]
pub(crate) struct NodesUi {
    picture: Option<EntityId>,
    /// How the graph lies in its pane. `None` until it was fitted.
    view: Option<TSTransform>,
    /// The size of the pane it was fitted to. `None` once it is moved.
    fitted: Option<Vec2>,
    /// The nodes are as tall as fingers need them.
    touch: bool,
    picked: Option<Picked>,
    hold: Option<Hold>,
    /// What goes along with the group that is held.
    along: Vec<NodeKey>,
    naming: Option<group::Naming>,
    held: Option<Held>,
    sizes: BTreeMap<NodeKey, Vec2>,
    /// The corrections as their forms show them, with the channel or the
    /// range that is open.
    forms: BTreeMap<NodeKey, Filter>,
    /// The pane with the graph, to know when it has the keyboard.
    pane: Option<egui::Id>,
    erase: bool,
    /// The graph that was copied, of this picture or another one.
    copied: Option<nodes::Setup>,
    /// Where the picture that is being chosen goes.
    file: ForFile,
    preview: preview::Preview,
}

impl NodesUi {
    /// The studio's Delete shortcut goes to the picked node or wire while
    /// the graph has the keyboard, and never to the drawing.
    pub(crate) fn take_delete(&mut self, focus: Option<egui::Id>) -> bool {
        self.erase = focus.is_some() && focus == self.pane;
        self.erase
    }

    /// The window closes. Opened again, it shows the graph from anew.
    pub(crate) fn close(&mut self) {
        self.preview.stop();
        self.view = None;
        self.hold = None;
        self.held = None;
        self.naming = None;
        self.pane = None;
    }

    fn size(&self, key: NodeKey) -> Vec2 {
        self.sizes.get(&key).copied().unwrap_or(vec2(WIDTH, TALL))
    }

    /// Where a node is, with the drag that moves it.
    fn place(&self, nodes: &Nodes<'_>, key: NodeKey) -> Pos2 {
        let at = nodes
            .graph()
            .node(key)
            .map_or([0.0; 2], |node| node.position);
        let at = self.laid(at);
        match self.hold {
            Some(Hold::Node(held, by)) if held == key || self.along.contains(&key) => at + by,
            _ => at,
        }
    }

    // Taller nodes lie farther apart, so a graph has the same order on a
    // tablet as on a desk.
    fn tall(&self) -> f32 {
        let height = |density: Density| density.control_height() + card::GAP;
        match self.touch {
            true => height(Density::Touch) / height(Density::Compact),
            false => 1.0,
        }
    }

    /// Where a place the graph keeps is in the window.
    fn laid(&self, [x, y]: [f32; 2]) -> Pos2 {
        pos2(x, y * self.tall())
    }

    /// What the graph keeps for a place in the window.
    fn kept(&self, at: Pos2) -> [f32; 2] {
        [at.x, at.y / self.tall()]
    }

    fn rect(&self, nodes: &Nodes<'_>, key: NodeKey) -> Rect {
        let node = || Rect::from_min_size(self.place(nodes, key), self.size(key));
        self.frame(nodes, key).unwrap_or_else(node)
    }

    /// A press on a node or on the title of a group picks it, a drag moves
    /// it. Returns how far the middle button dragged the graph.
    fn carry(
        &mut self,
        scene: &Ui,
        body: &egui::Response,
        key: NodeKey,
        name: &str,
        world: &GraphWorld<'_>,
        asks: &mut Vec<Ask>,
    ) -> Vec2 {
        let mut pan = Vec2::ZERO;
        if body.clicked() || body.drag_started_by(PointerButton::Primary) {
            self.picked = Some(Picked::Node(key));
            if let Some(pane) = self.pane {
                scene.memory_mut(|memory| memory.request_focus(pane));
            }
        }
        if body.dragged_by(PointerButton::Primary) {
            if body.drag_started() {
                self.along = self.inside(world.seen, key);
                self.hold = Some(Hold::Node(key, Vec2::ZERO));
            }
            if let (Some(Hold::Node(held, by)), Some(moved)) =
                (&mut self.hold, body.total_drag_delta())
                && *held == key
            {
                *by = moved.round();
            }
            scene.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if body.dragged_by(PointerButton::Middle) {
            pan = body.drag_delta();
            scene.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if body.drag_stopped()
            && let Some(Hold::Node(held, by)) = self.hold
            && held == key
        {
            self.hold = None;
            let along = std::mem::take(&mut self.along);
            if by != Vec2::ZERO {
                let graph = world.seen.graph();
                let ops = std::iter::once(key).chain(along).filter_map(|key| {
                    let at = self.laid(graph.node(key)?.position);
                    Some(GraphOp::Move(key, self.kept(at + by)))
                });
                let label = tr!("node-move", name = name);
                asks.push(Ask::Keep(world.truth.change(label, ops.collect())));
            }
        }
        pan
    }

    /// Everything there is, with some room around it.
    fn bounds(&self, nodes: &Nodes<'_>) -> Rect {
        let all = nodes.graph().nodes().map(|(key, _)| self.rect(nodes, key));
        all.fold(Rect::NOTHING, Rect::union).expand(24.0)
    }

    /// Shows all of the graph if it is `least` zoom or more then, else at
    /// zoom `part` what is around the picked node or the Output.
    fn fit(&mut self, nodes: &Nodes<'_>, pane: Rect, least: f32, part: f32) {
        let bounds = self.bounds(nodes);
        if !bounds.is_positive() || !pane.is_positive() {
            return;
        }
        let whole = (pane.size() / bounds.size()).min_elem().min(1.0);
        let zoom = if whole < least { part } else { whole };
        let key = match self.picked {
            Some(Picked::Node(key)) => Some(key),
            _ => nodes.output(),
        };
        let look = key.map_or(bounds.center(), |key| self.rect(nodes, key).center());
        let along = |room: f32, low: f32, long: f32, look: f32| {
            let free = room - long * zoom;
            let shift = match free >= 0.0 {
                true => free / 2.0,
                false => (room / 2.0 - (look - low) * zoom).clamp(free, 0.0),
            };
            shift - low * zoom
        };
        let shift = vec2(
            along(pane.width(), bounds.left(), bounds.width(), look.x),
            along(pane.height(), bounds.top(), bounds.height(), look.y),
        );
        self.view = Some(TSTransform::new(shift, zoom));
        self.fitted = Some(pane.size());
    }
}

fn kind_of(nodes: &Nodes<'_>, key: NodeKey) -> Option<Kind> {
    nodes.graph().node(key).and_then(Kind::of)
}

/// Where the sockets of the node at `rect` are. Those of a node with one
/// input are on the height of its title, those of a Merge beside their
/// names.
fn socket(rect: Rect, kind: Kind, input: Option<usize>, row: f32) -> Pos2 {
    let title = rect.top() + card::PAD + row / 2.0;
    match input {
        None => pos2(rect.right(), title),
        Some(_) if kind.inputs().len() == 1 => pos2(rect.left(), title),
        Some(index) => pos2(rect.left(), title + (index + 1) as f32 * (row + card::GAP)),
    }
}

/// A wire, leaving to the right and coming in from the left.
fn wire(from: Pos2, to: Pos2, stroke: Stroke) -> CubicBezierShape {
    let reach = ((to.x - from.x).abs() / 2.0).clamp(24.0, 120.0);
    let points = [from, from + Vec2::X * reach, to - Vec2::X * reach, to];
    CubicBezierShape::from_points_stroke(points, false, egui::Color32::TRANSPARENT, stroke)
}

/// How far `at` is from a wire.
fn distance(from: Pos2, to: Pos2, at: Pos2) -> f32 {
    let shape = wire(from, to, Stroke::NONE);
    let points: Vec<Pos2> = (0..=24).map(|i| shape.sample(i as f32 / 24.0)).collect();
    points
        .windows(2)
        .map(|pair| {
            let along = pair[1] - pair[0];
            let t = (at - pair[0]).dot(along) / along.length_sq().max(1e-6);
            at.distance(pair[0] + along * t.clamp(0.0, 1.0))
        })
        .fold(f32::INFINITY, f32::min)
}

/// How far `rect` has to move to lie in a pane of `size`, its start
/// before its end.
fn inwards(rect: Rect, size: Vec2) -> Vec2 {
    let along = |low: f32, high: f32, size: f32| (size - high).min(0.0).max(-low);
    vec2(
        along(rect.left(), rect.right(), size.x),
        along(rect.top(), rect.bottom(), size.y),
    )
}

/// `view` with `by` more zoom about `at` in its pane.
fn zoomed(view: TSTransform, by: f32, at: Vec2) -> TSTransform {
    let zoom = (view.scaling * by).clamp(*ZOOM.start(), *ZOOM.end());
    let by = zoom / view.scaling;
    TSTransform::new(at + (view.translation - at) * by, zoom)
}

/// What a node could be fed from: everything of a picture that shows a
/// World Space.
fn cameras(arena: &Arena, picture: EntityId) -> Vec<doc::LayerInfo> {
    doc::layers(arena, picture)
        .into_iter()
        .filter(|layer| crate::three::world::is_world(arena, layer.id))
        .collect()
}

/// Where the sockets of the nodes were drawn last.
type Sockets = Vec<(NodeKey, Option<usize>, Pos2)>;

fn sockets_id() -> egui::Id {
    egui::Id::unique("sue-paint-node-sockets")
}

/// Where the Node Compositor drew an input of a node, or its output, in
/// the last frame: for a test or a tour that connects nodes.
#[must_use]
pub fn node_socket(ctx: &egui::Context, node: NodeKey, input: Option<usize>) -> Option<Pos2> {
    let known = ctx.data(|data| data.get_temp::<Sockets>(sockets_id()))?;
    let mut known = known.into_iter();
    known.find_map(|(key, which, at)| (key == node && which == input).then_some(at))
}

impl SuePaint {
    /// Shows the Node Compositor.
    pub(crate) fn open_nodes(&mut self) {
        let nodes = crate::dock::Palette::Nodes;
        if self.bare {
            // Simple Mode has no palettes.
            self.sheet = Some(crate::phone::Sheet::Desktop(nodes));
        } else {
            self.show_palette(nodes);
        }
    }

    /// The window: a bar, the graph and the preview.
    pub(crate) fn nodes_panel(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let density = match sue_wm::widgets::is_touch(ui.ctx()) {
            true => Density::Touch,
            false => Density::of(ui),
        };
        density.scope(ui, |ui| self.nodes_window(ui, body, density, cx, theme));
    }

    fn nodes_window(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        density: Density,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let size = cx.world.arena.get_by_id(picture).ok();
        let Some(size) = size.and_then(sue_model::picture::size) else {
            return;
        };
        let mut own = std::mem::take(&mut self.nodes);
        if own.picture != Some(picture) {
            own = NodesUi {
                picture: Some(picture),
                copied: own.copied,
                ..NodesUi::default()
            };
        }
        let frame = anim::timeline(&cx.world.arena, picture)
            .is_some()
            .then(|| self.frame_time(&cx.world.arena));
        let time = frame.map(|(_, time)| time);
        let ease = self.creation_ease(&cx.world.arena);

        let truth = Nodes::of(&cx.world.arena, picture);
        // A value that is being dragged already shows, in the node and in
        // the preview.
        let mut arena = Cow::Borrowed(&cx.world.arena);
        if let Some(mut edit) = own
            .held
            .as_ref()
            .and_then(|held| held.edit(&truth, time, ease))
        {
            let _ = edit.apply(arena.to_mut());
        }
        let seen = Nodes::of(&arena, picture);
        own.forget_the_gone(&seen);

        let gap = theme.space(Space::P4);
        let inner = body.shrink(gap);
        let bar = Rect::from_min_size(inner.min, vec2(inner.width(), density.control_height()));
        let rest = Rect::from_min_max(pos2(inner.left(), bar.bottom() + gap), inner.max);
        // The preview is beside the graph where there is room, else above.
        let (look, pane) = if rest.width() > rest.height() * 1.25 {
            let width = (rest.width() * 0.28).clamp(120.0, 520.0);
            let split = rest.right() - width;
            (
                Rect::from_min_max(pos2(split + gap, rest.top()), rest.max),
                Rect::from_min_max(rest.min, pos2(split, rest.bottom())),
            )
        } else {
            let split = rest.top() + rest.height() * 0.34;
            (
                Rect::from_min_max(rest.min, pos2(rest.right(), split)),
                Rect::from_min_max(pos2(rest.left(), split + gap), rest.max),
            )
        };
        let mut asks = Vec::new();
        let world = GraphWorld {
            truth: &truth,
            seen: &seen,
            arena: &arena,
            picture,
            time,
            ease,
            theme,
        };
        if pane.is_positive() {
            self.node_graph(ui, pane, &mut own, &world, cx, &mut asks);
        }
        self.node_bar(ui, bar, pane, &mut own, &world, &mut asks);
        if look.is_positive() {
            let shown = match own.picked {
                Some(Picked::Node(key)) if !seen.is_group(key) => Some(key),
                _ => seen.output(),
            };
            if let Some(node) = shown {
                let look_at = preview::Look {
                    arena: &arena,
                    held: own.held.as_ref(),
                    picture,
                    size,
                    node,
                    name: &seen.name(node),
                    frame,
                    drawing: self.gesture.is_some(),
                };
                own.preview.show(ui, look, &look_at, theme);
            }
        }
        // A value is kept when the pointer lets go of it.
        if own.held.is_some() && !ui.input(|input| input.pointer.any_down()) {
            let held = own.held.take();
            asks.extend(
                held.and_then(|held| held.edit(&truth, time, ease))
                    .map(Ask::Keep),
            );
            ui.ctx().request_repaint();
        }
        drop((seen, truth));
        for ask in asks {
            match ask {
                Ask::Keep(edit) => {
                    Self::apply(cx, edit);
                }
                Ask::Refuse(why) => cx.fail(why),
                Ask::File(file) => {
                    own.file = file;
                    crate::commands::file::pick_node_picture(self, cx);
                }
            }
        }
        self.nodes = own;
    }

    /// The picture file that was chosen becomes a node, or takes the place
    /// of the one a node has.
    pub(crate) fn node_picture_picked(
        &mut self,
        cx: &mut AppletContext<'_>,
        name: &str,
        pixels: sue_core::RasterTile2D,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let nodes = Nodes::of(&cx.world.arena, picture);
        let (edit, key) = match self.nodes.file {
            ForFile::New(place) => nodes.add_file(place, name, pixels),
            ForFile::Node(key) if kind_of(&nodes, key) == Some(Kind::Picture) => {
                (nodes.set_file(key, name, pixels), key)
            }
            ForFile::Node(_) => return,
        };
        if Self::apply(cx, edit) {
            self.nodes.picked = Some(Picked::Node(key));
        }
    }

    /// The switch, Add Node, Delete and Fit.
    fn node_bar(
        &mut self,
        ui: &mut Ui,
        bar: Rect,
        pane: Rect,
        own: &mut NodesUi,
        world: &GraphWorld<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let theme = world.theme;
        let density = Density::of(ui);
        let mut row = crate::panels::child(ui, bar, "node-bar");
        row.spacing_mut().item_spacing.x = theme.space(Space::P4);
        row.horizontal(|ui| {
            let on = world.truth.on();
            let response = wm_ui::checkbox("node-on", &tr!("node-in-exports"), on).show(ui, theme);
            if response.clicked() {
                asks.push(Ask::Keep(world.truth.turn(!on)));
            }
            wm_ui::tooltip(
                response,
                &Tip::new(&tr!("node-in-exports")).help(&tr!("node-in-exports-help")),
                theme,
            );
            let id = ui.scope_id().with("node-add-menu");
            let mut menu: MenuState = ui.data(|data| data.get_temp(id)).unwrap_or_default();
            let add = wm_ui::button("node-add", &tr!("node-add-node"))
                .icon(Icon::Plus)
                .show(ui, theme);
            if add.clicked() {
                match menu.is_open() {
                    true => menu.close(),
                    false => menu.open(),
                }
            }
            let request = MenuRequest {
                id,
                anchor: add.rect.left_bottom() + Vec2::Y * theme.space(Space::P2),
                owner: add.rect,
                items: &add_items(),
                state: &|word| self.can_add(world, word),
                density,
            };
            if let MenuEvent::Picked(word) = menu.show(ui.ctx(), &request, theme) {
                asks.extend(self.add_node(own, world, &word, None, pane));
            }
            ui.data_mut(|data| data.insert_temp(id, menu));

            let can_delete = match own.picked {
                Some(Picked::Node(key)) => Some(key) != world.seen.output(),
                picked => picked.is_some(),
            };
            if wm_ui::icon_button("node-delete", Icon::Delete, &tr!("delete"))
                .enabled(can_delete)
                .show(ui, theme)
                .clicked()
            {
                asks.extend(own.delete(world.truth));
            }
            if wm_ui::icon_button("node-fit", Icon::ZoomFit, &tr!("fit"))
                .show(ui, theme)
                .clicked()
            {
                own.fit(world.seen, pane, *ZOOM.start(), *ZOOM.start());
            }
        });
    }

    fn can_add(&self, world: &GraphWorld<'_>, word: &str) -> ItemState {
        let kind = Kind::ALL.into_iter().find(|kind| kind.label() == word);
        let can = match kind {
            Some(Kind::World) => !cameras(world.arena, world.picture).is_empty(),
            Some(Kind::Layer) => !doc::layers(world.arena, world.picture).is_empty(),
            _ => true,
        };
        if can {
            ItemState::on()
        } else {
            ItemState::off()
        }
    }

    /// Adds a node. One that changes a picture goes behind the picked
    /// node, into the picked wire, or in front of the Output, and what
    /// followed there follows it.
    fn add_node(
        &self,
        own: &mut NodesUi,
        world: &GraphWorld<'_>,
        word: &str,
        at: Option<Pos2>,
        pane: Rect,
    ) -> Option<Ask> {
        let nodes = world.truth;
        let graph = nodes.graph();
        let shown = own.view.unwrap_or(TSTransform::IDENTITY).inverse()
            * Rect::from_min_size(Pos2::ZERO, pane.size());
        if word == GROUP {
            let density = if own.touch {
                Density::Touch
            } else {
                Density::Compact
            };
            return Some(own.add_group(world, at, shown, density.control_height()));
        }
        let kind = Kind::ALL.into_iter().find(|kind| kind.label() == word)?;
        // Nothing follows a group.
        let group = |picked: &Picked| matches!(picked, Picked::Node(key) if nodes.is_group(*key));
        let picked = own.picked.filter(|picked| !group(picked));
        // The one wire out of `key`. A mask is made beside the picture.
        let onward = |key: NodeKey| {
            let mut wires = graph.links().filter(|link| link.from == key);
            let first = wires.next().filter(|_| kind != Kind::Mask);
            let input = |link: &sue_model::Link| {
                let kind = kind_of(nodes, link.to)?;
                kind.inputs()
                    .iter()
                    .copied()
                    .find(|name| *name == link.input)
            };
            let only = first.filter(|_| wires.next().is_none())?;
            input(only).map(|input| (only.to, input))
        };
        let into = match picked {
            Some(Picked::Wire(to, input)) => Some((to, input)),
            Some(Picked::Node(key)) if Some(key) != nodes.output() => onward(key),
            _ => nodes.output().map(|output| (output, "image")),
        };
        let fed = into.and_then(|(to, input)| graph.input_link(to, input));
        let from = match picked {
            Some(Picked::Node(key)) if Some(key) != nodes.output() => Some(key),
            _ => fed.map(|link| link.from),
        };
        let effect = !kind.inputs().is_empty();
        let (from, into) = match effect {
            true => (from, into),
            false => (None, None),
        };
        let beside = from.map(|from| {
            let rect = own.rect(nodes, from);
            pos2(rect.right() + APART, rect.top())
        });
        let new = |at: Pos2| Rect::from_min_size(at, vec2(WIDTH, TALL));
        let middle = || shown.center() - new(Pos2::ZERO).size() / 2.0;
        let mut place = at.or(beside).unwrap_or_else(middle);
        let moves = match into {
            Some((to, _)) => own.make_room(nodes, place.x + WIDTH, &[to]),
            None => Vec::new(),
        };
        if at.is_none() {
            // Below what is there already, but for what moves away.
            let mut after = own.bounds(nodes);
            let stays = |key: &NodeKey| {
                let moved = |op: &GraphOp| matches!(op, GraphOp::Move(moved, _) if moved == key);
                !moves.iter().any(moved)
            };
            // It may well lie in the group of the one it follows.
            let theirs = |key: &NodeKey| match (own.frame(nodes, *key), from) {
                (Some(frame), Some(from)) => frame.contains(own.rect(nodes, from).center()),
                _ => false,
            };
            let others: Vec<Rect> = (graph.nodes().map(|(key, _)| key))
                .filter(|key| stays(key) && !theirs(key))
                .map(|key| own.rect(nodes, key).expand(APART / 3.0))
                .collect();
            while let Some(under) = others.iter().find(|rect| rect.intersects(new(place))) {
                place.y = under.bottom() + 1.0;
            }
            // All of it stays in sight if it was, and the new one is.
            let sight = shown.expand(2.0);
            let was = sight.contains_rect(after) || !sight.contains_rect(new(place));
            for op in &moves {
                if let GraphOp::Move(key, to) = op {
                    after |= Rect::from_min_size(own.laid(*to), own.rect(nodes, *key).size());
                }
            }
            if was && !sight.contains_rect(after | new(place)) {
                own.view = None;
            }
        }
        let position = own.kept(place);
        let what = match kind {
            Kind::Picture => return Some(Ask::File(ForFile::New(position))),
            Kind::Layer => self.layer().or_else(|| {
                doc::layers(world.arena, world.picture)
                    .last()
                    .map(|top| top.id)
            }),
            Kind::World => {
                let all = cameras(world.arena, world.picture);
                let current = all.iter().find(|camera| Some(camera.id) == self.layer());
                current.or(all.first()).map(|camera| camera.id)
            }
            _ => None,
        };
        let input = match kind {
            Kind::Merge => "bottom",
            _ => "image",
        };
        let (edit, key) = nodes.add_and(kind, position, what, |key| {
            let mut ops = Vec::new();
            ops.extend(from.map(|from| GraphOp::Link(nodes::wire(from, key, input))));
            if let Some((to, input)) = into {
                ops.push(GraphOp::Link(nodes::wire(key, to, input)));
                ops.extend(moves);
            }
            ops
        });
        let edit = match from {
            Some(from) if kind == Kind::Mask => world.with_distances(edit, from, key),
            _ => edit,
        };
        own.picked = Some(Picked::Node(key));
        Some(Ask::Keep(edit))
    }

    /// The pane with the nodes and wires.
    fn node_graph(
        &mut self,
        ui: &mut Ui,
        pane: Rect,
        own: &mut NodesUi,
        world: &GraphWorld<'_>,
        cx: &AppletContext<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let theme = world.theme;
        let seen = world.seen;
        let ground = ui.interact(
            pane,
            ui.scope_id().with("node-graph"),
            Sense::click_and_drag(),
        );
        ground.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Canvas, true, tr!("node-compositor"))
        });
        own.pane = Some(ground.id);
        ui.painter()
            .rect_filled(pane, egui::CornerRadius::ZERO, theme.void);
        if ground.has_focus() && wm_ui::focus_visible(ui.ctx()) {
            wm_ui::paint_focus_ring(ui.painter(), pane, 0.0, 1.0, theme);
        }
        if std::mem::take(&mut own.erase) {
            asks.extend(own.delete(world.truth));
        }

        // Two fingers move and zoom the graph and let go of what the first
        // one took.
        let fingers = ui.input(egui::InputState::multi_touch);
        let fingers = fingers.filter(|fingers| pane.contains(fingers.start_pos));
        own.touch = Density::of(ui) == Density::Touch;
        let mut view = own.view.unwrap_or(TSTransform::IDENTITY);
        if let Some(fingers) = fingers {
            own.hold = None;
            view.translation += fingers.translation_delta;
            view = zoomed(view, fingers.zoom_delta, fingers.center_pos - pane.min);
        } else if ground.dragged_by(PointerButton::Primary)
            || ground.dragged_by(PointerButton::Middle)
        {
            view.translation += ground.drag_delta();
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }

        let layer = LayerId::new(ui.layer_id().order, ui.scope_id().with("node-graph-layer"));
        let outwards = TSTransform::from_translation(pane.min.to_vec2()) * view;
        ui.ctx().set_sublayer(ui.layer_id(), layer);
        ui.ctx().set_transform_layer(layer, outwards);
        let clip = outwards.inverse() * pane.intersect(ui.clip_rect());
        let mut scene = ui.new_child(
            UiBuilder::new()
                .layer_id(layer)
                .id_salt("node-graph-nodes")
                .max_rect(outwards.inverse() * pane),
        );
        scene.set_clip_rect(clip);
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let pointer = pointer.map(|at| outwards.inverse() * at);
        let row = Density::of(ui).control_height();
        let reach = Density::of(ui).min_hit() / 2.0 / view.scaling.min(1.0);

        for (key, _) in own.groups(seen) {
            let pan = group::show(&mut scene, key, reach, own, world, asks);
            view.translation += pan * view.scaling;
        }
        // The wires lie under the nodes, and where they end is known once
        // the nodes are drawn.
        let under = scene.painter().add(Shape::Noop);
        let mut order: Vec<NodeKey> = seen.graph().nodes().map(|(key, _)| key).collect();
        order.retain(|key| !seen.is_group(*key));
        if let Some(Picked::Node(top)) = own.picked {
            order.sort_by_key(|key| *key == top);
        }
        let known = own.sizes.len();
        let before = match own.picked {
            Some(Picked::Node(key)) => own.sizes.get(&key).map(|size| (key, *size)),
            _ => None,
        };
        for key in &order {
            let pan = self.node_card(&mut scene, *key, reach, own, world, cx, asks);
            view.translation += pan * view.scaling;
        }
        own.sizes.retain(|key, _| order.contains(key));
        own.forms.retain(|key, _| order.contains(key));
        // Another correction can make the picked node larger. It stays in
        // sight if it was.
        if let Some((key, size)) = before.filter(|(key, size)| own.size(*key) != *size) {
            let now = own.rect(seen, key);
            let was = view * Rect::from_min_size(now.min, size);
            if inwards(was, pane.size()) == Vec2::ZERO {
                view.translation += inwards(view * now.expand(APART / 3.0), pane.size());
            }
        }

        let ends = |own: &NodesUi, link: &sue_model::Link| {
            let (from, to) = (kind_of(seen, link.from)?, kind_of(seen, link.to)?);
            let input = to.inputs().iter().position(|name| *name == link.input)?;
            Some((
                socket(own.rect(seen, link.from), from, None, row),
                socket(own.rect(seen, link.to), to, Some(input), row),
                Picked::Wire(link.to, to.inputs()[input]),
            ))
        };
        let taken = match own.hold {
            Some(Hold::Wire(_, taken)) => taken.map(|(to, input)| Picked::Wire(to, input)),
            _ => None,
        };
        let mut shapes = Vec::new();
        let mut near: Option<(f32, Picked)> = None;
        for link in seen.graph().links() {
            let Some((from, to, me)) = ends(own, link) else {
                continue;
            };
            if taken == Some(me) {
                continue;
            }
            let stroke = if own.picked == Some(me) {
                theme.selected_stroke()
            } else {
                Stroke::new(Theme::STRONG_STROKE, theme.border_strong_on(theme.void))
            };
            shapes.push(wire(from, to, stroke).into());
            if let Some(at) = pointer {
                let far = distance(from, to, at);
                if far <= reach && near.is_none_or(|(best, _)| far < best) {
                    near = Some((far, me));
                }
            }
        }
        scene.painter().set(under, Shape::Vec(shapes));
        let mut sockets = Sockets::new();
        for key in &order {
            let Some(kind) = kind_of(seen, *key) else {
                continue;
            };
            let rect = own.rect(seen, *key);
            let output = (kind != Kind::Output).then_some(None);
            for input in (0..kind.inputs().len()).map(Some).chain(output) {
                sockets.push((*key, input, outwards * socket(rect, kind, input, row)));
            }
        }
        ui.data_mut(|data| data.insert_temp(sockets_id(), sockets));
        let near = near.map(|(_, wire)| wire);
        if ground.clicked() {
            ground.request_focus();
            own.picked = near;
        }
        let can_copy = world.truth.id().is_some();
        let can_paste = own.copied.is_some();
        let picked = wm_ui::context_menu(
            ui,
            &ground,
            &graph_items(),
            &|word| match word {
                COPY_ALL if can_copy => ItemState::on(),
                PASTE_ALL if can_paste => ItemState::on(),
                COPY_ALL | PASTE_ALL => ItemState::off(),
                _ => self.can_add(world, word),
            },
            theme,
        );
        match picked.as_deref() {
            Some(COPY_ALL) => own.copied = world.truth.setup(),
            Some(PASTE_ALL) => {
                let pasted = own.copied.as_ref().map(|setup| world.truth.replace(setup));
                asks.extend(pasted.map(Ask::Keep));
                own.picked = None;
                own.view = None;
            }
            Some(word) => {
                let at = ui.data(|data| data.get_temp::<Pos2>(ground.id));
                asks.extend(self.add_node(own, world, word, at, pane));
            }
            None => {}
        }
        if ground.secondary_clicked()
            && let Some(at) = pointer
        {
            own.picked = near;
            ui.data_mut(|data| data.insert_temp(ground.id, at));
        }

        // The wire in hand.
        if let Some(Hold::Wire(end, taken)) = own.hold {
            let at = pointer.unwrap_or_default();
            let target = own.target(seen, end, at, row, reach);
            let place = |end: End| {
                let (key, input) = match end {
                    End::Output(key) => (key, None),
                    End::Input(key, input) => (key, Some(input)),
                };
                let kind = kind_of(seen, key)?;
                let index = input.and_then(|name| kind.inputs().iter().position(|i| *i == name));
                Some(socket(own.rect(seen, key), kind, index, row))
            };
            let loose = target.and_then(place).unwrap_or(at);
            if let Some(fixed) = place(end) {
                let (from, to) = match end {
                    End::Output(_) => (fixed, loose),
                    End::Input(..) => (loose, fixed),
                };
                let stroke = theme.selected_stroke();
                scene.painter().add(wire(from, to, stroke));
            }
            if !ui.input(|input| input.pointer.any_down()) {
                own.hold = None;
                asks.extend(world.connect(end, taken, target));
            }
            ui.ctx().request_repaint();
        }

        // The wheel zooms at the pointer, with Shift it goes sideways.
        if fingers.is_none()
            && ui.rect_contains_pointer(pane)
            && let Some(at) = ui.input(|input| input.pointer.latest_pos())
        {
            let (scroll, zoom, held) = ui.input(|input| {
                (
                    input.smooth_scroll_delta,
                    input.zoom_delta(),
                    input.modifiers,
                )
            });
            // With Ctrl the wheel turns the value it is over.
            let on_node = !ground.contains_pointer();
            let zoom = if held.command && on_node { 1.0 } else { zoom };
            if zoom != 1.0 {
                view = zoomed(view, zoom, at - pane.min);
            } else if held.shift {
                view.translation.x += scroll.x + scroll.y;
            } else if scroll != Vec2::ZERO {
                view = zoomed(view, ((scroll.x + scroll.y) * 0.004).exp(), at - pane.min);
            }
            if scroll != Vec2::ZERO {
                ui.input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
            }
        }
        let moved = own.view.is_some_and(|old| old != view);
        let resized = own.fitted.is_some_and(|size| size != pane.size());
        if own.view.is_none() || (resized && !moved) {
            // The nodes have been measured now.
            let touch = usize::from(own.touch);
            own.fit(seen, pane, READ[touch], PART[touch]);
            ui.ctx().request_discard("the graph is fitted");
        } else {
            own.view = Some(view);
            own.fitted = own.fitted.filter(|_| !moved);
        }
        if own.sizes.len() != known || Some(view) != own.view {
            ui.ctx().request_repaint();
        }
        // The nodes lie on a layer over the pane.
        if ui.is_enabled() && seen.graph().nodes().next().is_none() {
            ui.painter().text(
                pane.center(),
                Align2::CENTER_CENTER,
                tr!("node-no-input"),
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
            );
        }
    }
}

/// What the graph is drawn from. While a value is dragged `seen` and
/// `arena` have it already; edits are made from `truth`.
struct GraphWorld<'a> {
    truth: &'a Nodes<'a>,
    seen: &'a Nodes<'a>,
    arena: &'a Arena,
    picture: EntityId,
    time: Option<Time>,
    ease: Ease,
    theme: &'a Theme,
}

impl GraphWorld<'_> {
    /// A mask that starts to go by a Depth pass covers what the camera
    /// sees from the nearest to the farthest surface.
    fn with_distances(&self, edit: Edit, from: NodeKey, mask: NodeKey) -> Edit {
        let nodes = self.truth;
        let depth = kind_of(nodes, from) == Some(Kind::World) && nodes.pass(from) == Pass::Depth;
        let set = nodes.graph().node(mask).is_some_and(|_| {
            let [near, far] = [0, 1].map(|at| Kind::Mask.knobs()[at]);
            nodes.by_alpha(mask)
                || nodes.value(mask, &near, self.time) != near.initial
                || nodes.value(mask, &far, self.time) != far.initial
        });
        if !depth || set {
            return edit;
        }
        let view = self.time.and_then(|time| {
            let rate = anim::timeline(self.arena, self.picture)?.rate;
            let frame = u32::try_from(anim::frame_index(time, rate)).ok()?;
            anim::frame_view(self.arena, self.picture, frame, None, Some(false))
        });
        let camera = nodes.camera(from);
        match camera.and_then(|camera| nodes.distances(camera, view.as_ref())) {
            Some([near, far]) if near < far => {
                let round = |value: f64| (value * 100.0).round() / 100.0;
                let values = [("near", round(near)), ("far", round(far))];
                edit.then(nodes.set(mask, &values, self.time, self.ease))
            }
            _ => edit,
        }
    }

    /// The wire in hand is let go of: on a socket, or on nothing, which
    /// takes it off.
    fn connect(
        &self,
        end: End,
        taken: Option<(NodeKey, &'static str)>,
        target: Option<End>,
    ) -> Option<Ask> {
        let nodes = self.truth;
        let off = || taken.and_then(|(to, input)| nodes.unlink(to, input));
        let (from, to, input) = match (end, target) {
            (End::Output(from), Some(End::Input(to, input)))
            | (End::Input(to, input), Some(End::Output(from))) => (from, to, input),
            _ => return off().map(Ask::Keep),
        };
        if nodes
            .graph()
            .input_link(to, input)
            .is_some_and(|link| link.from == from)
        {
            return None;
        }
        let edit = match nodes.link(from, to, input) {
            Ok(edit) => edit,
            Err(why) => return Some(Ask::Refuse(why)),
        };
        let edit = match off() {
            Some(off) => off.then(edit),
            None => edit,
        };
        Some(Ask::Keep(match kind_of(nodes, to) {
            Some(Kind::Mask) => self.with_distances(edit, from, to),
            _ => edit,
        }))
    }
}

impl NodesUi {
    /// An undo can take away what was picked.
    fn forget_the_gone(&mut self, nodes: &Nodes<'_>) {
        let there = |key: NodeKey| nodes.graph().node(key).is_some();
        let picked = match self.picked {
            Some(Picked::Node(key)) => there(key),
            Some(Picked::Wire(to, input)) => nodes.graph().input_link(to, input).is_some(),
            None => true,
        };
        if !picked {
            self.picked = None;
        }
        let held = match self.hold {
            Some(
                Hold::Node(key, _)
                | Hold::Corner(key, ..)
                | Hold::Wire(End::Output(key) | End::Input(key, _), _),
            ) => there(key),
            None => true,
        };
        if !held {
            self.hold = None;
        }
        if (self.naming.as_ref()).is_some_and(|naming| !there(naming.key)) {
            self.naming = None;
        }
    }

    fn delete(&mut self, nodes: &Nodes<'_>) -> Option<Ask> {
        let edit = match self.picked? {
            Picked::Node(key) => nodes.remove(key),
            Picked::Wire(to, input) => nodes.unlink(to, input),
        }?;
        self.picked = None;
        Some(Ask::Keep(edit))
    }

    /// Moves the nodes `first` and what comes after them out of the way of
    /// one that ends at `right`.
    fn make_room(&self, nodes: &Nodes<'_>, right: f32, first: &[NodeKey]) -> Vec<GraphOp> {
        let graph = nodes.graph();
        let nearest = first.iter().map(|key| self.place(nodes, *key).x);
        let by = right + APART - nearest.fold(f32::INFINITY, f32::min);
        if by <= 0.0 {
            return Vec::new();
        }
        let mut after = first.to_vec();
        let mut at = 0;
        while let Some(key) = after.get(at).copied() {
            for link in graph.links().filter(|link| link.from == key) {
                if !after.contains(&link.to) {
                    after.push(link.to);
                }
            }
            at += 1;
        }
        let mut ops = self.follow(nodes, &after, by);
        ops.extend(after.into_iter().filter_map(|key| {
            let [x, y] = graph.node(key)?.position;
            Some(GraphOp::Move(key, [x + by, y]))
        }));
        ops
    }

    /// The socket a wire let go of at `at` would reach: the nearest one,
    /// or the best one of the node under it.
    fn target(&self, nodes: &Nodes<'_>, end: End, at: Pos2, row: f32, reach: f32) -> Option<End> {
        let me = match end {
            End::Output(key) | End::Input(key, _) => key,
        };
        let mut best: Option<(f32, End)> = None;
        for (key, node) in nodes.graph().nodes().filter(|(key, _)| *key != me) {
            let Some(kind) = Kind::of(node) else {
                continue;
            };
            let rect = self.rect(nodes, key);
            let on = rect.contains(at);
            let sockets: Vec<(End, Pos2)> = match end {
                End::Output(_) => (kind.inputs().iter().enumerate())
                    .map(|(index, name)| {
                        let place = socket(rect, kind, Some(index), row);
                        (End::Input(key, name), place)
                    })
                    .collect(),
                End::Input(..) if kind != Kind::Output => {
                    vec![(End::Output(key), socket(rect, kind, None, row))]
                }
                End::Input(..) => Vec::new(),
            };
            for (socket, place) in sockets {
                let far = place.distance(at);
                if (far <= reach || on) && best.is_none_or(|(least, _)| far < least) {
                    best = Some((far, socket));
                }
            }
        }
        best.map(|(_, end)| end)
    }
}

/// The menu of the graph itself: a node to add, and all of the graph for
/// another picture.
fn graph_items() -> Vec<MenuItem> {
    let mut items = add_items();
    items.push(MenuItem::Separator);
    items.push(MenuItem::action(tr!("node-copy-all"), COPY_ALL));
    items.push(MenuItem::action(tr!("node-paste-all"), PASTE_ALL));
    items
}

/// The kinds of node there are to add. There is one Output, always.
fn add_items() -> Vec<MenuItem> {
    let mut items = Vec::new();
    for kind in Kind::ALL {
        if kind == Kind::Output {
            continue;
        }
        if kind == Kind::Merge {
            items.push(MenuItem::Separator);
        }
        items.push(MenuItem::action(kind.label(), kind.label()));
    }
    items.push(MenuItem::Separator);
    items.push(MenuItem::action(tr!("node-group"), GROUP));
    items
}

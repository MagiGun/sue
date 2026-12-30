//! The node compositor of a picture: one graph that says how its layers,
//! World passes and picture files are put together, softened, colored and
//! masked. Its Output is what the picture looks like in every export. The
//! canvas never shows it, so drawing stays as fast as it is.
//!
//! The graph ([`NodeGraph`]) and the keys of its values sit on an entity
//! of their own that the picture names. An edit in the graph is therefore
//! no edit of the picture, and the values are keyed, eased, moved with the
//! timeline and undone by the keys layers have.
//!
//! [`Nodes`] reads and edits a graph, [`Plan`] is a graph at one moment,
//! and [`Renderer`] draws a plan.

mod render;
mod setup;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use sue_core::txn::{DespawnEntity, SetProperty, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, PropertyDef, RasterTile2D, Time, Value};
use sue_model::{
    Animation, BlendMode, GraphEdit, GraphOp, Link, Node, NodeGraph, NodeKey, NodeRegistry,
    NodeType, picture,
};

use crate::anim::{self, motion};
use crate::composite::{FrameView, RenderOptions};
use crate::doc::{self, Edit};
use crate::filters::Filter;
use crate::three::world::{self, render::passes::Stage};

pub use render::{Kept, Renderer};
pub use setup::Setup;

/// The property of a picture that names the entity with its graph.
pub const LINK: &str = "paint.nodes";
const OFF: &str = "off";
const LAYER: &str = "layer";
const CAMERA: &str = "camera";
const FILE: &str = "file";
/// The name a node shows once what it stands for is gone.
const NAME: &str = "name";
const PASS: &str = "pass";
const BLEND: &str = "blend";
const CORRECTION: &str = "correction";
const ALPHA: &str = "alpha";
const INVERT: &str = "invert";
/// The one output every node has.
const OUT: &str = "image";

/// What a node does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// The picture as its layers make it.
    Canvas,
    /// One layer or folder by itself.
    Layer,
    /// One thing a World Space camera sees.
    World,
    /// A picture from a file, kept in the document.
    Picture,
    /// One picture over another.
    Merge,
    /// One of the corrections.
    Color,
    /// Softens.
    Blur,
    /// Light that spreads from what is bright.
    Glow,
    /// Moves, scales and turns.
    Transform,
    /// Where something is, by its distance or its alpha.
    Mask,
    /// What the picture looks like in the end.
    Output,
}

/// A value of a node that moves and can be keyed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    /// Its name in the node and, after the node's, among the keys.
    pub name: &'static str,
    /// Where it starts.
    pub initial: f64,
    /// The lowest it goes.
    pub low: f64,
    /// The highest.
    pub high: f64,
}

const fn knob(name: &'static str, initial: f64, low: f64, high: f64) -> Knob {
    Knob {
        name,
        initial,
        low,
        high,
    }
}

impl Kind {
    /// All of them, as the Add menu lists them, the Output last.
    pub const ALL: [Self; 11] = [
        Self::Canvas,
        Self::Layer,
        Self::World,
        Self::Picture,
        Self::Merge,
        Self::Color,
        Self::Blur,
        Self::Glow,
        Self::Transform,
        Self::Mask,
        Self::Output,
    ];

    const fn word(self) -> &'static str {
        match self {
            Self::Canvas => "comp.canvas",
            Self::Layer => "comp.layer",
            Self::World => "comp.world",
            Self::Picture => "comp.picture",
            Self::Merge => "comp.merge",
            Self::Color => "comp.color",
            Self::Blur => "comp.blur",
            Self::Glow => "comp.glow",
            Self::Transform => "comp.transform",
            Self::Mask => "comp.mask",
            Self::Output => "comp.output",
        }
    }

    /// What `node` is, unless a newer Sue made it.
    #[must_use]
    pub fn of(node: &Node) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.word() == node.node_type)
    }

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Canvas => tr!("node-canvas"),
            Self::Layer => tr!("node-layer"),
            Self::World => tr!("node-world"),
            Self::Picture => tr!("node-picture"),
            Self::Merge => tr!("node-merge"),
            Self::Color => tr!("node-color"),
            Self::Blur => tr!("node-blur"),
            Self::Glow => tr!("node-glow"),
            Self::Transform => tr!("node-transform"),
            Self::Mask => tr!("node-mask"),
            Self::Output => tr!("node-output"),
        }
    }

    /// The names of what goes into it, from the top.
    #[must_use]
    pub const fn inputs(self) -> &'static [&'static str] {
        match self {
            Self::Canvas | Self::Layer | Self::World | Self::Picture => &[],
            Self::Merge => &["top", "bottom", "mask"],
            _ => &["image"],
        }
    }

    /// The values it has, in the order they are shown.
    #[must_use]
    pub const fn knobs(self) -> &'static [Knob] {
        const MERGE: [Knob; 1] = [knob("opacity", 100., 0., 100.)];
        const BLUR: [Knob; 1] = [knob("radius", 8., 0., 200.)];
        const GLOW: [Knob; 3] = [
            knob("strength", 100., 0., 200.),
            knob("radius", 24., 0., 200.),
            knob("threshold", 0., 0., 100.),
        ];
        const TRANSFORM: [Knob; 4] = [
            knob("x", 0., -100_000., 100_000.),
            knob("y", 0., -100_000., 100_000.),
            knob("scale", 100., 1., 1000.),
            knob("turn", 0., -3600., 3600.),
        ];
        const MASK: [Knob; 2] = [knob("near", 0., 0., 1000.), knob("far", 10., 0., 1000.)];
        match self {
            Self::Merge => &MERGE,
            Self::Blur => &BLUR,
            Self::Glow => &GLOW,
            Self::Transform => &TRANSFORM,
            Self::Mask => &MASK,
            _ => &[],
        }
    }
}

/// Every kind of node with its sockets and values.
#[must_use]
pub fn registry() -> NodeRegistry {
    let mut out = NodeRegistry::new();
    for kind in Kind::ALL {
        let mut made = NodeType::new(kind.word(), kind.label(), "comp");
        for input in kind.inputs() {
            made = made.input(input, OUT);
        }
        if kind != Kind::Output {
            made = made.output(OUT, OUT);
        }
        for knob in kind.knobs() {
            made = made.param(
                PropertyDef::new(knob.name, knob.name, knob.initial).range(knob.low, knob.high),
            );
        }
        if kind == Kind::Color {
            made = made.param(PropertyDef::new(CORRECTION, CORRECTION, "hue:0,0,0"));
        }
        out.register(made);
    }
    out
}

/// What of a World Space camera a node shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// What this stage adds to the one before it. All of them merged in
    /// order are the camera's layer.
    Stage(Stage),
    /// How far away everything is.
    Depth,
}

impl Pass {
    /// All five, in the order they are merged.
    pub const ALL: [Self; 5] = [
        Self::Stage(Stage::Color),
        Self::Stage(Stage::Light),
        Self::Stage(Stage::Shadow),
        Self::Stage(Stage::Ink),
        Self::Depth,
    ];

    const fn word(self) -> &'static str {
        match self {
            Self::Stage(Stage::Color) => "color",
            Self::Stage(Stage::Light) => "light",
            Self::Stage(Stage::Shadow) => "shadow",
            Self::Stage(Stage::Ink) => "ink",
            Self::Depth => "depth",
        }
    }

    /// What people read.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Stage(Stage::Color) => tr!("node-pass-color"),
            Self::Stage(Stage::Light) => tr!("node-pass-light"),
            Self::Stage(Stage::Shadow) => tr!("node-pass-shadow"),
            Self::Stage(Stage::Ink) => tr!("node-pass-ink"),
            Self::Depth => tr!("node-pass-depth"),
        }
    }
}

/// Why a node has nothing to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The layer or folder is gone. Its last name.
    NoLayer(String),
    /// It is a draft layer, which no export shows.
    Draft,
    /// The World Space camera is gone, or there was none.
    NoCamera,
    /// The picture from the file is gone. Its name.
    NoFile(String),
    /// Nothing is connected to it.
    NoInput,
    /// It goes by distance and what is connected is no Depth pass.
    NoDepth,
}

impl Problem {
    /// What people read in the node.
    #[must_use]
    pub fn text(&self) -> String {
        match self {
            Self::NoLayer(name) => tr!("node-no-layer", name = name),
            Self::Draft => tr!("node-draft"),
            Self::NoCamera => tr!("node-no-camera"),
            Self::NoFile(name) => tr!("node-no-file", name = name),
            Self::NoInput => tr!("node-no-input"),
            Self::NoDepth => tr!("node-no-depth"),
        }
    }
}

/// Where a picture in the graph comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Canvas,
    Layer(EntityId),
    World(EntityId, Pass),
    File(EntityId),
    Nothing,
}

#[derive(Clone, Debug, PartialEq)]
enum Op {
    Source(Source),
    /// Top, bottom, mask.
    Merge {
        blend: BlendMode,
        opacity: f32,
    },
    Color(Box<Filter>),
    Blur {
        radius: f32,
    },
    Glow {
        strength: f32,
        radius: f32,
        threshold: f32,
    },
    Transform {
        by: [f32; 2],
        scale: f32,
        turn: f32,
    },
    Mask {
        /// The distances where it begins and is full. Without them it goes
        /// by alpha.
        depth: Option<[f32; 2]>,
        invert: bool,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    op: Op,
    /// The steps that feed it.
    inputs: [Option<usize>; 3],
}

/// A graph at one moment, up to one of its nodes: what there is to do, in
/// order. The last step is what shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    steps: Vec<Step>,
}

/// The graph of a picture, the one it has or the one every picture starts
/// with: Canvas to Output.
#[derive(Clone, Debug)]
pub struct Nodes<'a> {
    arena: &'a Arena,
    picture: EntityId,
    entity: Option<&'a Entity>,
    graph: Cow<'a, NodeGraph>,
}

/// The entity with the graph of `picture`, and the pictures from files its
/// nodes show. A copy of the picture takes them along.
#[must_use]
pub fn entities(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    let nodes = Nodes::of(arena, picture);
    let Some(entity) = nodes.entity else {
        return Vec::new();
    };
    let files = nodes
        .graph
        .nodes()
        .filter_map(|(_, node)| node.params.get(FILE)?.as_entity());
    let files = files.filter(|id| arena.get_by_id(*id).is_ok());
    std::iter::once(entity.id()).chain(files).collect()
}

/// `true` when exports of `picture` show the Output of its graph.
#[must_use]
pub fn active(arena: &Arena, picture: EntityId) -> bool {
    let nodes = Nodes::of(arena, picture);
    nodes.on() && nodes.result(None).is_some()
}

/// Makes `view`, one frame of `picture` for an export, show the Output of
/// its graph at `time`. Leaves it alone when there is none, it is off, or
/// the canvas goes straight to the Output.
pub fn finish(arena: &Arena, picture: EntityId, time: Option<Time>, view: &mut FrameView) {
    let nodes = Nodes::of(arena, picture);
    if nodes.on() {
        view.graph = nodes.result(time).map(std::sync::Arc::new);
    }
}

/// `picture` in one image as an export shows it: the Output of its graph
/// if it is on, else its layers. `frame` is the frame of its timeline when
/// a still depends on it.
#[must_use]
pub fn flatten(
    arena: &Arena,
    picture: EntityId,
    options: RenderOptions,
    frame: Option<u32>,
) -> Option<RasterTile2D> {
    let mut view = match frame {
        Some(frame) => Some(anim::frame_view(arena, picture, frame, None, Some(false))?),
        None => None,
    };
    if active(arena, picture) {
        let time = anim::timeline(arena, picture)
            .map(|timeline| Time::from_frames(frame.unwrap_or(0).into(), timeline.rate));
        finish(arena, picture, time, view.get_or_insert_default());
    }
    crate::composite::flatten_view(arena, picture, options, view.as_ref())
}

fn start() -> NodeGraph {
    let mut graph = NodeGraph::new();
    let canvas = graph.add(Node::new(Kind::Canvas.word(), [0., 0.]));
    let output = graph.add(Node::new(Kind::Output.word(), [260., 0.]));
    graph.link(wire(canvas, output, "image"));
    graph
}

/// The wire from the output of `from` to `input` of `to`.
#[must_use]
pub fn wire(from: NodeKey, to: NodeKey, input: &str) -> Link {
    Link {
        from,
        output: OUT.to_owned(),
        to,
        input: input.to_owned(),
    }
}

fn channel(key: NodeKey, name: &str) -> String {
    format!("node.{key}.{name}")
}

/// The numbers of a correction that can be keyed, as they stand in its
/// text. A curve and a gradient have none.
fn numbers(text: &str) -> Option<(&str, Vec<f64>)> {
    let (kind, values) = text.split_once(':')?;
    if ![
        "hue",
        "brightness",
        "levels",
        "balance",
        "posterize",
        "binarize",
    ]
    .contains(&kind)
    {
        return None;
    }
    let values = values.split([',', '|']).map(|value| value.trim().parse());
    Some((kind, values.collect::<Result<_, _>>().ok()?))
}

fn with_numbers(text: &str, new: &[f64]) -> String {
    let Some((kind, values)) = text.split_once(':') else {
        return text.to_owned();
    };
    let mut out = format!("{kind}:");
    for (index, old) in values.split_inclusive([',', '|']).enumerate() {
        match new.get(index) {
            Some(value) => {
                out += &(*value as f32).to_string();
                out.extend(old.chars().last().filter(|end| [',', '|'].contains(end)));
            }
            None => out += old,
        }
    }
    out
}

impl<'a> Nodes<'a> {
    /// The graph of `picture`.
    #[must_use]
    pub fn of(arena: &'a Arena, picture: EntityId) -> Self {
        let entity = arena
            .get_by_id(picture)
            .ok()
            .and_then(|entity| entity.property(LINK)?.as_entity())
            .and_then(|id| arena.get_by_id(id).ok())
            .filter(|entity| entity.ext::<NodeGraph>().is_some());
        let graph = entity
            .and_then(Entity::ext::<NodeGraph>)
            .map_or_else(|| Cow::Owned(start()), Cow::Borrowed);
        Self {
            arena,
            picture,
            entity,
            graph,
        }
    }

    /// The nodes and what connects them.
    #[must_use]
    pub fn graph(&self) -> &NodeGraph {
        &self.graph
    }

    /// The entity that keeps the graph, once something in it changed.
    #[must_use]
    pub fn id(&self) -> Option<EntityId> {
        self.entity.map(Entity::id)
    }

    /// Exports show the Output. A graph nobody touched is on, and is the
    /// canvas.
    #[must_use]
    pub fn on(&self) -> bool {
        self.entity
            .is_none_or(|entity| entity.property(OFF).and_then(Value::as_bool) != Some(true))
    }

    /// The Output node.
    #[must_use]
    pub fn output(&self) -> Option<NodeKey> {
        self.graph
            .nodes()
            .find(|(_, node)| Kind::of(node) == Some(Kind::Output))
            .map(|(key, _)| key)
    }

    fn kind(&self, key: NodeKey) -> Option<Kind> {
        self.graph.node(key).and_then(Kind::of)
    }

    fn text(&self, key: NodeKey, name: &str) -> Option<&str> {
        self.graph.node(key)?.params.str(name)
    }

    fn flag(&self, key: NodeKey, name: &str) -> bool {
        let value = self.graph.node(key).and_then(|node| node.params.get(name));
        value.and_then(Value::as_bool) == Some(true)
    }

    fn entity_of(&self, key: NodeKey, name: &str) -> Option<EntityId> {
        self.graph.node(key)?.params.get(name)?.as_entity()
    }

    /// The layer or folder a Layer node shows, while there is one.
    #[must_use]
    pub fn layer(&self, key: NodeKey) -> Option<EntityId> {
        self.entity_of(key, LAYER)
            .filter(|id| picture::picture_of(self.arena, *id) == Some(self.picture))
    }

    /// The camera a World pass node looks through, while there is one.
    #[must_use]
    pub fn camera(&self, key: NodeKey) -> Option<EntityId> {
        self.entity_of(key, CAMERA)
            .filter(|id| world::is_world(self.arena, *id))
            .filter(|id| picture::picture_of(self.arena, *id) == Some(self.picture))
    }

    /// The pass a World pass node shows.
    #[must_use]
    pub fn pass(&self, key: NodeKey) -> Pass {
        let word = self.text(key, PASS);
        let found = Pass::ALL.into_iter().find(|pass| Some(pass.word()) == word);
        found.unwrap_or(Pass::Stage(Stage::Color))
    }

    /// The picture of a Picture file node.
    #[must_use]
    pub fn file(&self, key: NodeKey) -> Option<EntityId> {
        self.entity_of(key, FILE)
            .filter(|id| doc::raster(self.arena, *id).is_some())
    }

    /// How a Merge node lays its top on its bottom.
    #[must_use]
    pub fn blend(&self, key: NodeKey) -> BlendMode {
        BlendMode::from_name_or_normal(self.text(key, BLEND).unwrap_or_default())
    }

    /// A Mask node goes by alpha, not by distance.
    #[must_use]
    pub fn by_alpha(&self, key: NodeKey) -> bool {
        self.flag(key, ALPHA)
    }

    /// A Mask node is turned round.
    #[must_use]
    pub fn inverted(&self, key: NodeKey) -> bool {
        self.flag(key, INVERT)
    }

    /// The name a node shows: its own kind, or what it stands for.
    #[must_use]
    pub fn name(&self, key: NodeKey) -> String {
        let named = |id: Option<EntityId>| {
            let now = id.and_then(|id| self.arena.get_by_id(id).ok());
            now.map(|entity| entity.name().to_owned())
                .or_else(|| self.text(key, NAME).map(str::to_owned))
        };
        let own = match self.kind(key) {
            Some(Kind::Layer) => named(self.layer(key)),
            Some(Kind::Picture) => named(self.file(key)),
            _ => None,
        };
        own.filter(|name| !name.is_empty())
            .or_else(|| self.kind(key).map(Kind::label))
            .unwrap_or_default()
    }

    /// What `name` of a node is at `time`.
    #[must_use]
    pub fn value(&self, key: NodeKey, knob: &Knob, time: Option<Time>) -> f64 {
        let still = || self.graph.node(key)?.params.f64(knob.name);
        self.keyed_value(&channel(key, knob.name), time)
            .or_else(still)
            .filter(|value| value.is_finite())
            .map_or(knob.initial, |value| value.clamp(knob.low, knob.high))
    }

    fn keyed_value(&self, channel: &str, time: Option<Time>) -> Option<f64> {
        let entity = self.entity.filter(|entity| motion::keyframes_on(entity))?;
        let curve = entity.ext::<Animation>()?.channel(channel)?;
        (!curve.keys().is_empty()).then(|| curve.sample(time.unwrap_or(Time::ZERO)))?
    }

    /// The correction of a Color node at `time`.
    #[must_use]
    pub fn filter(&self, key: NodeKey, time: Option<Time>) -> Filter {
        let text = self.text(key, CORRECTION).unwrap_or_default();
        let text = match numbers(text) {
            Some((_, mut values)) => {
                for (index, value) in values.iter_mut().enumerate() {
                    let channel = channel(key, &format!("{CORRECTION}.{index}"));
                    if let Some(keyed) = self.keyed_value(&channel, time) {
                        *value = keyed;
                    }
                }
                Cow::Owned(with_numbers(text, &values))
            }
            None => Cow::Borrowed(text),
        };
        Filter::from_text(&text).unwrap_or(Filter::HueSaturation {
            hue: 0.,
            saturation: 0.,
            luminosity: 0.,
        })
    }

    /// The names and values of everything on a node that can be keyed.
    fn channels(&self, key: NodeKey, time: Option<Time>) -> Vec<(String, f64)> {
        let kind = self.kind(key);
        if kind == Some(Kind::Color) {
            let text = self.filter(key, time).to_text().unwrap_or_default();
            let values = numbers(&text).map_or(Vec::new(), |(_, values)| values);
            let named = values.into_iter().enumerate();
            return named
                .map(|(index, value)| (channel(key, &format!("{CORRECTION}.{index}")), value))
                .collect();
        }
        kind.map_or(&[][..], Kind::knobs)
            .iter()
            .map(|knob| (channel(key, knob.name), self.value(key, knob, time)))
            .collect()
    }

    /// `true` if the node has values that keys can move.
    #[must_use]
    pub fn can_key(&self, key: NodeKey) -> bool {
        !self.channels(key, None).is_empty()
    }

    /// When the values of a node have a key.
    #[must_use]
    pub fn keys(&self, key: NodeKey) -> Vec<Time> {
        let Some(animation) = self.entity.and_then(Entity::ext::<Animation>) else {
            return Vec::new();
        };
        let own = channel(key, "");
        let mut out: Vec<Time> = animation
            .channels()
            .filter(|(name, _)| name.starts_with(&own))
            .flat_map(|(_, curve)| curve.keys().iter().map(|key| key.time))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// What is wrong with a node, if anything is.
    #[must_use]
    pub fn problem(&self, key: NodeKey) -> Option<Problem> {
        let kind = self.kind(key)?;
        let fed = |input: &str| self.graph.input_link(key, input);
        let name = || self.text(key, NAME).unwrap_or_default().to_owned();
        match kind {
            Kind::Canvas => None,
            Kind::Layer => match self.layer(key) {
                None => Some(Problem::NoLayer(name())),
                Some(layer) => self.draft(layer).then_some(Problem::Draft),
            },
            Kind::World => self.camera(key).is_none().then_some(Problem::NoCamera),
            Kind::Picture => self.file(key).is_none().then(|| Problem::NoFile(name())),
            Kind::Merge => {
                (fed("top").is_none() && fed("bottom").is_none()).then_some(Problem::NoInput)
            }
            Kind::Mask if !self.by_alpha(key) => {
                let from = fed("image").map(|link| link.from);
                match from {
                    None => Some(Problem::NoInput),
                    Some(from) => (!self.is_depth(from)).then_some(Problem::NoDepth),
                }
            }
            _ => fed("image").is_none().then_some(Problem::NoInput),
        }
    }

    fn draft(&self, layer: EntityId) -> bool {
        let style = self.arena.get_by_id(layer).map(picture::LayerStyle::of);
        style.is_ok_and(|style| style.draft)
    }

    fn is_depth(&self, key: NodeKey) -> bool {
        self.kind(key) == Some(Kind::World) && self.pass(key) == Pass::Depth
    }

    /// What exports show at `time`; `None` when that is just the canvas.
    fn result(&self, time: Option<Time>) -> Option<Plan> {
        let link = self.graph.input_link(self.output()?, "image")?;
        let plan = self.plan(link.from, time)?;
        let plain = [Step {
            op: Op::Source(Source::Canvas),
            inputs: [None; 3],
        }];
        (plan.steps != plain).then_some(plan)
    }

    /// Everything node `key` shows at `time`. For the Output it is what is
    /// connected to it. `None` for a node that is not there.
    #[must_use]
    pub fn plan(&self, key: NodeKey, time: Option<Time>) -> Option<Plan> {
        let mut last = key;
        if self.kind(key)? == Kind::Output {
            last = self.graph.input_link(key, "image")?.from;
        }
        // Only what the last one needs.
        let mut needed = vec![last];
        let mut at = 0;
        while let Some(&key) = needed.get(at) {
            for link in self.graph.links().filter(|link| link.to == key) {
                if !needed.contains(&link.from) {
                    needed.push(link.from);
                }
            }
            at += 1;
        }
        let order: Vec<NodeKey> = self
            .graph
            .order()
            .ok()?
            .into_iter()
            .filter(|key| needed.contains(key))
            .collect();
        let place = |key: NodeKey| order.iter().position(|other| *other == key);
        let steps = order.iter().map(|&key| {
            let mut inputs = [None; 3];
            let names = self.kind(key).map_or(&[][..], Kind::inputs);
            for (slot, name) in inputs.iter_mut().zip(names) {
                *slot = self.graph.input_link(key, name).and_then(|l| place(l.from));
            }
            Step {
                op: self.op(key, time),
                inputs,
            }
        });
        Some(Plan {
            steps: steps.collect(),
        })
    }

    fn op(&self, key: NodeKey, time: Option<Time>) -> Op {
        let kind = self.kind(key);
        let value = |index: usize| {
            let knob = &kind.map_or(&[][..], Kind::knobs)[index];
            self.value(key, knob, time) as f32
        };
        let source = |source: Option<Source>| Op::Source(source.unwrap_or(Source::Nothing));
        match kind {
            Some(Kind::Canvas) => source(Some(Source::Canvas)),
            Some(Kind::Layer) => {
                let layer = self.layer(key).filter(|layer| !self.draft(*layer));
                source(layer.map(Source::Layer))
            }
            Some(Kind::World) => {
                let pass = self.pass(key);
                source(self.camera(key).map(|camera| Source::World(camera, pass)))
            }
            Some(Kind::Picture) => source(self.file(key).map(Source::File)),
            Some(Kind::Merge) => Op::Merge {
                blend: self.blend(key),
                opacity: value(0) / 100.,
            },
            Some(Kind::Color) => Op::Color(Box::new(self.filter(key, time))),
            Some(Kind::Blur) => Op::Blur { radius: value(0) },
            Some(Kind::Glow) => Op::Glow {
                strength: value(0) / 100.,
                radius: value(1),
                threshold: value(2) / 100.,
            },
            Some(Kind::Transform) => Op::Transform {
                by: [value(0), value(1)],
                scale: value(2) / 100.,
                turn: value(3),
            },
            Some(Kind::Mask) => Op::Mask {
                depth: (!self.by_alpha(key)).then(|| [value(0), value(1)]),
                invert: self.inverted(key),
            },
            Some(Kind::Output) | None => source(None),
        }
    }

    // The entity to change, made and named by the picture if there is none.
    fn opened(&self, label: String) -> (Edit, EntityId) {
        if let Some(entity) = self.entity {
            return (Edit::new(label), entity.id());
        }
        let entity = Entity::empty(tr!("node-compositor"), sue_model::class::GRAPH)
            .with_ext(self.graph.clone().into_owned());
        let id = entity.id();
        let edit = Edit::new(label)
            .then(SpawnEntity::new(entity))
            .then(SetProperty::new(self.picture, LINK, Value::Entity(id)));
        (edit, id)
    }

    /// The edit that applies `ops` to the graph.
    #[must_use]
    pub fn change(&self, label: String, ops: Vec<GraphOp>) -> Edit {
        let (edit, id) = self.opened(label.clone());
        edit.then(GraphEdit::new(id, label, ops))
    }

    /// The edit that has exports show the Output, or not.
    #[must_use]
    pub fn turn(&self, on: bool) -> Edit {
        let label = match on {
            true => tr!("node-turn-on"),
            false => tr!("node-turn-off"),
        };
        let (edit, id) = self.opened(label);
        edit.then(SetProperty::new(id, OFF, !on))
    }

    /// The edit that adds a node at `position` standing for `what` (a
    /// layer or a camera), and its key.
    #[must_use]
    pub fn add(&self, kind: Kind, position: [f32; 2], what: Option<EntityId>) -> (Edit, NodeKey) {
        self.add_and(kind, position, what, |_| Vec::new())
    }

    /// Like [`add`](Self::add), with what else happens to the graph in
    /// the same step: the wires of the new node, room made for it.
    #[must_use]
    pub fn add_and(
        &self,
        kind: Kind,
        position: [f32; 2],
        what: Option<EntityId>,
        more: impl FnOnce(NodeKey) -> Vec<GraphOp>,
    ) -> (Edit, NodeKey) {
        let mut node = registry()
            .instantiate(kind.word(), position)
            .unwrap_or_else(|| Node::new(kind.word(), position));
        let property = match kind {
            Kind::World => CAMERA,
            _ => LAYER,
        };
        for (name, value) in what
            .map(|id| self.stands_for(property, id))
            .unwrap_or_default()
        {
            node.params.set(name, value);
        }
        let key = self.free();
        let label = tr!("node-add", name = kind.label());
        let mut ops = vec![GraphOp::Add(key, node)];
        ops.extend(more(key));
        (self.change(label, ops), key)
    }

    /// The edit that adds a node with a picture that came from a file.
    #[must_use]
    pub fn add_file(
        &self,
        position: [f32; 2],
        name: &str,
        pixels: RasterTile2D,
    ) -> (Edit, NodeKey) {
        let file = Entity::new(name, pixels).with_class(sue_model::class::IMAGE);
        let mut node = Node::new(Kind::Picture.word(), position);
        for (name, value) in [
            (FILE, Value::Entity(file.id())),
            (NAME, name.to_owned().into()),
        ] {
            node.params.set(name, value);
        }
        let key = self.free();
        let label = tr!("node-add", name = Kind::Picture.label());
        let edit = self.change(label, vec![GraphOp::Add(key, node)]);
        (edit.then(SpawnEntity::new(file)), key)
    }

    /// The edit that has a Picture File node show another file. The picture
    /// it had goes with it.
    #[must_use]
    pub fn set_file(&self, key: NodeKey, name: &str, pixels: RasterTile2D) -> Edit {
        let file = Entity::new(name, pixels).with_class(sue_model::class::IMAGE);
        let values = vec![
            (FILE.to_owned(), Value::Entity(file.id())),
            (NAME.to_owned(), name.to_owned().into()),
        ];
        let edit = self.put(key, values).then(SpawnEntity::new(file));
        match self.file(key) {
            Some(old) => edit.then(DespawnEntity::new(old)),
            None => edit,
        }
    }

    fn free(&self) -> NodeKey {
        self.graph.nodes().map(|(key, _)| key).max().unwrap_or(0) + 1
    }

    fn stands_for(&self, property: &str, id: EntityId) -> Vec<(String, Value)> {
        let name = self.arena.get_by_id(id).map_or("", Entity::name);
        vec![
            (property.to_owned(), Value::Entity(id)),
            (NAME.to_owned(), name.to_owned().into()),
        ]
    }

    fn put(&self, key: NodeKey, values: Vec<(String, Value)>) -> Edit {
        let ops = values
            .into_iter()
            .map(|(name, value)| GraphOp::SetParam(key, name, value))
            .collect();
        self.change(self.change_label(key), ops)
    }

    fn change_label(&self, key: NodeKey) -> String {
        let name = self.kind(key).map(Kind::label).unwrap_or_default();
        tr!("node-change", name = name)
    }

    /// The edit that has a Layer node show another layer or folder.
    #[must_use]
    pub fn set_layer(&self, key: NodeKey, layer: EntityId) -> Edit {
        self.put(key, self.stands_for(LAYER, layer))
    }

    /// The edit that has a World pass node look through another camera.
    #[must_use]
    pub fn set_camera(&self, key: NodeKey, camera: EntityId) -> Edit {
        self.put(key, self.stands_for(CAMERA, camera))
    }

    /// The edit that has a World pass node show another pass.
    #[must_use]
    pub fn set_pass(&self, key: NodeKey, pass: Pass) -> Edit {
        self.put(key, vec![(PASS.to_owned(), pass.word().into())])
    }

    /// The edit that sets how a Merge node blends.
    #[must_use]
    pub fn set_blend(&self, key: NodeKey, blend: BlendMode) -> Edit {
        self.put(key, vec![(BLEND.to_owned(), blend.name().into())])
    }

    /// The edit that has a Mask node go by alpha or by distance.
    #[must_use]
    pub fn set_by_alpha(&self, key: NodeKey, alpha: bool) -> Edit {
        self.put(key, vec![(ALPHA.to_owned(), alpha.into())])
    }

    /// The edit that turns a Mask node round.
    #[must_use]
    pub fn set_inverted(&self, key: NodeKey, invert: bool) -> Edit {
        self.put(key, vec![(INVERT.to_owned(), invert.into())])
    }

    /// The edit that sets values of a node. One that has keys gets a key
    /// at `time`.
    #[must_use]
    pub fn set(
        &self,
        key: NodeKey,
        values: &[(&str, f64)],
        time: Option<Time>,
        ease: motion::Ease,
    ) -> Edit {
        let named: Vec<_> = values
            .iter()
            .map(|(name, value)| (channel(key, name), (*name).to_owned(), *value))
            .collect();
        self.set_named(key, named, time, ease)
    }

    fn set_named(
        &self,
        key: NodeKey,
        values: Vec<(String, String, f64)>,
        time: Option<Time>,
        ease: motion::Ease,
    ) -> Edit {
        let (keyed, still): (Vec<_>, Vec<_>) = values
            .into_iter()
            .partition(|(channel, _, _)| self.keyed_value(channel, time).is_some());
        let still = still
            .into_iter()
            .map(|(_, name, value)| (name, Value::Float(value)));
        let edit = self.put(key, still.collect());
        let keyed: Vec<_> = keyed
            .iter()
            .map(|(name, _, v)| (name.as_str(), *v))
            .collect();
        match (self.id(), time) {
            (Some(id), Some(time)) if !keyed.is_empty() => {
                edit.then(motion::key(self.arena, id, time, &keyed, ease))
            }
            _ => edit,
        }
    }

    /// The edit that sets the correction of a Color node. Numbers with
    /// keys get one at `time`. Another kind of correction drops the keys.
    #[must_use]
    pub fn set_filter(
        &self,
        key: NodeKey,
        filter: &Filter,
        time: Option<Time>,
        ease: motion::Ease,
    ) -> Edit {
        let text = filter.to_text().unwrap_or_default();
        let old = self.filter(key, time).to_text().unwrap_or_default();
        let edit = self.put(key, vec![(CORRECTION.to_owned(), text.as_str().into())]);
        let Some(id) = self.id() else {
            return edit;
        };
        match (numbers(&text), numbers(&old), time) {
            (Some((kind, new)), Some((was, old)), Some(time))
                if kind == was && new.len() == old.len() =>
            {
                let moved: Vec<(String, f64)> = new
                    .into_iter()
                    .zip(old)
                    .enumerate()
                    .filter(|(_, (new, old))| new.to_bits() != old.to_bits())
                    .map(|(index, (new, _))| (channel(key, &format!("{CORRECTION}.{index}")), new))
                    .filter(|(channel, _)| self.keyed_value(channel, Some(time)).is_some())
                    .collect();
                if moved.is_empty() {
                    return edit;
                }
                let moved: Vec<_> = moved.iter().map(|(name, v)| (name.as_str(), *v)).collect();
                edit.then(motion::key(self.arena, id, time, &moved, ease))
            }
            (Some((kind, _)), Some((was, _)), _) if kind == was => edit,
            _ => self.without_keys(edit, id, key),
        }
    }

    /// The edit that keys every value of a node as it is at `time`.
    #[must_use]
    pub fn key_here(&self, key: NodeKey, time: Time, ease: motion::Ease) -> Edit {
        let values = self.channels(key, Some(time));
        let values: Vec<_> = values.iter().map(|(name, v)| (name.as_str(), *v)).collect();
        let (edit, id) = self.opened(tr!("add-keyframe"));
        edit.then(motion::key(self.arena, id, time, &values, ease))
    }

    /// The edit that takes the keys of a node at `time` away. The last one
    /// leaves its values where they are.
    #[must_use]
    pub fn unkey(&self, key: NodeKey, time: Time) -> Option<Edit> {
        let own = channel(key, "");
        let id = self.id()?;
        let gone = motion::delete_where(self.arena, id, &[time], tr!("delete-keyframe"), |name| {
            name.starts_with(&own)
        })?;
        if self.keys(key) != [time] {
            return Some(gone);
        }
        let still = match self.kind(key) {
            Some(Kind::Color) => {
                let text = self.filter(key, Some(time)).to_text().unwrap_or_default();
                vec![(CORRECTION.to_owned(), text.into())]
            }
            kind => kind
                .map_or(&[][..], Kind::knobs)
                .iter()
                .map(|knob| {
                    let value = self.value(key, knob, Some(time));
                    (knob.name.to_owned(), Value::Float(value))
                })
                .collect(),
        };
        Some(
            Edit::new(tr!("delete-keyframe"))
                .then(self.put(key, still))
                .then(gone),
        )
    }

    fn without_keys(&self, edit: Edit, id: EntityId, key: NodeKey) -> Edit {
        let own = channel(key, "");
        let times = self.keys(key);
        let gone = motion::delete_where(self.arena, id, &times, tr!("delete-keyframe"), |name| {
            name.starts_with(&own)
        });
        match gone {
            Some(gone) => edit.then(gone),
            None => edit,
        }
    }

    /// The edit that feeds node `from` into `input` of node `to`, in place
    /// of what fed it.
    ///
    /// # Errors
    /// When the wire would lead back to where it starts, or a node has no
    /// such socket.
    pub fn link(&self, from: NodeKey, to: NodeKey, input: &str) -> Result<Edit, String> {
        let link = wire(from, to, input);
        let known = registry().check_link(&self.graph, &link);
        let mut after = self.graph.clone().into_owned();
        if known.is_ok() {
            after.link(link.clone());
        }
        if known.is_err() || after.order().is_err() {
            return Err(tr!("node-loop"));
        }
        Ok(self.change(tr!("node-connect"), vec![GraphOp::Link(link)]))
    }

    /// The edit that takes what feeds `input` of a node off.
    #[must_use]
    pub fn unlink(&self, to: NodeKey, input: &str) -> Option<Edit> {
        let link = self.graph.input_link(to, input)?.clone();
        Some(self.change(tr!("node-disconnect"), vec![GraphOp::Unlink(link)]))
    }

    /// The edit that removes a node, its keys and its picture from a file.
    /// What fed it feeds what it fed. The Output stays.
    #[must_use]
    pub fn remove(&self, key: NodeKey) -> Option<Edit> {
        let kind = self.graph.node(key).map(Kind::of)?;
        if kind == Some(Kind::Output) {
            return None;
        }
        let label = tr!(
            "node-delete",
            name = kind.map(Kind::label).unwrap_or_default()
        );
        // What went into a mask is a picture, not a mask.
        let through = ["image", "bottom", "top"]
            .into_iter()
            .filter(|_| kind != Some(Kind::Mask))
            .find_map(|input| self.graph.input_link(key, input))
            .map(|link| link.from);
        let mut ops = vec![GraphOp::Remove(key)];
        if let Some(from) = through {
            let fed = self.graph.links().filter(|link| link.from == key);
            ops.extend(fed.map(|link| GraphOp::Link(wire(from, link.to, &link.input))));
        }
        let mut edit = self.change(label, ops);
        if let Some(id) = self.id() {
            edit = self.without_keys(edit, id, key);
        }
        if let Some(file) = self.file(key) {
            edit = edit.then(DespawnEntity::new(file));
        }
        Some(edit)
    }

    /// The nearest and the farthest surface a camera sees in `view`.
    #[must_use]
    pub fn distances(&self, camera: EntityId, view: Option<&FrameView>) -> Option<[f64; 2]> {
        let size = self
            .arena
            .get_by_id(self.picture)
            .ok()
            .and_then(picture::size)?;
        let seen =
            world::render::passes::surfaces(self.arena, self.picture, camera, size, view, None)?;
        let there = seen
            .depth
            .into_iter()
            .filter(|depth| *depth < render::NOWHERE);
        let range = there.fold(None, |range: Option<[f32; 2]>, depth| {
            let [near, far] = range.unwrap_or([depth; 2]);
            Some([near.min(depth), far.max(depth)])
        });
        range.map(|range| range.map(f64::from))
    }
}

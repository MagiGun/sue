//! Speech balloons keep their own paint and the lettering keeps its
//! editable layer. A pair of relations links just the intended shape
//! and words, even on a layer with several balloons. The reverse edge
//! distinguishes a copied pair from a copy of only one of its layers.

use super::*;
use crate::lettering::{self, Lettering};
use sue_core::txn::{RasterEdit, Relate};
use sue_core::{Arena, CHILD};
use sue_model::picture::LayerStyle;

mod drag;
pub(crate) use drag::Drag;
#[cfg(test)]
mod tests;

const WORDS: &str = "sue.paint.balloon_text";
const BALLOON: &str = "sue.paint.text_balloon";
const SHAPE: &str = "balloon.shape";
/// Per shape, the index of the balloon it trails, or -1 for a body.
/// Thought bubbles look just like little ellipses without this.
const TAILS: &str = "balloon.tails";

type Point = [f32; 2];
type Bounds = [f32; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Body {
    layer: EntityId,
    index: usize,
}

impl Body {
    fn link(self, edit: Edit, text: EntityId) -> Edit {
        let mut pair = Relation::new(self.layer, WORDS, text);
        pair.properties.set(SHAPE, Value::Int(self.index as i64));
        edit.then(Relate::new(pair))
            .then(Relate::new(Relation::new(text, BALLOON, self.layer)))
    }

    fn of_text(arena: &Arena, text: EntityId) -> Option<Self> {
        let links = arena.relations();
        let page = picture::picture_of(arena, text)?;
        let folder = doc::folder_of(arena, text);
        if arena.get_by_id(text).ok()?.class() != doc::TEXT {
            return None;
        }
        links.targets(text, BALLOON).into_iter().find_map(|layer| {
            let pair = links.get(layer, WORDS, text)?;
            let index = usize::try_from(pair.properties.get(SHAPE)?.as_i64()?).ok()?;
            (arena.get_by_id(layer).ok()?.class() == manga::BALLOON
                && picture::picture_of(arena, layer) == Some(page)
                && doc::folder_of(arena, layer) == folder)
                .then_some(Self { layer, index })
        })
    }

    fn words(self, arena: &Arena) -> Option<EntityId> {
        arena
            .relations()
            .targets(self.layer, WORDS)
            .into_iter()
            .find(|&id| Self::of_text(arena, id) == Some(self))
    }

    pub(crate) fn accepts_text(self, arena: &Arena) -> bool {
        editable(arena, self.layer) && self.words(arena).is_none()
    }
}

pub(crate) fn offset(arena: &Arena, id: EntityId) -> Point {
    arena.get_by_id(id).map_or([0.; 2], |entity| {
        LayerStyle::of(entity).offset.map(|v| v as f32)
    })
}

pub(crate) fn word_box(entity: &Entity) -> Option<Bounds> {
    let [x0, y0, x1, y1] = lettering::area_of(entity)?;
    let [x, y] = LayerStyle::of(entity).offset.map(|v| v as f32);
    Some([x0 + x, y0 + y, x1 + x, y1 + y])
}

fn visible(arena: &Arena, id: EntityId) -> bool {
    std::iter::once(id)
        .chain(doc::folders_around(arena, id))
        .all(|layer| {
            arena.get_by_id(layer).is_ok_and(|entity| {
                let style = LayerStyle::of(entity);
                style.visible && style.opacity > 0.
            })
        })
}

fn editable(arena: &Arena, id: EntityId) -> bool {
    visible(arena, id)
        && crate::anim::editing::range::layer_editable(arena, id)
        && std::iter::once(id)
            .chain(doc::folders_around(arena, id))
            .all(|layer| {
                arena
                    .get_by_id(layer)
                    .is_ok_and(|e| !crate::anim::motion::keyframes_on(e))
            })
}

fn contains([x0, y0, x1, y1]: Bounds, p: Pos2, reach: f32) -> bool {
    (x0 - reach..=x1 + reach).contains(&p.x) && (y0 - reach..=y1 + reach).contains(&p.y)
}

/// Require the centre and the four inner corners of the text. A long
/// caption crossing a small balloon or a box touching an ellipse corner
/// is not an instruction to bind the two objects.
fn encloses(shape: &Shape, [x0, y0, x1, y1]: Bounds) -> bool {
    let (x, y) = ((x0 + x1) * 0.5, (y0 + y1) * 0.5);
    let (dx, dy) = ((x1 - x0) * 0.3, (y1 - y0) * 0.3);
    [
        [x, y],
        [x - dx, y - dy],
        [x + dx, y - dy],
        [x + dx, y + dy],
        [x - dx, y + dy],
    ]
    .into_iter()
    .all(|point| shape.distance(point) <= 0.)
}

fn map_shape(shape: &mut Shape, map: impl Fn(Point) -> Point) {
    match shape {
        Shape::Ellipse(box_) | Shape::Rounded(box_) | Shape::Cloud(box_) | Shape::Flash(box_) => {
            let [x0, y0, x1, y1] = *box_;
            let [a, b] = map([x0, y0]);
            let [c, d] = map([x1, y1]);
            *box_ = [a, b, c, d];
        }
        Shape::Drawn(points) => {
            for p in points {
                *p = map(*p);
            }
        }
        Shape::Tail(points) => {
            for p in points {
                *p = map(*p);
            }
        }
    }
}

fn translate(shapes: &mut [Shape], [dx, dy]: Point) {
    if dx != 0. || dy != 0. {
        for shape in shapes {
            map_shape(shape, |[x, y]| [x + dx, y + dy]);
        }
    }
}

fn world_shapes(arena: &Arena, layer: EntityId) -> Vec<Shape> {
    let mut shapes = SuePaint::shapes_of(arena, layer);
    translate(&mut shapes, offset(arena, layer));
    shapes
}

fn owners(arena: &Arena, layer: EntityId, shapes: &[Shape]) -> Vec<Option<usize>> {
    let saved = arena.get_by_id(layer).ok().and_then(|e| e.property(TAILS));
    shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| {
            if let Some(Value::List(list)) = saved
                && let Some(owner) = list
                    .get(index)
                    .and_then(Value::as_i64)
                    .and_then(|i| usize::try_from(i).ok())
                && owner < index
                && shapes[owner].balloon().is_some()
            {
                return Some(owner);
            }
            // Handled triangles can also identify their parent by the base.
            let Shape::Tail([a, b, _]) = shape else {
                return None;
            };
            let base = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            shapes[..index]
                .iter()
                .rposition(|s| s.balloon().is_some() && s.distance(base) <= 0.)
        })
        .collect()
}

fn balloon_pixels(
    shapes: &[Shape],
    [width, height]: [u32; 2],
    line: f32,
    style: BalloonStyle,
) -> Vec<u8> {
    let mut pixels = manga::render_balloons(shapes, width, height, line);
    style.tint(&mut pixels);
    pixels
}

/// Keep the canonical shape coordinates in step with the pixels and
/// record only the changed rectangle in the undo history.
fn redraw(arena: &Arena, layer: EntityId, mut shapes: Vec<Shape>, label: &str) -> Option<Edit> {
    if !editable(arena, layer) {
        return None;
    }
    translate(&mut shapes, offset(arena, layer).map(|v| -v));
    let entity = arena.get_by_id(layer).ok()?;
    let before = doc::raster(arena, layer)?;
    if entity.class() != manga::BALLOON || before.format() != PixelFormat::Rgba8 {
        return None;
    }
    let encoded = manga::encode_shapes(&shapes);
    let (w, h) = (before.width(), before.height());
    let pixels = balloon_pixels(
        &manga::decode_shapes(&encoded),
        [w, h],
        SuePaint::line_of(arena, layer),
        BalloonStyle::of(entity),
    );
    let mut edit =
        Edit::new(label).then(SetProperty::new(layer, manga::SHAPES, Value::from(encoded)));
    if let Some(delta) = doc::diff_patch(before.bytes()?, &pixels, w, h) {
        edit = edit.then(RasterEdit::new(layer, label, vec![delta]));
    }
    Some(edit)
}

/// The other rows keep their stacking order and folder membership.
fn below_words(arena: &Arena, page: EntityId, text: EntityId, entity: Entity) -> SpawnEntity {
    let id = entity.id();
    let order = doc::key_below(arena, page, text);
    let spawn =
        SpawnEntity::new(entity).with_relation(Relation::new(page, CHILD, id).ordered(order));
    match doc::folder_of(arena, text) {
        Some(folder) => spawn.with_relation(Relation::new(folder, doc::MEMBER, id)),
        None => spawn,
    }
}

impl SuePaint {
    /// Insertion and automatic pairing are local to the folder in hand.
    fn speech_folder(&self, arena: &Arena) -> Option<EntityId> {
        let layer = self.layer()?;
        if doc::is_folder(arena, layer) {
            Some(layer)
        } else {
            doc::folder_of(arena, layer)
        }
    }

    /// Start text or a tail on a filled balloon, never an empty corner
    /// of its box, a thought bubble, or a hidden sibling. The active
    /// balloon takes precedence over another overlapping one.
    pub(crate) fn balloon_at(&self, arena: &Arena, p: Point) -> Option<(Body, Bounds)> {
        let page = self.picture()?;
        let current = self.layer();
        let folder = self.speech_folder(arena);
        let hit = |layer: EntityId| {
            if arena.get_by_id(layer).ok()?.class() != manga::BALLOON
                || doc::folder_of(arena, layer) != folder
                || !visible(arena, layer)
            {
                return None;
            }
            let shapes = world_shapes(arena, layer);
            let tails = owners(arena, layer, &shapes);
            shapes.iter().enumerate().rev().find_map(|(index, s)| {
                let bounds = s.balloon()?;
                (tails[index].is_none() && s.distance(p) <= 0.)
                    .then_some((Body { layer, index }, bounds))
            })
        };
        current.and_then(hit).or_else(|| {
            picture::layers(arena, page)
                .into_iter()
                .rev()
                .filter(|id| Some(*id) != current)
                .find_map(hit)
        })
    }

    /// A click on the letters can resume typing even when drawing the
    /// outline last left the balloon as the active layer.
    pub(crate) fn lettering_at(&self, arena: &Arena, p: Pos2) -> Option<(EntityId, Lettering)> {
        let selected = self.layer()?;
        let find = |layer: EntityId| {
            let entity = arena.get_by_id(layer).ok()?;
            if !contains(word_box(entity)?, p, 8.) || !visible(arena, layer) {
                return None;
            }
            let mut words = Lettering::of(entity)?;
            words.translate(offset(arena, layer));
            Some((layer, words))
        };
        find(selected).or_else(|| {
            arena
                .relations()
                .targets(selected, WORDS)
                .into_iter()
                .filter(|&text| Body::of_text(arena, text).is_some_and(|b| b.layer == selected))
                .find_map(find)
        })
    }

    pub(crate) fn add_balloon_text(
        &mut self,
        cx: &mut AppletContext<'_>,
        body: Body,
        words: &Lettering,
    ) -> bool {
        let arena = &cx.world.arena;
        let Some((page, [width, height], _)) = self.page(arena) else {
            return false;
        };
        if picture::picture_of(arena, body.layer) != Some(page)
            || !body.accepts_text(arena)
            || Self::shapes_of(arena, body.layer)
                .get(body.index)
                .and_then(Shape::balloon)
                .is_none()
        {
            return false;
        }
        let Some(layer) = lettering::text_layer(words, width, height) else {
            return false;
        };
        let text = layer.id();
        let spawn = doc::landed(arena, page, Some(body.layer), layer);
        let edit = body.link(Edit::new(tr!("edit-text")).then(spawn), text);
        if Self::apply(cx, edit) {
            self.sync_docs(&cx.world.arena);
            self.pick_layers(&cx.world.arena, &[text], crate::select::Op::Replace);
        }
        true
    }

    /// Find the lowest row that must remain in front. Multiple captions
    /// share the space safely, but only an unambiguous one is attached.
    fn enclosed_words(
        &self,
        arena: &Arena,
        page: EntityId,
        shape: &Shape,
    ) -> (Option<EntityId>, Option<EntityId>) {
        let folder = self.speech_folder(arena);
        let mut hits = picture::layers(arena, page).into_iter().filter(|&layer| {
            arena.get_by_id(layer).is_ok_and(|e| {
                e.class() == doc::TEXT
                    && doc::folder_of(arena, layer) == folder
                    && visible(arena, layer)
                    && word_box(e).is_some_and(|bounds| encloses(shape, bounds))
            })
        });
        let first = hits.next();
        let linked = first.filter(|&layer| {
            hits.next().is_none()
                && editable(arena, layer)
                && Body::of_text(arena, layer).is_none()
                && arena
                    .get_by_id(layer)
                    .is_ok_and(|e| !LayerStyle::of(e).clip && Lettering::of(e).is_some())
        });
        (first, linked)
    }

    /// A tail stays on its own balloon's layer even while its text is
    /// active. Ownership of the little ellipses of a thought tail is
    /// retained separately from the shape codec.
    fn add_tail(&mut self, cx: &mut AppletContext<'_>, body: Body, new: Vec<Shape>, label: &str) {
        let arena = &cx.world.arena;
        let mut shapes = world_shapes(arena, body.layer);
        let mut tails = owners(arena, body.layer, &shapes);
        shapes.extend(new);
        tails.resize(shapes.len(), Some(body.index));
        let Some(edit) = redraw(arena, body.layer, shapes, label) else {
            cx.fail(tr!("balloon-protected"));
            return;
        };
        let saved = Value::List(
            tails
                .into_iter()
                .map(|i| Value::Int(i.map_or(-1, |v| v as i64)))
                .collect(),
        );
        Self::apply(cx, edit.then(SetProperty::new(body.layer, TAILS, saved)));
    }

    /// A drawing can extend the active balloon layer when settings and
    /// stacking permit. Otherwise insert a new row under the words.
    pub(super) fn add_balloon_shapes(
        &mut self,
        cx: &mut AppletContext<'_>,
        new: Vec<Shape>,
        sub: &SubTool,
        label: &str,
        target: Option<Body>,
    ) {
        let arena = &cx.world.arena;
        let Some((page, size @ [width, height], _)) = self.page(arena) else {
            return;
        };
        if let Some(body) = target {
            self.add_tail(cx, body, new, label);
            return;
        }
        if self
            .speech_folder(arena)
            .is_some_and(|id| !editable(arena, id))
        {
            cx.fail(tr!("balloon-protected"));
            return;
        }
        let Some(shape) = new.first() else { return };
        let (below, link) = self.enclosed_words(arena, page, shape);
        let style = self.balloon_style(sub);
        let line = if sub.edge { sub.tip.size.max(0.5) } else { 0. };
        let existing = self.layer().filter(|&layer| {
            !sub.new_layer
                && arena.get_by_id(layer).is_ok_and(|entity| {
                    entity.class() == manga::BALLOON
                        && BalloonStyle::of(entity) == style
                        && (Self::line_of(arena, layer) - line).abs() < 0.01
                        && below.is_none_or(|text| {
                            let place =
                                |id| arena.relations().get(page, CHILD, id).map(|r| r.order);
                            place(layer) < place(text)
                        })
                })
        });
        let (body, edit) = if let Some(layer) = existing {
            let mut shapes = world_shapes(arena, layer);
            let body = Body {
                layer,
                index: shapes.len(),
            };
            shapes.extend(new);
            let Some(edit) = redraw(arena, layer, shapes, label) else {
                cx.fail(tr!("balloon-protected"));
                return;
            };
            (body, edit)
        } else {
            let encoded = manga::encode_shapes(&new);
            let pixels = balloon_pixels(&manga::decode_shapes(&encoded), size, line, style);
            let Ok(raster) = RasterTile2D::from_bytes(width, height, PixelFormat::Rgba8, pixels)
            else {
                return;
            };
            let entity = Entity::new(tr!("balloon"), raster)
                .with_class(manga::BALLOON)
                .with_property(manga::SHAPES, Value::from(encoded))
                .with_property(manga::LINE, Value::from(line))
                .with_property(BALLOON_LINE_COLOR, Value::from(hex(style.line)))
                .with_property(BALLOON_FILL_COLOR, Value::from(hex(style.fill)));
            let body = Body {
                layer: entity.id(),
                index: 0,
            };
            let spawn = match below {
                Some(text) => below_words(arena, page, text, entity),
                None => doc::landed(arena, page, self.layer(), entity),
            };
            (body, Edit::new(label).then(spawn))
        };
        let edit = match link {
            Some(text) => body.link(edit, text),
            None => edit,
        };
        if Self::apply(cx, edit) && existing.is_none() {
            self.sync_docs(&cx.world.arena);
            self.pick_layers(&cx.world.arena, &[body.layer], crate::select::Op::Replace);
        }
    }
}

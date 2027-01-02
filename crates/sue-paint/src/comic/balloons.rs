//! Speech balloons keep their own paint and the lettering keeps its
//! editable layer. A pair of relations links just the intended shape
//! and words, even on a layer with several balloons. The reverse edge
//! distinguishes a copied pair from a copy of only one of its layers.

use super::*;
use crate::lettering::{self, Lettering};
use sue_core::CHILD;
use sue_core::txn::Relate;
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

fn world_shapes(arena: &Arena, layer: EntityId) -> Vec<Shape> {
    let by = offset(arena, layer);
    let shapes = doc::comic::balloons(arena, layer);
    shapes.iter().map(|shape| shape.moved(by)).collect()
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

/// A new balloon layer with the balloons `shapes`, drawn as `pixels` with
/// a line this wide.
pub(super) fn layer(
    pixels: RasterTile2D,
    shapes: &[Shape],
    line: f32,
    style: BalloonStyle,
) -> Entity {
    let layer = Entity::new(tr!("balloon"), pixels)
        .with_class(manga::BALLOON)
        .with_property(manga::SHAPES, manga::encode_shapes(shapes))
        .with_property(manga::LINE, f64::from(line));
    (style.properties().into_iter())
        .fold(layer, |layer, (key, value)| layer.with_property(key, value))
}

/// The edit that gives balloon layer `layer` the balloons `shapes`, in
/// picture pixels.
fn redraw(arena: &Arena, layer: EntityId, shapes: &[Shape], label: &str) -> Result<Edit, String> {
    if !editable(arena, layer) {
        return Err(tr!("balloon-protected"));
    }
    let by = offset(arena, layer).map(|v| -v);
    let own: Vec<Shape> = shapes.iter().map(|shape| shape.moved(by)).collect();
    doc::comic::set_balloons(arena, layer, &own, label)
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
    /// balloon takes precedence over another overlapping one, then those of
    /// its folder; of another folder's only what shows there counts.
    pub(crate) fn balloon_at(&self, arena: &Arena, p: Point) -> Option<(Body, Bounds)> {
        let page = self.picture()?;
        let current = self.layer();
        let folder = self.speech_folder(arena);
        let hit = |layer: EntityId| {
            if arena.get_by_id(layer).ok()?.class() != manga::BALLOON || !visible(arena, layer) {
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
        let all = picture::layers(arena, page);
        let others = || all.iter().rev().copied();
        current
            .and_then(hit)
            .or_else(|| {
                others()
                    .filter(|id| doc::folder_of(arena, *id) == folder)
                    .find_map(hit)
            })
            .or_else(|| {
                let at = p.map(|value| value.floor() as i64);
                let painted = || self.layers_painted_in(arena, [at, at], drag::ON_SPEECH);
                others()
                    .find_map(hit)
                    .and_then(|_| painted().into_iter().find_map(hit))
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
            || doc::comic::balloons(arena, body.layer)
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
        let name = label.to_owned();
        let work = move |arena: &Arena| {
            let mut shapes = world_shapes(arena, body.layer);
            let mut tails = owners(arena, body.layer, &shapes);
            shapes.extend(new.iter().cloned());
            tails.resize(shapes.len(), Some(body.index));
            let edit = redraw(arena, body.layer, &shapes, &name)?;
            let owner = |tail: Option<usize>| Value::Int(tail.map_or(-1, |index| index as i64));
            let saved = Value::List(tails.into_iter().map(owner).collect());
            Ok((edit.then(SetProperty::new(body.layer, TAILS, saved)), ()))
        };
        self.comic_step(cx, label, work, |_, _, ()| ());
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
        let Some(page) = self.picture() else {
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
        let current = self.layer();
        let existing = current.filter(|&layer| {
            !sub.new_layer
                && arena.get_by_id(layer).is_ok_and(|entity| {
                    entity.class() == manga::BALLOON
                        && BalloonStyle::of(entity) == style
                        && (doc::comic::balloon_line(arena, layer) - line).abs() < 0.01
                        && below.is_none_or(|text| {
                            let place =
                                |id| arena.relations().get(page, CHILD, id).map(|r| r.order);
                            place(layer) < place(text)
                        })
                })
        });
        let name = label.to_owned();
        let work = move |arena: &Arena| {
            let (body, edit) = if let Some(layer) = existing {
                let mut shapes = world_shapes(arena, layer);
                let index = shapes.len();
                shapes.extend(new.iter().cloned());
                let edit = redraw(arena, layer, &shapes, &name)?;
                (Body { layer, index }, edit)
            } else {
                // Saved shapes are rounded: drawn as a file brings them back.
                let shapes = manga::decode_shapes(&manga::encode_shapes(&new));
                let pixels = doc::comic::balloon_raster(arena, page, &shapes, line, style)?;
                let entity = layer(pixels, &shapes, line, style);
                let body = Body {
                    layer: entity.id(),
                    index: 0,
                };
                let spawn = match below {
                    Some(text) => below_words(arena, page, text, entity),
                    None => doc::landed(arena, page, current, entity),
                };
                (body, Edit::new(&name).then(spawn))
            };
            let edit = match link {
                Some(text) => body.link(edit, text),
                None => edit,
            };
            Ok((edit, existing.is_none().then_some(body.layer)))
        };
        self.comic_step(cx, label, work, |paint, cx, made| {
            if let Some(layer) = made {
                paint.sync_docs(&cx.world.arena);
                paint.pick_layers(&cx.world.arena, &[layer], crate::select::Op::Replace);
            }
        });
    }
}

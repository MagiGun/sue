//! Stories: a comic, a manga or any work of many pages (Clip Studio Paint's
//! Story menu). A story is an entity of class [`STORY`] whose pages are
//! pictures, its ordered `sue.child` relations, first page first. Each page
//! is an ordinary picture, so it paints, saves and sits on the canvas like
//! any other, and every other studio reaches it by its id.

use sue_core::txn::{Batch, DespawnEntity, Relate, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, OrderKey, Relation, Value};
use sue_model::picture;

use crate::doc::{self, NewPicture};

mod borders;
pub use borders::{BorderSettings, InnerBorder};

/// The class of a story.
pub const STORY: &str = "sue.paint.story";
/// Which edge the pages are bound on: `right` (manga, read right to left)
/// or `left` (`Text`).
pub const BINDING: &str = "story.binding";
/// A page's bleed beyond its finished size, in millimeters (`Float`).
pub const PAGE_BLEED: &str = "page.bleed";
/// A page's inner border inside its finished size, in millimeters
/// (`Float`).
pub const PAGE_INNER: &str = "page.inner";
/// A page that is two facing pages combined (`Bool`, Combine Pages).
pub const SPREAD: &str = "page.spread";
/// The story's author (`Text`, Change Story Information).
pub const AUTHOR: &str = "story.author";
/// The number the first page has (`Int`).
pub const FIRST_NUMBER: &str = "story.first_number";
/// Pages show their folio, their page number (`Bool`).
pub const FOLIO: &str = "story.folio";
/// The folio's size in points (`Float`).
pub const FOLIO_SIZE: &str = "story.folio_size";
/// Where the folio sits: `outside` (the page's outer bottom corner) or
/// `center` (the middle of its bottom) (`Text`).
pub const FOLIO_PLACE: &str = "story.folio_place";
/// How the first page starts: `alone` (facing nothing) or `paired` (on
/// the bound side, facing the second page) (`Text`).
pub const START: &str = "story.start";

type Edit = Batch<sue_core::Arena>;

/// The story `picture` is a page of.
#[must_use]
pub fn story_of(arena: &Arena, picture: EntityId) -> Option<EntityId> {
    let parent = arena.relations().parent(picture, CHILD)?;
    arena
        .get_by_id(parent)
        .is_ok_and(|entity| entity.class() == STORY)
        .then_some(parent)
}

/// The pages of `story`, first first.
#[must_use]
pub fn pages(arena: &Arena, story: EntityId) -> Vec<EntityId> {
    arena
        .relations()
        .children(story)
        .into_iter()
        .filter(|id| arena.get_by_id(*id).is_ok_and(picture::is_picture))
        .collect()
}

/// `true` if the story is bound on the right (read right to left).
#[must_use]
pub fn bound_right(arena: &Arena, story: EntityId) -> bool {
    arena
        .get_by_id(story)
        .ok()
        .and_then(|entity| entity.property(BINDING))
        .and_then(Value::as_str)
        == Some("right")
}

/// The pages two by two as they face each other, by index: `[left, right]`.
/// The first page faces nothing, on the right of a left-bound book and on
/// the left of a right-bound one.
#[must_use]
pub fn spreads(count: usize, right_bound: bool) -> Vec<[Option<usize>; 2]> {
    spreads_from(count, right_bound, false)
}

/// [`spreads`], the first page `paired` with the second when the book
/// starts on the other side (Clip Studio Paint's start page).
#[must_use]
pub fn spreads_from(count: usize, right_bound: bool, paired: bool) -> Vec<[Option<usize>; 2]> {
    open_at(&vec![false; count], right_bound, paired)
}

/// [`spreads_from`] for a book in which some pages are two facing pages
/// combined (`combined`): one of those fills both sides of its spread, so
/// the page after it starts a new one.
fn open_at(combined: &[bool], right_bound: bool, paired: bool) -> Vec<[Option<usize>; 2]> {
    // The earlier page of a spread sits on the bound side.
    let (first, second) = if right_bound { (1, 0) } else { (0, 1) };
    let mut out = Vec::new();
    // The spread whose second side is still free.
    let mut half = (!paired).then_some([None, None]);
    let filled = |pair: &[Option<usize>; 2]| pair.iter().any(Option::is_some);
    for (index, both) in combined.iter().enumerate() {
        if *both {
            out.extend(half.take().filter(filled));
            out.push([Some(index); 2]);
        } else if let Some(mut pair) = half.take() {
            pair[second] = Some(index);
            out.push(pair);
        } else {
            let mut pair = [None, None];
            pair[first] = Some(index);
            half = Some(pair);
        }
    }
    out.extend(half.filter(filled));
    out
}

/// `true` if `page` is two facing pages combined ([`combine`]).
#[must_use]
pub fn is_spread(arena: &Arena, page: EntityId) -> bool {
    arena
        .get_by_id(page)
        .ok()
        .and_then(|entity| entity.property(SPREAD))
        .and_then(Value::as_bool)
        == Some(true)
}

/// `story`'s pages as they face each other in the open book, by index:
/// `[left, right]`, both the same for two pages combined.
#[must_use]
pub fn openings(arena: &Arena, story: EntityId) -> Vec<[Option<usize>; 2]> {
    let combined: Vec<bool> = pages(arena, story)
        .into_iter()
        .map(|page| is_spread(arena, page))
        .collect();
    open_at(
        &combined,
        bound_right(arena, story),
        starts_paired(arena, story),
    )
}

/// The first and the last page of the book each of `pages` is, counted
/// from 1: the same for one page, two in a row for two pages combined.
#[must_use]
pub fn numbers(arena: &Arena, pages: &[EntityId]) -> Vec<[usize; 2]> {
    let mut last = 0;
    pages
        .iter()
        .map(|page| {
            let first = last + 1;
            last = first + usize::from(is_spread(arena, *page));
            [first, last]
        })
        .collect()
}

/// [`numbers`] as people read them: `4`, or `4 - 5` for two combined.
#[must_use]
pub fn number_text([first, last]: [usize; 2]) -> String {
    if first == last {
        first.to_string()
    } else {
        format!("{first} - {last}")
    }
}

/// `true` if `story`'s first page is paired with its second.
#[must_use]
pub fn starts_paired(arena: &Arena, story: EntityId) -> bool {
    arena
        .get_by_id(story)
        .ok()
        .and_then(|entity| entity.property(START))
        .and_then(Value::as_str)
        == Some("paired")
}

/// How a story numbers its pages (Clip Studio Paint's folio).
#[derive(Clone, Debug, PartialEq)]
pub struct Folio {
    /// The numbers show.
    pub show: bool,
    /// Their size in points.
    pub size: f32,
    /// In the middle of the bottom; else at its outer corner.
    pub center: bool,
    /// The first page's number.
    pub first: i64,
}

impl Folio {
    /// `story`'s folio settings.
    #[must_use]
    pub fn of(arena: &Arena, story: EntityId) -> Self {
        let entity = arena.get_by_id(story).ok();
        let property = |key| entity.and_then(|entity| entity.property(key));
        Self {
            show: property(FOLIO).and_then(Value::as_bool).unwrap_or(false),
            size: property(FOLIO_SIZE).and_then(Value::as_f64).unwrap_or(9.0) as f32,
            center: property(FOLIO_PLACE).and_then(Value::as_str) == Some("center"),
            first: property(FIRST_NUMBER).and_then(Value::as_i64).unwrap_or(1),
        }
    }
}

/// A page's folios: what each says, where its middle goes (picture
/// pixels) and its size in pixels. One for a page, one at either side of
/// two pages combined, none when the page is in no story or its story
/// shows no folio.
#[must_use]
pub fn folios_for(arena: &Arena, page: EntityId) -> Vec<(String, [f32; 2], f32)> {
    folios(arena, page).unwrap_or_default()
}

fn folios(arena: &Arena, page: EntityId) -> Option<Vec<(String, [f32; 2], f32)>> {
    let story = story_of(arena, page)?;
    let folio = Folio::of(arena, story);
    if !folio.show {
        return None;
    }
    let pages = pages(arena, story);
    let index = pages.iter().position(|id| *id == page)?;
    let entity = arena.get_by_id(page).ok()?;
    let [w, h] = picture::size(entity)?.map(|side| side as f32);
    let number = |key| entity.property(key).and_then(Value::as_f64);
    let dpi = number(picture::DPI).unwrap_or(72.0) as f32;
    let mm = dpi / 25.4;
    let bleed = number(PAGE_BLEED).map_or(3.0 * mm, |value| value as f32 * mm);
    let inner = if InnerBorder::of(entity).is_some() {
        let borders = borders(arena, page)?;
        borders.trim[3] - borders.inner[3]
    } else {
        number(PAGE_INNER).map_or(10.0 * mm, |value| value as f32 * mm)
    };
    let size = folio.size * dpi / 72.0;
    // In the margin under the inner border, inside the finished page.
    let margin = if inner > size * 1.5 {
        inner / 2.0
    } else {
        size
    };
    let y = h - bleed - margin;
    let opening = openings(arena, story)
        .into_iter()
        .find(|pair| pair.contains(&Some(index)))?;
    let [first, last] = numbers(arena, &pages)[index];
    let sides: Vec<usize> = (0..2)
        .filter(|side| opening[*side] == Some(index))
        .collect();
    let part = w / sides.len() as f32;
    let places = sides.iter().enumerate().map(|(at, side)| {
        let x = if folio.center {
            part * (at as f32 + 0.5)
        } else if *side == 0 {
            bleed + margin + size
        } else {
            w - bleed - margin - size
        };
        // The later page of two is on the side away from the binding.
        let later = sides.len() == 2 && (*side == 1) != bound_right(arena, story);
        let number = if later { last } else { first };
        let text = (folio.first + number as i64 - 1).to_string();
        (text, [x, y], size)
    });
    Some(places.collect())
}

/// Draws `page`'s folios, if it shows any, onto its flattened pixels.
pub fn draw_folio(arena: &Arena, page: EntityId, flat: &mut sue_core::RasterTile2D) {
    for (text, at, size) in folios_for(arena, page) {
        let (width, height) = (flat.width(), flat.height());
        if let Some(bytes) = flat.bytes_mut() {
            sue_type::raster::draw_text(
                bytes,
                width,
                height,
                &sue_type::raster::TextSpec {
                    text: &text,
                    font: "",
                    size,
                    rgb: [0, 0, 0],
                    at,
                    center: true,
                    vertical: false,
                    tracking: 0.0,
                    leading: 0.0,
                    justify: sue_type::raster::Justify::Middle,
                    path: &[],
                    ruby: &[],
                    style: sue_type::raster::TextStyle::default(),
                },
            );
        }
    }
}

/// The order key that puts a page at `index` among `story`'s pages,
/// leaving `moving` out.
fn order_at(arena: &Arena, story: EntityId, index: usize, moving: Option<EntityId>) -> OrderKey {
    let keys: Vec<OrderKey> = pages(arena, story)
        .into_iter()
        .filter(|id| Some(*id) != moving)
        .filter_map(|id| {
            arena
                .relations()
                .get(story, CHILD, id)
                .map(|relation| relation.order)
        })
        .collect();
    let index = index.min(keys.len());
    let low = index.checked_sub(1).and_then(|at| keys.get(at));
    OrderKey::between(low, keys.get(index))
}

/// The edit that makes a story `name` of `count` new pages like `spec`,
/// the story's id and its pages' ids.
///
/// # Errors
/// If the page size is out of range.
pub fn create(
    spec: &NewPicture,
    count: usize,
    name: &str,
    right_bound: bool,
) -> Result<(Edit, EntityId, Vec<EntityId>), String> {
    let story = Entity::empty(name, STORY)
        .with_property(BINDING, if right_bound { "right" } else { "left" });
    let story_id = story.id();
    let mut edit = Edit::new(tr!("new", name = name)).then(SpawnEntity::new(story));
    let mut keys = OrderKey::sequence(None, count.max(1)).into_iter();
    let mut ids = Vec::new();
    for number in 1..=count.max(1) {
        let page = NewPicture {
            name: tr!("page", number = number),
            ..spec.clone()
        };
        let (spawn, id) = doc::create(&page)?;
        edit = edit.then(spawn).then(Relate::new(
            Relation::new(story_id, CHILD, id).ordered(keys.next().unwrap_or_default()),
        ));
        ids.push(id);
    }
    Ok((edit, story_id, ids))
}

/// The edit that makes `picture` the first page of a new story, and the
/// story's id.
#[must_use]
pub fn begin(arena: &Arena, picture: EntityId) -> (Edit, EntityId) {
    let name = arena
        .get_by_id(picture)
        .map_or_else(|_| tr!("story"), |entity| entity.name().to_owned());
    let story = Entity::empty(name, STORY).with_property(BINDING, "left");
    let id = story.id();
    let edit = Edit::new(tr!("new-story"))
        .then(SpawnEntity::new(story))
        .then(Relate::new(
            Relation::new(id, CHILD, picture).ordered(OrderKey::between(None, None)),
        ));
    (edit, id)
}

/// The edit that adds a blank page to `story` at `index`, the size,
/// resolution and paper of `like`, and the page's id.
///
/// # Errors
/// If `like` is not a picture.
pub fn add_page(
    arena: &Arena,
    story: EntityId,
    like: EntityId,
    index: usize,
) -> Result<(Edit, EntityId), String> {
    let entity = arena.get_by_id(like).map_err(|error| error.to_string())?;
    let [width, height] = picture::size(entity).ok_or(tr!("that-is-not-a-page"))?;
    let paper = doc::layers(arena, like)
        .into_iter()
        .find(|info| info.kind == picture::LayerKind::Paper)
        .and_then(|info| arena.get_by_id(info.id).ok())
        .map(picture::paper_color);
    let spec = NewPicture {
        name: tr!("page-3", value = pages(arena, story).len() + 1),
        width,
        height,
        dpi: entity
            .property(picture::DPI)
            .and_then(Value::as_f64)
            .unwrap_or(72.0),
        paper,
        timelapse: false,
        deep: picture::is_deep(entity),
    };
    let (spawn, id) = doc::create(&spec)?;
    let edit = Edit::new(tr!("add-page")).then(spawn).then(Relate::new(
        Relation::new(story, CHILD, id).ordered(order_at(arena, story, index, None)),
    ));
    Ok((edit, id))
}

/// The edit that copies `page` (every layer, under new ids) into `story`
/// right after it, and the copy's id.
///
/// # Errors
/// If `page` is gone.
pub fn duplicate_page(
    arena: &Arena,
    story: EntityId,
    page: EntityId,
) -> Result<(Edit, EntityId), String> {
    // Keep a page's masks and embedded images with their owners. Renew
    // references within the page together, leaving artwork in another
    // picture linked to the original source.
    let mut ids = vec![page];
    for layer in picture::layers(arena, page) {
        ids.push(layer);
        ids.extend(doc::mask_of(arena, layer));
        ids.extend(doc::linked::embedded(arena, layer));
    }
    // The mixer's keys are the page's own. Its sounds stay shared.
    if let Some(sequence) = crate::anim::timeline(arena, page) {
        let strips = crate::anim::audio::mix::entities(sequence);
        ids.extend(strips.into_iter().filter(|id| arena.get_by_id(*id).is_ok()));
    }
    ids.extend(crate::nodes::entities(arena, page));
    let mut copy =
        sue_core::Bundle::copy_from(arena, &ids, false).map_err(|error| error.to_string())?;
    let id = copy.renew_ids()[&page];
    if let Some(front) = copy.entities.iter_mut().find(|entity| entity.id() == id) {
        front.set_name(tr!("copy", source = front.name()));
        crate::cuts::as_new(front);
    }
    let index = pages(arena, story)
        .iter()
        .position(|known| *known == page)
        .map_or(usize::MAX, |at| at + 1);
    let label = tr!("duplicate-page");
    let edit = Edit::new(label.clone()).then(sue_core::InsertBundle::new(label, copy));
    let edit = edit.then(Relate::new(
        Relation::new(story, CHILD, id).ordered(order_at(arena, story, index, None)),
    ));
    Ok((edit, id))
}

/// The edit that combines `left` and `right`, two pages of `story`, into
/// one spread (Combine Pages): `left` widens to hold both, `right`'s
/// layers move onto it beside its own (its paper is let go) and `right`
/// leaves the story.
///
/// # Errors
/// If either is not a page, or they are the same page.
pub fn combine(
    arena: &Arena,
    story: EntityId,
    left: EntityId,
    right: EntityId,
) -> Result<Edit, String> {
    if left == right {
        return Err(tr!("pick-two-pages-to-combine"));
    }
    let size = |page: EntityId| {
        arena
            .get_by_id(page)
            .ok()
            .and_then(picture::size)
            .ok_or(tr!("that-is-not-a-page"))
    };
    let ([lw, lh], [rw, rh]) = (size(left)?, size(right)?);
    let mut edit = doc::resize_canvas(arena, left, [lw + rw, lh.max(rh)], [0, 0])?;
    edit = Edit::new(tr!("combine-pages")).then(edit);
    let mut order = arena.relations().next_order(left, CHILD);
    for info in doc::layers(arena, right) {
        if info.kind == picture::LayerKind::Paper {
            edit = edit.then(DespawnEntity::new(info.id));
            continue;
        }
        edit = edit
            .then(sue_core::txn::Unrelate::new(right, CHILD, info.id))
            .then(Relate::new(
                Relation::new(left, CHILD, info.id).ordered(order.clone()),
            ))
            .then(sue_core::txn::SetProperty::new(
                info.id,
                picture::X,
                info.style.offset[0] + i64::from(lw),
            ));
        order = OrderKey::between(Some(&order), None);
    }
    Ok(edit
        .then(sue_core::txn::SetProperty::new(left, SPREAD, true))
        .then(sue_core::txn::Unrelate::new(story, CHILD, right))
        .then(DespawnEntity::new(right)))
}

/// The edit that separates spread `page` of `story` into two pages at its
/// middle (Separate Pages): its left half stays, its right half becomes a
/// new page with the same layers, folders and paper, right after it, or
/// right before it in a story read from right to left. Returns the new
/// page.
///
/// # Errors
/// If `page` is not a page at least two pixels wide.
pub fn separate(
    arena: &Arena,
    story: EntityId,
    page: EntityId,
) -> Result<(Edit, EntityId), String> {
    let entity = arena.get_by_id(page).map_err(|error| error.to_string())?;
    let [width, height] = picture::size(entity).ok_or(tr!("that-is-not-a-page"))?;
    if width < 2 {
        return Err(tr!("page-too-narrow-separate"));
    }
    let half = width / 2;
    let mut fresh = Entity::empty(tr!("right", entity = entity.name()), entity.class());
    for (key, value) in entity.properties().iter() {
        // The graph names the layers of the left half.
        if key != crate::nodes::LINK {
            fresh = fresh.with_property(key, value.clone());
        }
    }
    let fresh = fresh
        .with_property(picture::WIDTH, i64::from(width - half))
        .with_property(SPREAD, false);
    let new_page = fresh.id();
    let after = usize::from(!bound_right(arena, story));
    let index = pages(arena, story)
        .iter()
        .position(|known| *known == page)
        .map_or(usize::MAX, |at| at + after);
    let mut edit = Edit::new(tr!("separate-pages"))
        .then(SpawnEntity::new(fresh))
        .then(Relate::new(
            Relation::new(story, CHILD, new_page).ordered(order_at(arena, story, index, None)),
        ))
        .then(sue_core::txn::SetProperty::new(
            page,
            picture::WIDTH,
            i64::from(half),
        ))
        .then(sue_core::txn::SetProperty::new(page, SPREAD, false));
    let mut copies: std::collections::HashMap<EntityId, EntityId> =
        std::collections::HashMap::new();
    let stack = doc::layers(arena, page);
    // The part of a layer's pixels between picture columns `from` and `to`.
    let cut = |info: &doc::LayerInfo, from: u32, to: u32| -> Option<sue_core::RasterTile2D> {
        let raster = doc::raster(arena, info.id)?;
        let [ox, oy] = info.style.offset;
        doc::shifted(raster, [to - from, height], [ox - i64::from(from), oy])
    };
    for info in &stack {
        let layer = arena
            .get_by_id(info.id)
            .map_err(|error| error.to_string())?;
        let mut copy = match (info.kind, cut(info, half, width)) {
            (picture::LayerKind::Raster, Some(right_part)) => {
                let left_part = cut(info, 0, half).ok_or(tr!("a-layer-will-not-separate"))?;
                edit = edit.then(sue_core::txn::ReplaceComponent::new(
                    info.id,
                    left_part,
                    tr!("separate-pages"),
                ));
                if info.style.offset != [0, 0] {
                    edit = edit
                        .then(sue_core::txn::SetProperty::new(info.id, picture::X, 0_i64))
                        .then(sue_core::txn::SetProperty::new(info.id, picture::Y, 0_i64));
                }
                // The right half is plain pixels: vector lines and text
                // stay with the left page.
                let class =
                    if layer.class() == crate::vector::CLASS || layer.class() == crate::doc::TEXT {
                        sue_model::class::LAYER
                    } else {
                        layer.class()
                    };
                Entity::new(layer.name(), right_part).with_class(class)
            }
            _ => Entity::empty(layer.name(), layer.class()),
        };
        for (key, value) in layer.properties().iter() {
            if key != picture::X && key != picture::Y {
                copy = copy.with_property(key, value.clone());
            }
        }
        let id = copy.id();
        copies.insert(info.id, id);
        edit = edit.then(
            SpawnEntity::new(copy)
                .with_relation(Relation::new(new_page, CHILD, id).ordered(info.order.clone())),
        );
    }
    for info in &stack {
        if let (Some(folder), Some(copy)) = (doc::folder_of(arena, info.id), copies.get(&info.id))
            && let Some(folder_copy) = copies.get(&folder)
        {
            edit = edit.then(Relate::new(Relation::new(*folder_copy, doc::MEMBER, *copy)));
        }
    }
    Ok((edit, new_page))
}

/// The edit that changes every page of `story` to `size` at `dpi` (each
/// page's pixels kept in the middle) with `bleed` and `inner` borders in
/// millimeters (Change Page Settings).
///
/// # Errors
/// If the size is out of range.
pub fn page_settings(
    arena: &Arena,
    story: EntityId,
    size: [u32; 2],
    dpi: f64,
    bleed: f64,
    inner: f64,
) -> Result<Edit, String> {
    let mut edit = Edit::new(tr!("change-page-settings"));
    for page in pages(arena, story) {
        let Some([w, h]) = arena.get_by_id(page).ok().and_then(picture::size) else {
            continue;
        };
        if [w, h] != size {
            let shift = [
                (i64::from(size[0]) - i64::from(w)) / 2,
                (i64::from(size[1]) - i64::from(h)) / 2,
            ];
            edit = edit.then(doc::resize_canvas(arena, page, size, shift)?);
        }
        // Changing the uniform inset in Change Page Settings replaces a
        // custom border. A resolution-only change keeps its dimensions.
        if let Ok(entity) = arena.get_by_id(page)
            && InnerBorder::of(entity).is_some()
            && BorderSettings::of(entity).inset_mm != inner
        {
            edit = InnerBorder::clear(edit, page);
        }
        edit = edit
            .then(sue_core::txn::SetProperty::new(page, picture::DPI, dpi))
            .then(sue_core::txn::SetProperty::new(page, PAGE_BLEED, bleed))
            .then(sue_core::txn::SetProperty::new(page, PAGE_INNER, inner));
    }
    Ok(edit)
}

/// Text to letter onto pages (Batch Import Text): blocks parted by blank
/// lines, each page's blocks parted from the next page's by a line of
/// `---` or a form feed.
#[must_use]
pub fn text_blocks(text: &str) -> Vec<Vec<String>> {
    let mut pages = vec![Vec::new()];
    let mut block: Vec<&str> = Vec::new();
    let finish = |block: &mut Vec<&str>, page: &mut Vec<String>| {
        if !block.is_empty() {
            page.push(block.join("\n"));
            block.clear();
        }
    };
    // A form feed is itself whitespace. Split before trimming so a
    // standalone break and one inside a line both advance the page.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, part) in text.split('\u{c}').enumerate() {
        if index > 0 {
            pages.push(Vec::new());
        }
        for line in part.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "---" {
                if let Some(page) = pages.last_mut() {
                    finish(&mut block, page);
                }
                if trimmed == "---" {
                    pages.push(Vec::new());
                }
            } else {
                block.push(line.trim_end());
            }
        }
        if let Some(page) = pages.last_mut() {
            finish(&mut block, page);
        }
    }
    while pages.last().is_some_and(Vec::is_empty) && pages.len() > 1 {
        pages.pop();
    }
    pages
}

/// The edit that takes `page`, its layers and its review notes away (undo
/// brings them back).
#[must_use]
pub fn delete_page(arena: &Arena, page: EntityId) -> Edit {
    let mut edit = crate::review::with_notes_gone(arena, page, Edit::new(tr!("delete-page")));
    for info in doc::layers(arena, page) {
        if let Some(mask) = doc::mask_of(arena, info.id)
            && arena
                .get_by_id(mask)
                .is_ok_and(|entity| entity.class() == doc::MASK_CLASS)
            && arena.relations().sources(mask, doc::MASK) == [info.id]
        {
            edit = edit.then(DespawnEntity::new(mask));
        }
        if let Some(image) = doc::linked::embedded(arena, info.id) {
            edit = edit.then(DespawnEntity::new(image));
        }
        edit = edit.then(DespawnEntity::new(info.id));
    }
    edit.then(DespawnEntity::new(page))
}

/// A project of its own with `page` alone in its story, numbered as it
/// was: what a page is in a folder several people draw a comic in.
#[must_use]
pub fn alone(arena: &Arena, page: EntityId) -> Arena {
    alone_with(arena, page, &[])
}

/// [`alone`], but the pages of `kept` stay in too. `page` keeps its number.
#[must_use]
pub fn alone_with(arena: &Arena, page: EntityId, kept: &[EntityId]) -> Arena {
    let mut alone = arena.clone();
    let Some(story) = story_of(arena, page) else {
        return alone;
    };
    let mut number = Folio::of(arena, story).first;
    let all = pages(arena, story);
    let numbers = numbers(arena, &all);
    let (mut before, mut found) = (0, false);
    for (other, [first, last]) in all.into_iter().zip(numbers) {
        if other == page {
            number += first as i64 - 1;
            found = true;
        } else if kept.contains(&other) {
            // One in front counts before `page`, a spread as two.
            before += if found {
                0
            } else {
                last as i64 - first as i64 + 1
            };
        } else if let Err(error) =
            sue_core::ReversibleTransaction::apply(&mut delete_page(&alone, other), &mut alone)
        {
            // It stays in, as a page too many.
            debug_assert!(false, "{error}");
        }
    }
    if let Ok(entity) = alone.get_by_id_mut(story) {
        entity
            .properties_mut()
            .set(FIRST_NUMBER, Value::from(number - before));
    }
    alone
}

/// The edit that moves `page` to position `index` of `story`.
#[must_use]
pub fn move_page(arena: &Arena, story: EntityId, page: EntityId, index: usize) -> Option<Edit> {
    let now = pages(arena, story)
        .iter()
        .position(|known| *known == page)?;
    if now == index {
        return None;
    }
    Some(Edit::new(tr!("move-page")).then(Relate::new(
        Relation::new(story, CHILD, page).ordered(order_at(arena, story, index, Some(page))),
    )))
}

/// A page's borders in picture pixels, each `[left, top, right, bottom]`:
/// where the printed page is cut (`trim`, the bleed inside the canvas
/// edge) and the default border inside it (`inner`), where panels go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Borders {
    /// The finished page: the canvas less its bleed.
    pub trim: [f32; 4],
    /// The default border: the finished page less its inner border.
    pub inner: [f32; 4],
}

/// The bleed a page has when it says none, in millimeters.
pub const DEFAULT_BLEED_MM: f64 = 3.0;
/// The inner border a page has when it says none, in millimeters.
pub const DEFAULT_INNER_MM: f64 = 10.0;

/// Printed pages have borders by default. A standalone picture only
/// has them after the artist sets a border explicitly.
#[must_use]
pub fn borders(arena: &Arena, page: EntityId) -> Option<Borders> {
    let entity = arena.get_by_id(page).ok()?;
    let settings = BorderSettings::of(entity);
    if settings.inner.is_none() {
        story_of(arena, page)?;
    }
    let dpi = entity
        .property(picture::DPI)
        .and_then(Value::as_f64)
        .unwrap_or(72.0);
    Some(settings.borders(picture::size(entity)?, dpi))
}

/// Where each of `count` pages stands in the Page Manager's webtoon view:
/// `(column, row)`, pages running down a column of `rows` and on to the
/// next. Column 0 is the first one read: on the right when
/// `right_to_left`, so the caller places columns from that side.
#[must_use]
pub fn webtoon_slots(count: usize, rows: usize) -> Vec<(usize, usize)> {
    let rows = rows.max(1);
    (0..count)
        .map(|index| (index / rows, index % rows))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::ReversibleTransaction;
    use sue_core::UndoStack;

    fn spec() -> NewPicture {
        NewPicture {
            width: 40,
            height: 60,
            ..NewPicture::default()
        }
    }

    #[test]
    fn a_page_knows_its_cut_and_its_default_border() {
        let mut arena = Arena::new();
        let mut spec = spec();
        spec.width = 254;
        spec.height = 400;
        let (mut edit, _, ids) = create(&spec, 1, "Borders", false).unwrap();
        edit.apply(&mut arena).unwrap();
        let page = ids[0];
        let dpi = arena
            .get_by_id(page)
            .unwrap()
            .property(picture::DPI)
            .and_then(Value::as_f64)
            .unwrap_or(72.0);
        // Set 2 mm of bleed and 5 mm inside, at the page's resolution.
        let mm = dpi / 25.4;
        let mut set = Edit::new("borders")
            .then(sue_core::txn::SetProperty::new(page, PAGE_BLEED, 2.0))
            .then(sue_core::txn::SetProperty::new(page, PAGE_INNER, 5.0));
        set.apply(&mut arena).unwrap();
        let borders = borders(&arena, page).unwrap();
        let near = |a: f32, b: f64| (f64::from(a) - b).abs() < 0.01;
        assert!(near(borders.trim[0], 2.0 * mm), "{borders:?}");
        assert!(near(borders.trim[3], 400.0 - 2.0 * mm), "{borders:?}");
        assert!(near(borders.inner[1], 7.0 * mm), "{borders:?}");
        assert!(near(borders.inner[2], 254.0 - 7.0 * mm), "{borders:?}");
        // A picture in no story is never cut.
        let (mut lone, alone) = doc::create(&spec).unwrap();
        lone.apply(&mut arena).unwrap();
        assert_eq!(super::borders(&arena, alone), None);
    }

    #[test]
    fn webtoon_pages_run_down_their_columns() {
        assert_eq!(
            webtoon_slots(5, 2),
            vec![(0, 0), (0, 1), (1, 0), (1, 1), (2, 0)]
        );
        // Room for no row still shows each page, one to a column.
        assert_eq!(webtoon_slots(2, 0), vec![(0, 0), (1, 0)]);
        assert!(webtoon_slots(0, 3).is_empty());
    }

    /// The ids in `arena` and every relation with its order, sorted: what
    /// moving a page may change.
    fn state(arena: &Arena) -> (Vec<EntityId>, Vec<String>) {
        let mut ids: Vec<EntityId> = arena.iter().map(|(_, entity)| entity.id()).collect();
        ids.sort();
        let mut relations: Vec<String> = arena
            .relations()
            .iter()
            .map(|relation| {
                format!(
                    "{:?} {} {:?} {:?}",
                    relation.from, relation.kind, relation.to, relation.order
                )
            })
            .collect();
        relations.sort();
        (ids, relations)
    }

    #[test]
    fn moving_a_page_undoes_and_redoes_exactly() {
        let mut arena = Arena::new();
        let (mut edit, story, ids) = create(&spec(), 3, "Order", false).unwrap();
        edit.apply(&mut arena).unwrap();
        let mut history = UndoStack::new();
        let before = state(&arena);
        let edit = move_page(&arena, story, ids[2], 0).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(pages(&arena, story), vec![ids[2], ids[0], ids[1]]);
        let after = state(&arena);
        history.undo(&mut arena).unwrap();
        assert_eq!(state(&arena), before);
        assert_eq!(pages(&arena, story), ids);
        history.redo(&mut arena).unwrap();
        assert_eq!(state(&arena), after);
        // Where it already is: nothing to do.
        assert!(move_page(&arena, story, ids[2], 0).is_none());
    }

    #[test]
    fn two_pages_combine_into_a_spread_and_separate_again() {
        let mut arena = Arena::new();
        let (mut edit, story, ids) = create(&spec(), 2, "Spread", false).unwrap();
        edit.apply(&mut arena).unwrap();
        // A dot on each page's ink layer.
        let ink = |arena: &Arena, page: EntityId| {
            doc::layers(arena, page)
                .into_iter()
                .find(|info| info.kind == picture::LayerKind::Raster)
                .unwrap()
                .id
        };
        for (page, shade) in [(ids[0], 10_u8), (ids[1], 20_u8)] {
            let layer = ink(&arena, page);
            doc::raster_mut(&mut arena, layer)
                .unwrap()
                .bytes_mut()
                .unwrap()[..4]
                .copy_from_slice(&[shade, 0, 0, 255]);
        }
        let mut combined = combine(&arena, story, ids[0], ids[1]).unwrap();
        combined.apply(&mut arena).unwrap();
        assert_eq!(pages(&arena, story), vec![ids[0]]);
        assert_eq!(
            arena.get_by_id(ids[0]).ok().and_then(picture::size),
            Some([80, 60])
        );
        let flat =
            crate::composite::flatten(&arena, ids[0], crate::composite::RenderOptions::default())
                .unwrap();
        let bytes = flat.bytes().unwrap();
        assert_eq!(bytes[0], 10, "the left page's dot");
        assert_eq!(bytes[40 * 4], 20, "the right page's dot beside it");
        let (mut apart, right) = separate(&arena, story, ids[0]).unwrap();
        apart.apply(&mut arena).unwrap();
        assert_eq!(pages(&arena, story), vec![ids[0], right]);
        // Read from right to left, the right half comes first again.
        apart.revert(&mut arena).unwrap();
        let mut turn = sue_core::txn::SetProperty::new(story, BINDING, "right");
        turn.apply(&mut arena).unwrap();
        let (mut manga, first) = separate(&arena, story, ids[0]).unwrap();
        manga.apply(&mut arena).unwrap();
        assert_eq!(pages(&arena, story), vec![first, ids[0]]);
        manga.revert(&mut arena).unwrap();
        turn.revert(&mut arena).unwrap();
        apart.apply(&mut arena).unwrap();
        assert_eq!(
            arena.get_by_id(right).ok().and_then(picture::size),
            Some([40, 60])
        );
        let flat =
            crate::composite::flatten(&arena, right, crate::composite::RenderOptions::default())
                .unwrap();
        assert_eq!(
            flat.bytes().unwrap()[0],
            20,
            "the dot is back on its own page"
        );
        apart.revert(&mut arena).unwrap();
        combined.revert(&mut arena).unwrap();
        assert_eq!(pages(&arena, story), ids);
    }

    #[test]
    fn text_splits_into_blocks_and_pages() {
        let pages = text_blocks("Hello\nthere\n\nSecond\n---\nNext page\n\n\n");
        assert_eq!(
            pages,
            vec![
                vec!["Hello\nthere".to_owned(), "Second".to_owned()],
                vec!["Next page".to_owned()]
            ]
        );
    }

    #[test]
    fn story_text_keeps_inline_and_standalone_page_breaks() {
        let pages = text_blocks("\u{feff}First\r\n\u{c}\r\nSecond\u{c}Third\u{c}\u{c}Fifth");
        assert_eq!(pages.len(), 5);
        assert_eq!(pages[0], ["First"]);
        assert_eq!(pages[1], ["Second"]);
        assert_eq!(pages[2], ["Third"]);
        assert!(pages[3].is_empty());
        assert_eq!(pages[4], ["Fifth"]);
    }

    #[test]
    fn a_story_keeps_its_pages_in_order_through_every_edit() {
        let mut arena = Arena::new();
        let mut history: UndoStack<Arena> = UndoStack::new();
        let (edit, story, ids) = create(&spec(), 3, "Chapter 1", true).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(pages(&arena, story), ids);
        assert!(bound_right(&arena, story));
        assert_eq!(story_of(&arena, ids[1]), Some(story));
        assert_eq!(doc::layers(&arena, ids[0]).len(), 2, "paper and a layer");

        // Add a page second, duplicate the first, move the last to the front.
        let (edit, added) = add_page(&arena, story, ids[0], 1).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(pages(&arena, story)[1], added);
        let (edit, copy) = duplicate_page(&arena, story, ids[0]).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(pages(&arena, story)[1], copy, "right after its page");
        assert_eq!(doc::layers(&arena, copy).len(), 2);
        let last = *pages(&arena, story).last().unwrap();
        let edit = move_page(&arena, story, last, 0).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(pages(&arena, story)[0], last);
        assert_eq!(pages(&arena, story).len(), 5);

        // Deleting a page takes its layers too; undo brings it all back.
        let layers = doc::layers(&arena, copy).len();
        let entities = arena.len();
        let edit = delete_page(&arena, copy);
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(arena.len(), entities - 1 - layers);
        assert!(!pages(&arena, story).contains(&copy));
        history.undo(&mut arena).unwrap();
        assert!(pages(&arena, story).contains(&copy));
        assert_eq!(doc::layers(&arena, copy).len(), layers);
        // Undo all the way: nothing left.
        while history.undo(&mut arena).unwrap() {}
        assert!(arena.get_by_id(story).is_err());
    }

    #[test]
    fn a_picture_becomes_the_first_page_of_a_new_story() {
        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&spec()).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(story_of(&arena, picture), None);
        let (mut edit, story) = begin(&arena, picture);
        edit.apply(&mut arena).unwrap();
        assert_eq!(pages(&arena, story), vec![picture]);
        assert!(!bound_right(&arena, story));
    }

    #[test]
    fn spreads_face_each_other_by_binding() {
        // A left-bound book: page 1 alone on the right, then 2 | 3, 4 | 5.
        assert_eq!(
            spreads(5, false),
            vec![[None, Some(0)], [Some(1), Some(2)], [Some(3), Some(4)]]
        );
        // A right-bound manga: page 1 alone on the left, then 3 | 2.
        assert_eq!(
            spreads(4, true),
            vec![[Some(0), None], [Some(2), Some(1)], [None, Some(3)]]
        );
        assert!(spreads(0, true).is_empty());
        // Starting paired: page 1 faces page 2.
        assert_eq!(
            spreads_from(3, false, true),
            vec![[Some(0), Some(1)], [Some(2), None]]
        );
        assert_eq!(spreads_from(2, true, true), vec![[Some(1), Some(0)]]);
    }

    #[test]
    fn two_pages_combined_count_as_two() {
        let mut arena = Arena::new();
        let book = NewPicture {
            width: 400,
            height: 600,
            ..NewPicture::default()
        };
        let (mut edit, story, ids) = create(&book, 6, "Book", false).unwrap();
        edit.apply(&mut arena).unwrap();
        assert_eq!(openings(&arena, story), spreads(6, false));
        // Pages 2 and 3 of a book bound on the left.
        let mut combined = combine(&arena, story, ids[1], ids[2]).unwrap();
        combined.apply(&mut arena).unwrap();
        let now = pages(&arena, story);
        assert_eq!(now, vec![ids[0], ids[1], ids[3], ids[4], ids[5]]);
        assert_eq!(
            openings(&arena, story),
            vec![
                [None, Some(0)],
                [Some(1), Some(1)],
                [Some(2), Some(3)],
                [Some(4), None]
            ],
            "the pages after it still face each other"
        );
        let numbers = numbers(&arena, &now);
        assert_eq!(numbers, vec![[1, 1], [2, 3], [4, 4], [5, 5], [6, 6]]);
        assert_eq!(number_text(numbers[1]), "2 - 3");
        assert_eq!(number_text(numbers[2]), "4");
        // The page numbers printed on them go on counting right.
        for (key, value) in [(FOLIO, Value::from(true)), (FOLIO_SIZE, Value::from(30.0))] {
            let entity = arena.get_by_id_mut(story).unwrap();
            entity.properties_mut().set(key, value);
        }
        let said = |arena: &Arena| -> Vec<Vec<String>> {
            now.iter()
                .map(|page| {
                    let folios = folios_for(arena, *page);
                    folios.into_iter().map(|(text, ..)| text).collect()
                })
                .collect()
        };
        assert_eq!(
            said(&arena),
            [vec!["1"], vec!["2", "3"], vec!["4"], vec!["5"], vec!["6"]]
        );
        let both = folios_for(&arena, now[1]);
        assert!(both[0].1[0] < 400.0 && both[1].1[0] > 400.0, "{both:?}");
        // Bound on the right, the earlier page is on the right.
        let mut turn = sue_core::txn::SetProperty::new(story, BINDING, "right");
        turn.apply(&mut arena).unwrap();
        assert_eq!(said(&arena)[1], ["3", "2"]);
        // A page alone in a project of its own keeps its number.
        let alone = alone(&arena, now[2]);
        assert_eq!(folios_for(&alone, now[2])[0].0, "4");
    }

    #[test]
    fn folios_number_pages_on_their_outer_corners() {
        let mut arena = Arena::new();
        let book = NewPicture {
            width: 400,
            height: 600,
            ..NewPicture::default()
        };
        let (mut edit, story, ids) = create(&book, 2, "Book", false).unwrap();
        edit.apply(&mut arena).unwrap();
        let (picture, second) = (ids[0], ids[1]);
        let folio_for = |arena: &Arena, page| folios_for(arena, page).pop();
        assert_eq!(folio_for(&arena, picture), None, "off unless asked for");
        let story_entity = arena.get_by_id_mut(story).unwrap();
        story_entity.properties_mut().set(FOLIO, Value::from(true));
        story_entity
            .properties_mut()
            .set(FIRST_NUMBER, Value::from(5_i64));
        story_entity
            .properties_mut()
            .set(FOLIO_SIZE, Value::from(30.0));
        let (one, at_one, _) = folio_for(&arena, picture).unwrap();
        let (two, at_two, _) = folio_for(&arena, second).unwrap();
        assert_eq!((one.as_str(), two.as_str()), ("5", "6"));
        // A left-bound book: page 1 alone on the right, page 2 on the left.
        assert!(at_one[0] > at_two[0]);
        let entity = arena.get_by_id(picture).unwrap();
        let [w, h] = picture::size(entity).unwrap();
        let mut flat = sue_core::RasterTile2D::from_bytes(
            w,
            h,
            sue_core::PixelFormat::Rgba8,
            vec![255; (w * h * 4) as usize],
        )
        .unwrap();
        draw_folio(&arena, picture, &mut flat);
        let dark = flat
            .bytes()
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[0] < 100)
            .count();
        assert!(dark > 10, "the number is drawn: {dark}");
    }
}

//! Several text boxes on one text layer. Clip Studio keeps the first in
//! the columns of an ordinary text layer and the others in three more,
//! each a row of items with their length in front.
//!
//! Sue has one text to a layer. So such a layer comes in as a folder of
//! text layers that carries the native row ([`split`]), and goes out as
//! the one layer it was ([`join`]) while every layer in the folder is a
//! text Clip Studio can hold that way.

use super::super::ClipLayer;
use super::super::kinds::ClipContent;
use super::super::model::{ClipDrawColor, FOLDER};
use super::super::schema::composite_of;
use super::{
    Columns, DRAWN, Value, as_clip_studio_reads, clip_studio_fit, column, content_of_columns,
    le32_at, records_of, short_records, text_columns, text_of,
};

const STRING: &str = "TextLayerString";
const ATTRIBUTES: &str = "TextLayerAttributes";
const SHORT: &str = "TextLayerAddAttributesV01";
const STRINGS: &str = "TextLayerStringArray";
const STYLES: &str = "TextLayerAttributesArray";
const SHORTS: &str = "TextLayerAddAttributesV01Array";
/// The columns that hold the boxes.
const TEXT: [&str; 6] = [STRING, ATTRIBUTES, SHORT, STRINGS, STYLES, SHORTS];
/// More boxes than this on one layer is a broken file.
const MOST: usize = 4096;

/// A text layer with several boxes, taken apart.
#[derive(Clone, Debug, PartialEq)]
pub struct Boxes {
    /// A closed folder with the layer's row, effects and pixels.
    pub folder: ClipLayer,
    /// A text layer for each box with words, bottom first.
    pub lines: Vec<ClipLayer>,
}

fn blob<'a>(columns: &'a Columns, name: &str) -> Option<&'a [u8]> {
    column(columns, name)
        .and_then(Value::bytes)
        .filter(|bytes| !bytes.is_empty())
}

fn unpack(mut bytes: &[u8]) -> Option<Vec<&[u8]>> {
    let mut items = Vec::new();
    while !bytes.is_empty() {
        let end = usize::try_from(le32_at(bytes, 0)?).ok()?.checked_add(4)?;
        items.push(bytes.get(4..end)?);
        bytes = &bytes[end..];
        if items.len() > MOST {
            return None;
        }
    }
    Some(items)
}

fn pack<'a>(items: impl Iterator<Item = &'a [u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    for item in items {
        out.extend(u32::try_from(item.len()).unwrap_or(u32::MAX).to_le_bytes());
        out.extend(item);
    }
    out
}

/// The short lists of the boxes after the first, each as the column of a
/// single box has it, with the length in front. `None` for a list laid
/// out another way. The flag says whether the length was there already.
fn shorts(columns: &Columns, count: usize) -> Option<(Vec<Vec<u8>>, bool)> {
    let items = unpack(blob(columns, SHORTS)?)?;
    if items.len() != count {
        return None;
    }
    if items.iter().all(|item| short_records(item).is_some()) {
        return Some((items.into_iter().map(<[u8]>::to_vec).collect(), true));
    }
    items
        .iter()
        .all(|item| records_of(item).is_some_and(|list| !list.is_empty()))
        .then(|| {
            let lists = items.iter().map(|item| pack(std::iter::once(*item)));
            (lists.collect(), false)
        })
}

/// Whether every column about the boxes is one Sue can write again.
fn understood(columns: &Columns, count: usize) -> bool {
    (blob(columns, SHORTS).is_none() || shorts(columns, count).is_some())
        && columns.iter().all(|(name, _)| {
            !name.starts_with("TextLayer")
                || !name.contains("Array")
                || TEXT.contains(&name.as_str())
                || blob(columns, name).is_none()
        })
}

fn effect(name: &str) -> bool {
    name.starts_with("LayerEffect")
}

/// What a line of a layer keeps of its row.
fn shared(name: &str) -> bool {
    effect(name)
        || [
            "TextLayer",
            "DrawToRender",
            "MoveOffsetAndExpandType",
            "MaterialContentType",
            "LayerColorTypeIndex",
        ]
        .iter()
        .any(|start| name.starts_with(start))
            && !TEXT.contains(&name)
            && !name.contains("Array")
}

/// The text layers in the boxes of `layer`. `None` for a layer with one
/// box, and for boxes that do not read as such: their columns stay on
/// the layer as they are.
#[must_use]
pub fn split(layer: &ClipLayer) -> Option<Boxes> {
    let columns = &layer.columns;
    let strings = unpack(blob(columns, STRINGS)?)?;
    let styles = unpack(blob(columns, STYLES)?)?;
    if strings.is_empty() || strings.len() != styles.len() {
        return None;
    }
    let first = column(columns, STRING).and_then(Value::bytes)?;
    let extra = shorts(columns, strings.len()).map(|(lists, _)| lists);
    let mut lines = Vec::new();
    for (index, (words, style)) in std::iter::once((first, blob(columns, ATTRIBUTES)?))
        .chain(strings.into_iter().zip(styles))
        .enumerate()
    {
        let text = text_of(words, style)?;
        if text.plain().trim().is_empty() {
            continue;
        }
        let short = match index.checked_sub(1) {
            None => blob(columns, SHORT),
            Some(index) => extra.as_ref().map(|lists| lists[index].as_slice()),
        };
        let mut row: Columns = columns
            .iter()
            .filter(|(name, _)| shared(name))
            .cloned()
            .collect();
        row.push((STRING.to_owned(), Value::Blob(words.to_vec())));
        row.push((ATTRIBUTES.to_owned(), Value::Blob(style.to_vec())));
        if let Some(short) = short {
            row.push((SHORT.to_owned(), Value::Blob(short.to_vec())));
        }
        let name = text.plain();
        let name = name.trim().lines().next().unwrap_or_default();
        lines.push(ClipLayer {
            folder: 0,
            layer_type: DRAWN,
            composite: 0,
            offset: layer.offset,
            draw_color: layer.draw_color,
            effects: layer.effects.clone(),
            content: content_of_columns(&row, layer.offset),
            columns: row,
            ..ClipLayer::folder(&name.chars().take(24).collect::<String>())
        });
    }
    if lines.is_empty() || lines.len() == 1 && !first.is_empty() {
        return None;
    }
    let mut folder = ClipLayer {
        folder: 1,
        content: None,
        ..layer.clone()
    };
    folder.set_open(false);
    Some(Boxes { folder, lines })
}

/// Whether `layer` is a folder made by [`split`].
#[must_use]
pub fn held(layer: &ClipLayer) -> bool {
    layer.is_folder() && blob(&layer.columns, STRINGS).is_some()
}

/// `list` with the box of its text (record 42) moved by `by`.
fn shifted(list: &mut [u8], by: [i64; 2]) -> Option<()> {
    let mut at = 0;
    while at < list.len() {
        let id = le32_at(list, at)?;
        let size = usize::try_from(le32_at(list, at + 4)?).ok()?;
        if id == 42 && size == 16 {
            for side in 0..4 {
                let place = at + 8 + 4 * side;
                let value = i64::from(le32_at(list, place)?.cast_signed()) + by[side % 2];
                let value = i32::try_from(value).ok()?;
                list.get_mut(place..place + 4)?
                    .copy_from_slice(&value.to_le_bytes());
            }
        }
        at = at.checked_add(8)?.checked_add(size)?;
    }
    Some(())
}

/// The three blobs of a line, its box counted from `offset`.
fn blobs(line: &ClipLayer, offset: [i64; 2], dpi: f64) -> Option<[Vec<u8>; 3]> {
    let content = line.content.as_ref()?;
    let ClipContent::Text(text) = content else {
        return None;
    };
    let kept = content_of_columns(&line.columns, line.offset);
    let made: Columns;
    let columns = if kept.as_ref() == Some(content)
        || kept.is_some() && kept == as_clip_studio_reads(content, dpi)
    {
        &line.columns
    } else {
        made = text_columns(text, None, dpi, &line.columns, line.offset)
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect();
        &made
    };
    let by = [0, 1].map(|axis| line.offset[axis] - offset[axis]);
    let mut style = blob(columns, ATTRIBUTES)?.to_vec();
    let mut short = blob(columns, SHORT).unwrap_or_default().to_vec();
    if by != [0, 0] {
        shifted(&mut style, by)?;
        if let Some(list) = short.get_mut(4..) {
            shifted(list, by)?;
        }
    }
    Some([blob(columns, STRING)?.to_vec(), style, short])
}

/// Whether `line` is a text and nothing else, so that it can be a box of
/// a layer that looks like `first` in everything but its words.
fn plain(line: &ClipLayer, first: &ClipLayer) -> bool {
    line.content.as_ref().and_then(clip_studio_fit) == Some(false)
        && matches!(line.content, Some(ClipContent::Text(_)))
        && !line.is_folder()
        && (line.opacity, line.composite, line.lock) == (256, 0, 0)
        && line.visible()
        && !line.clipped()
        && !line.draft
        && !line.reference
        && line.mask.is_none()
        && line.rulers.is_empty()
        && line.children.is_empty()
        && line.effects == first.effects
        && line.draw_color == first.draw_color
}

/// `folder`, a folder with the row [`split`] took apart, as one layer
/// whose boxes are the text layers in it, and whether these are the ones
/// the row came with, so that its pixels still show them. When a layer
/// in it is more than a box can hold, the folder comes back as an
/// ordinary one and every text stays a layer of its own.
///
/// # Errors
/// The ordinary folder.
pub fn join(folder: ClipLayer, dpi: f64) -> Result<(ClipLayer, bool), Box<ClipLayer>> {
    match joined(&folder, dpi) {
        Some(made) => Ok(made),
        None => Err(Box::new(apart(folder))),
    }
}

fn joined(folder: &ClipLayer, dpi: f64) -> Option<(ClipLayer, bool)> {
    let first = folder.children.first()?;
    if !folder.children.iter().all(|line| plain(line, first)) || !folder.rulers.is_empty() {
        return None;
    }
    let mut boxes = Vec::new();
    for line in &folder.children {
        boxes.push(blobs(line, folder.offset, dpi)?);
    }
    let was = split(folder)?;
    let effects = |layer: &ClipLayer| -> Columns {
        let found = layer.columns.iter().filter(|(name, _)| effect(name));
        found.cloned().collect()
    };
    let same = was.lines.len() == boxes.len()
        && first.effects == folder.effects
        && first.draw_color == folder.draw_color
        && effects(first) == effects(folder)
        && was
            .lines
            .iter()
            .zip(&boxes)
            .all(|(line, now)| blobs(line, folder.offset, dpi).as_ref() == Some(now));
    let count = unpack(blob(&folder.columns, STRINGS)?)?.len();
    if !same && !understood(&folder.columns, count) {
        return None;
    }
    let mut layer = ClipLayer {
        layer_type: DRAWN,
        folder: 0,
        children: Vec::new(),
        effects: first.effects.clone(),
        draw_color: first.draw_color,
        ..folder.clone()
    };
    if layer.composite == composite_of(*b"pass") {
        layer.composite = 0;
    }
    if !same {
        layer
            .columns
            .retain(|(name, _)| !effect(name) && !TEXT.contains(&name.as_str()));
        layer.columns.extend(effects(first));
        let mut put = |name: &str, bytes| {
            layer.columns.push((name.to_owned(), Value::Blob(bytes)));
        };
        let [string, style, short] = &boxes[0];
        put(STRING, string.clone());
        put(ATTRIBUTES, style.clone());
        if !short.is_empty() {
            put(SHORT, short.clone());
        }
        let rest = &boxes[1..];
        if !rest.is_empty() {
            put(STRINGS, pack(rest.iter().map(|[string, _, _]| &string[..])));
            put(STYLES, pack(rest.iter().map(|[_, style, _]| &style[..])));
            if let Some((_, headed)) = shorts(&folder.columns, count) {
                let from = if headed { 0 } else { 4 };
                put(
                    SHORTS,
                    pack(
                        rest.iter()
                            .map(|[_, _, short]| short.get(from..).unwrap_or_default()),
                    ),
                );
            }
        }
        layer.pixels = None;
        layer.thumbnail = None;
    }
    layer.content = content_of_columns(&layer.columns, layer.offset);
    Some((layer, same))
}

/// `folder` as an ordinary one, without the row [`split`] left on it.
#[must_use]
pub fn apart(mut folder: ClipLayer) -> ClipLayer {
    // Its mask stays where it is.
    if let Some(mask) = &mut folder.mask {
        for (at, by) in mask.offset.iter_mut().zip(folder.offset) {
            *at += by;
        }
    }
    folder.columns.retain(|(name, _)| {
        !shared(name) && !TEXT.contains(&name.as_str()) && !name.starts_with("TextLayer")
    });
    ClipLayer {
        layer_type: FOLDER,
        offset: [0; 2],
        render_offset: [0; 2],
        effects: None,
        draw_color: ClipDrawColor::default(),
        pixels: None,
        thumbnail: None,
        ..folder
    }
}

#[cfg(test)]
mod tests;

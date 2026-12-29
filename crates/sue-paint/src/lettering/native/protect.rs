//! Refuse lossy conversions before touching either the layer or history.

use super::Lettering;
use crate::{
    doc,
    lettering::{BOX, CONTENT, FONT, PATH, RUBY},
};
use sue_core::{Arena, ComponentType, Entity, PixelFormat, Value};
use sue_model::{TextMarks, mark_kind};

const MAX_CHARS: usize = 4096;
const MAX_RANGES: usize = 512;

pub(super) fn check_size(source: &Entity) -> Result<(), String> {
    let long = |key, max| {
        source
            .property(key)
            .and_then(Value::as_str)
            .is_some_and(|v| v.len() > max)
    };
    if long(CONTENT, 4 * MAX_CHARS)
        || long(FONT, 256)
        || long(BOX, 256)
        || long(RUBY, 4 * MAX_CHARS)
        || long(PATH, 32768)
        || source
            .ext::<TextMarks>()
            .is_some_and(|marks| marks.marks().len() > MAX_RANGES)
    {
        return Err("This layer exceeds the bounded lettering editor. Use the Text tool.".into());
    }
    Ok(())
}

pub(super) fn invalid(words: &Lettering) -> Option<&'static str> {
    if words.content.trim().is_empty()
        || words.content.chars().count() > MAX_CHARS
        || words.content.chars().any(|c| c.is_control() && c != '\n')
    {
        return Some("Use 1 to 4096 printable characters, with line breaks if needed.");
    }
    if words
        .at
        .iter()
        .any(|v| !v.is_finite() || v.abs() > 1_000_000.)
        || !(6.0..=400.0).contains(&words.size)
        || !(-0.3..=1.5).contains(&words.tracking)
        || (words.leading != 0. && !(0.5..=3.).contains(&words.leading))
    {
        return Some(
            "Use finite picture coordinates, 6 to 400 px, tracking -0.3 to 1.5 and leading 0 or 0.5 to 3.",
        );
    }
    if words.font.len() > 256
        || words.font.chars().any(char::is_control)
        || words.font.trim() != words.font
        || (!words.font.is_empty()
            && sue_wm::fonts::face_bytes(&words.font, false, false).is_none())
    {
        return Some("Choose an available font family. Inter and Hack are bundled.");
    }
    None
}

pub(super) fn safe_ranges(words: &Lettering) -> bool {
    let length = words.content.chars().count();
    let mut end = 0;
    words.path.is_empty()
        && words.marks.marks().len() <= MAX_RANGES
        && words.ruby.len() <= MAX_RANGES
        && words.ruby.iter().all(|reading| {
            let valid = reading.range.start >= end
                && reading.range.end <= length
                && !reading.range.is_empty()
                && !reading.text.chars().any(char::is_control);
            end = reading.range.end;
            valid
        })
        && words.marks.marks().iter().all(|mark| {
            let supported = match mark.kind.as_str() {
                mark_kind::BOLD | mark_kind::ITALIC | mark_kind::UNDERLINE | mark_kind::STRIKE => {
                    mark.value.as_bool().is_some()
                }
                mark_kind::COLOR => matches!(&mark.value, Value::Color(_)),
                mark_kind::FONT => mark.value.as_str().is_some(),
                mark_kind::SCALE => {
                    (mark.value.as_f64()).is_some_and(|scale| scale.is_finite() && scale > 0.0)
                }
                _ => false,
            };
            supported && !mark.range.is_empty() && words.content.get(mark.range.clone()).is_some()
        })
}

/// Lettering::of is deliberately permissive for display. Don't write its
/// fallback values over properties whose representation is unknown.
pub(super) fn problem(
    arena: &Arena,
    source: &Entity,
    words: &Lettering,
    canvas: [u32; 2],
) -> Option<&'static str> {
    if !words.path.is_empty() {
        return Some("Use the Text on Curve editor for this layer.");
    }
    if source
        .exts()
        .any(|ext| ext.type_name().starts_with("sue.text.") && ext.type_name() != TextMarks::NAME)
        || (source.ext_named(TextMarks::NAME).is_some() && source.ext::<TextMarks>().is_none())
        || !safe_ranges(words)
    {
        return Some("This layer has unsupported inline formatting or reading ranges.");
    }
    let known = words.properties(crate::lettering::area_of(source));
    for (key, raw) in source
        .properties()
        .iter()
        .filter(|(key, _)| key.starts_with("text."))
    {
        if !known
            .iter()
            .any(|(name, value)| *name == key && value == raw)
        {
            return Some("The text contains metadata that cannot round-trip through this editor.");
        }
    }
    if doc::raster(arena, source.id()).is_none_or(|r| {
        r.format() != PixelFormat::Rgba8 || [r.width(), r.height()] != canvas || r.bytes().is_none()
    }) {
        return Some("This layer does not have a full, editable RGBA8 lettering raster.");
    }
    None
}

/// Moving a reading or inline mark with an unchanged word is safe.
/// Never replace a protected word, shed a mark, or guess its new scope.
pub(super) fn change_text(words: &mut Lettering, text: &str) -> Result<(), String> {
    if text.len() > 4 * MAX_CHARS {
        return Err("Use up to 4096 characters.".into());
    }
    let ranges: Vec<_> = words
        .marks
        .marks()
        .iter()
        .map(|m| m.range.clone())
        .collect();
    let readings = words.ruby.len();
    let before = std::mem::replace(&mut words.content, text.to_owned());
    words.follow_edit(&before);
    let after = words.marks.marks();
    if readings != words.ruby.len()
        || ranges.len() != after.len()
        || ranges
            .into_iter()
            .zip(after)
            .any(|(old, new)| before.get(old) != text.get(new.range.clone()))
    {
        return Err("This change would alter an inline style or reading. Edit those words with the Text tool.".into());
    }
    Ok(())
}

//! The styles inside the words of a text layer: the face, size, color
//! and emphasis of each stretch of characters (record 11), the faces by
//! name (31 and 57), and how a list that counts characters follows an
//! edit of the words.
//!
//! Clip Studio can apply emphasis to a regular face. Record 33 has the
//! layer default and record 11 the stretches.

use super::{ClipTextRun, le32_at, short_text, short_text_at};

const BOLD: u32 = 1;
const ITALIC: u32 = 2;
/// Bits of the byte after the emphasis: a stretch has its own color, its
/// own size.
const OWN_COLOR: u8 = 1;
const OWN_SIZE: u8 = 2;

fn flags(run: &ClipTextRun) -> u32 {
    u32::from(run.bold) | (u32::from(run.italic) << 1)
}

/// Only the low emphasis bits of the short list's first field are
/// understood. In particular bytes 10 and 11 have a separate meaning.
pub(super) fn short_flags(data: &[u8]) -> Option<u32> {
    (data.len() == 22 && le32_at(data, 0)? == 1 && le32_at(data, 4)? == 14)
        .then(|| u32::from(data[8] & 3))
}

pub(super) fn short(flags: u32, original: Option<&[u8]>) -> Vec<u8> {
    let mut data = original
        .filter(|old| short_flags(old).is_some())
        .map_or_else(
            || {
                let mut data = super::le_list(&[1, 14]);
                data.resize(22, 0);
                data
            },
            <[u8]>::to_vec,
        );
    data[8] = (data[8] & !3) | (flags as u8 & 3);
    data
}

// ----- Faces -----------------------------------------------------------------------

/// The faces a text names. Record 31 is the face of the words that name
/// none of their own, record 57 lists each face with its family.
#[derive(Clone, Debug, Default)]
pub(super) struct Faces {
    base: String,
    pairs: Vec<(String, String)>,
    /// What record 57 holds after its list.
    rest: Vec<u8>,
}

/// Bold and italic, from what `face` says beyond its family.
fn emphasis(face: &str, family: &str) -> u32 {
    let plain = |text: &str| {
        text.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    let is = |style: &str, names: &[&str]| names.iter().any(|name| style.contains(name));
    let bold = ["bold", "black", "heavy", "demi"];
    let italic = ["italic", "oblique"];
    // A family can end with Bold itself: only what follows it counts.
    // One written another way than its face (in another script, say)
    // leaves the style words at the end of the face.
    let style = plain(face).strip_prefix(&plain(family)).map_or_else(
        || {
            face.split([' ', '-'])
                .rev()
                .map(plain)
                .take_while(|word| is(word, &bold) || is(word, &italic))
                .collect()
        },
        str::to_owned,
    );
    (if is(&style, &bold) { BOLD } else { 0 }) | (if is(&style, &italic) { ITALIC } else { 0 })
}

impl Faces {
    pub(super) fn read(face: Option<&[u8]>, list: Option<&[u8]>) -> Self {
        let mut pairs = Vec::new();
        let mut rest = Vec::new();
        if let Some(data) = list.filter(|data| data.len() >= 2) {
            let mut at = 2;
            for _ in 0..u16::from_le_bytes([data[0], data[1]]) {
                let Some((name, after)) = short_text_at(data, at) else {
                    break;
                };
                let Some((family, after)) = short_text_at(data, after) else {
                    break;
                };
                at = after;
                if !family.is_empty() {
                    pairs.push((name, family));
                }
            }
            rest = data[at..].to_vec();
        }
        let face = face.map(|data| String::from_utf8_lossy(data).into_owned());
        let base = match (face, pairs.first()) {
            (Some(face), first) if first.is_none() || pairs.iter().any(|(f, _)| *f == face) => face,
            (_, Some((first, _))) => first.clone(),
            (face, None) => face.unwrap_or_default(),
        };
        Self { base, pairs, rest }
    }

    /// The family and the emphasis of `face`.
    fn named(&self, face: &str) -> (String, u32) {
        if let Some((_, family)) = self.pairs.iter().find(|(name, _)| name == face) {
            return (family.clone(), emphasis(face, family));
        }
        let family = [
            " Bold Italic",
            " Bold Oblique",
            " Regular",
            " Bold",
            " Italic",
            " Oblique",
        ]
        .iter()
        .find_map(|style| face.strip_suffix(style))
        .unwrap_or(face)
        .trim_end();
        (family.to_owned(), emphasis(face, family))
    }

    /// `style` in the face of the words that name none of their own.
    pub(super) fn base(&self, mut style: ClipTextRun) -> ClipTextRun {
        let (family, flags) = self.named(&self.base);
        style.font = family;
        emphasize(&mut style, flags);
        style
    }

    /// The face of the layer for words of `family` with the emphasis
    /// `flags`, and what of it the face has already: the one it has while
    /// that one fits.
    fn pick_base(&self, family: &str, flags: u32) -> (String, u32) {
        let (of, own) = self.named(&self.base);
        if of == family && own & !flags == 0 {
            (self.base.clone(), own)
        } else {
            self.pick(family, flags)
        }
    }

    /// A face of `family` for words of the emphasis `flags`. A face the
    /// file names is taken before a regular one with the emphasis put on
    /// it, but never a bolder one.
    fn pick(&self, family: &str, flags: u32) -> (String, u32) {
        self.pairs
            .iter()
            .filter(|(_, of)| of == family)
            .map(|(face, _)| (face, emphasis(face, family)))
            .filter(|(_, own)| own & !flags == 0)
            .max_by_key(|(_, own)| own.count_ones())
            .map_or_else(
                || (format!("{family} Regular"), 0),
                |(face, own)| (face.clone(), own),
            )
    }

    /// Record 57 with `more` in its list too.
    fn list(&self, more: &[(String, String)]) -> Vec<u8> {
        let mut pairs: Vec<&(String, String)> = self.pairs.iter().collect();
        for pair in more {
            if !pairs.iter().any(|(face, _)| *face == pair.0) {
                pairs.push(pair);
            }
        }
        // The face of the layer comes first.
        if let Some(at) = more
            .first()
            .and_then(|first| pairs.iter().position(|(face, _)| *face == first.0))
        {
            pairs[..=at].rotate_right(1);
        }
        let mut out = u16::try_from(pairs.len())
            .unwrap_or(u16::MAX)
            .to_le_bytes()
            .to_vec();
        for (face, family) in pairs {
            out.extend(short_text(face));
            out.extend(short_text(family));
        }
        out.extend(&self.rest);
        out
    }
}

// ----- An edit of the words --------------------------------------------------------

/// Where the characters of a text went in an edit, in UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Moved {
    /// How many at the start stayed.
    head: u32,
    /// Where the ones that stayed at the end began.
    tail: u32,
    old: u32,
    new: u32,
}

impl Moved {
    pub(super) fn between(old: &str, new: &str) -> Self {
        let units = |c: char| c.len_utf16() as u32;
        let head: Vec<char> = old
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a)
            .collect();
        let bytes: usize = head.iter().map(|c| c.len_utf8()).sum();
        let end: u32 = old[bytes..]
            .chars()
            .rev()
            .zip(new[bytes..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| units(a))
            .sum();
        let count = |text: &str| text.chars().map(units).sum();
        let whole: u32 = count(old);
        Self {
            head: head.into_iter().map(units).sum(),
            tail: whole - end,
            old: whole,
            new: count(new),
        }
    }

    /// Where the border before character `at` is now. New characters
    /// belong to the stretch before them, as in typing.
    fn border(self, at: u32) -> u32 {
        if at == 0 {
            0
        } else if at >= self.tail {
            self.new.saturating_sub(self.old.saturating_sub(at))
        } else {
            at.min(self.head)
        }
    }

    /// A list of stretches (a count, then for each its first character,
    /// its length, the size of its data and the data) over the new words.
    /// `None` when it is laid out another way.
    pub(super) fn ranges(self, data: &[u8]) -> Option<Vec<u8>> {
        if self.head == self.old && self.old == self.new || data.is_empty() {
            return Some(data.to_vec());
        }
        let mut out = vec![0; 4];
        let mut count = 0_u32;
        let mut at = 4;
        for _ in 0..le32_at(data, 0)? {
            let start = le32_at(data, at)?;
            let end = start.checked_add(le32_at(data, at + 4)?)?;
            let size = usize::try_from(le32_at(data, at + 8)?).ok()?;
            let body = data.get(at + 12..(at + 12).checked_add(size)?)?;
            at += 12 + size;
            let [start, end] = [start, end].map(|border| self.border(border));
            if end > start {
                out.extend(start.to_le_bytes());
                out.extend((end - start).to_le_bytes());
                out.extend(u32::try_from(size).ok()?.to_le_bytes());
                out.extend(body);
                count += 1;
            }
        }
        out[..4].copy_from_slice(&count.to_le_bytes());
        (at == data.len()).then_some(out)
    }
}

// ----- Record 11 -------------------------------------------------------------------

/// A stretch of characters in one style.
struct Span {
    start: u32,
    end: u32,
    flags: u8,
    fields: u8,
    color: [u8; 3],
    /// Percent of the layer's size.
    scale: f64,
    /// Empty: the layer's.
    face: String,
}

/// Record 11: a count, then for each stretch its first character, its
/// length, a number 8 more than the size of the data after it, and the
/// data: the emphasis, which of the next two count, the color in three
/// 16-bit channels, the size, and the face in UTF-16 with its length in
/// front.
fn spans(data: &[u8]) -> Option<Vec<Span>> {
    let count = le32_at(data, 0)?;
    if count == 0 || count > 65_536 {
        return None;
    }
    let mut out = Vec::new();
    let mut at = 4;
    for _ in 0..count {
        let start = le32_at(data, at)?;
        let end = start.checked_add(le32_at(data, at + 4)?)?;
        let size = usize::try_from(le32_at(data, at + 8)?)
            .ok()?
            .checked_sub(8)?;
        let body = data.get(at + 12..(at + 12).checked_add(size)?)?;
        let units = usize::from(u16::from_le_bytes(body.get(16..18)?.try_into().ok()?));
        let face: Vec<u16> = body
            .get(18..18 + 2 * units)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit))
            .collect();
        out.push(Span {
            start,
            end,
            flags: body[0],
            fields: body[1],
            color: [body[3], body[5], body[7]],
            scale: f64::from_le_bytes(body[8..16].try_into().ok()?),
            face: String::from_utf16_lossy(&face),
        });
        at += 12 + size;
    }
    (at == data.len()).then_some(out)
}

/// The styles of a text as records.
pub(super) struct Written {
    /// Record 11.
    pub(super) runs: Vec<u8>,
    /// Record 31.
    pub(super) face: String,
    /// Record 57.
    pub(super) faces: Vec<u8>,
    /// The emphasis of the first words that their face does not have.
    pub(super) flags: u32,
}

/// Record 11 and the faces. Offsets count UTF-16 code units in
/// `TextLayerString`, including both surrogates and every line break.
/// The first words give the layer its face, size and color, and the
/// others say where they differ. `old` is the record before the edit
/// `moved`, whose bits nobody knows stay on the words they were on.
pub(super) fn write(
    runs: &[ClipTextRun],
    faces: &Faces,
    old: Option<&[u8]>,
    moved: Moved,
) -> Written {
    let used: Vec<&ClipTextRun> = runs.iter().filter(|run| !run.text.is_empty()).collect();
    let Some(first) = used.first() else {
        return Written {
            runs: Vec::new(),
            face: " Regular".to_owned(),
            faces: faces.list(&[]),
            flags: 0,
        };
    };
    // A bold face for the layer would make its regular words bold too.
    let common = used
        .iter()
        .filter(|run| run.font == first.font)
        .fold(BOLD | ITALIC, |all, run| all & flags(run));
    let (face, own) = faces.pick_base(&first.font, common);
    let mut named = vec![(face.clone(), first.font.clone())];
    let unknown: Vec<(u32, u32, [u8; 2])> = old
        .and_then(spans)
        .unwrap_or_default()
        .iter()
        .map(|span| {
            (
                moved.border(span.start),
                moved.border(span.end),
                [
                    span.flags & !(BOLD | ITALIC) as u8,
                    span.fields & !(OWN_COLOR | OWN_SIZE),
                ],
            )
        })
        .collect();
    let alike = |a: &ClipTextRun, b: &ClipTextRun| {
        flags(a) == flags(b) && a.font == b.font && a.size == b.size && a.color == b.color
    };
    let mut data = vec![0; 4];
    let (mut count, mut start, mut end) = (0_u32, 0_u32, 0_u32);
    for (index, run) in used.iter().enumerate() {
        let length = u32::try_from(run.text.encode_utf16().count()).unwrap_or(u32::MAX);
        end = end.saturating_add(length);
        if used.get(index + 1).is_some_and(|next| alike(next, run)) {
            continue;
        }
        let (own_face, has) = if run.font == first.font {
            (String::new(), own)
        } else {
            let (face, has) = faces.pick(&run.font, flags(run));
            named.push((face.clone(), run.font.clone()));
            (face, has)
        };
        let units: Vec<u16> = own_face.encode_utf16().collect();
        let [style, mut fields] = unknown
            .iter()
            .find(|(from, to, _)| (*from..*to).contains(&start))
            .map_or([0; 2], |(_, _, bits)| *bits);
        let mut color = [0_u8; 6];
        if run.color[..3] != first.color[..3] {
            fields |= OWN_COLOR;
            color = std::array::from_fn(|i| run.color[i / 2]);
        }
        let mut scale = 0.0_f64;
        if run.size != first.size && first.size > 0.0 {
            fields |= OWN_SIZE;
            scale = f64::from(run.size) / f64::from(first.size) * 100.0;
        }
        data.extend(start.to_le_bytes());
        data.extend((end - start).to_le_bytes());
        data.extend(
            u32::try_from(26 + 2 * units.len())
                .unwrap_or(u32::MAX)
                .to_le_bytes(),
        );
        data.extend([style | (flags(run) & !has) as u8, fields]);
        data.extend(color);
        data.extend(scale.to_le_bytes());
        data.extend(u16::try_from(units.len()).unwrap_or(0).to_le_bytes());
        data.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        count += 1;
        start = end;
    }
    data[..4].copy_from_slice(&count.to_le_bytes());
    Written {
        runs: data,
        face,
        faces: faces.list(&named),
        flags: flags(first) & !own,
    }
}

// ----- Lines under words (record 16) and through them (record 20) ------------------

/// The stretches of words a record has a line on, joined where they
/// touch. `None` when it is laid out another way.
pub(super) fn stretches(data: &[u8]) -> Option<Vec<(u32, u32)>> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    if data.is_empty() {
        return Some(out);
    }
    let mut at = 4;
    for _ in 0..le32_at(data, 0)? {
        let start = le32_at(data, at)?;
        let end = start.checked_add(le32_at(data, at + 4)?)?;
        let size = usize::try_from(le32_at(data, at + 8)?).ok()?;
        let body = data.get(at + 12..(at + 12).checked_add(size)?)?;
        at += 12 + size;
        if end == start || body.first().is_none_or(|on| *on == 0) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            Some(last) if last.1 > start => return None,
            _ => out.push((start, end)),
        }
    }
    (at == data.len()).then_some(out)
}

/// Which stretches of `runs` have a line under them, or `through` them.
pub(super) fn lines(runs: &[ClipTextRun], through: bool) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    let mut end = 0_u32;
    for run in runs {
        let start = end;
        end =
            end.saturating_add(u32::try_from(run.text.encode_utf16().count()).unwrap_or(u32::MAX));
        if start == end || !(if through { run.strike } else { run.underline }) {
            continue;
        }
        match out.last_mut() {
            Some(last) if last.1 == start => last.1 = end,
            _ => out.push((start, end)),
        }
    }
    out
}

/// Record 16 or 20, as the full or the short list has it.
pub(super) fn line_record(lines: &[(u32, u32)], full: bool) -> Vec<u8> {
    let mut out = Vec::new();
    if lines.is_empty() {
        return out;
    }
    out.extend(u32::try_from(lines.len()).unwrap_or(0).to_le_bytes());
    for (start, end) in lines {
        if full {
            out.extend(
                [*start, end - start, 2]
                    .iter()
                    .flat_map(|v| v.to_le_bytes()),
            );
            out.extend([1, 0]);
        } else {
            out.extend([4_u32, 1].iter().flat_map(|v| v.to_le_bytes()));
        }
    }
    out
}

/// `runs`, the words of `text`, with the lines under and through them
/// that records 16 and 20 say.
pub(super) fn lined(
    runs: Vec<ClipTextRun>,
    text: &str,
    records: [Option<&[u8]>; 2],
) -> Vec<ClipTextRun> {
    let on = records.map(|data| data.and_then(stretches).unwrap_or_default());
    // An untrusted list can cut words with a long face into many pieces.
    let face = runs.iter().map(|run| run.font.len()).max().unwrap_or(0);
    let cuts = on[0].len() + on[1].len();
    if cuts == 0 || cuts.saturating_mul(face) > 1 << 22 {
        return runs;
    }
    let mut places = [0; 2];
    let mut offset = 0_u32;
    let mut after_cr = false;
    // The lines at each character the runs have: every one but the second
    // half of a line break.
    let mut looks = text.chars().filter_map(|ch| {
        let look = [0, 1].map(|line| {
            while on[line]
                .get(places[line])
                .is_some_and(|(_, end)| *end <= offset)
            {
                places[line] += 1;
            }
            on[line]
                .get(places[line])
                .is_some_and(|(start, _)| *start <= offset)
        });
        offset = offset.saturating_add(ch.len_utf16() as u32);
        let second = ch == '\n' && after_cr;
        after_cr = ch == '\r';
        (!second).then_some(look)
    });
    let mut out: Vec<ClipTextRun> = Vec::new();
    for run in runs {
        let mut piece: Option<ClipTextRun> = None;
        for ch in run.text.chars() {
            let [underline, strike] = looks.next().unwrap_or_default();
            if let Some(piece) = &mut piece
                && (piece.underline, piece.strike) == (underline, strike)
            {
                piece.text.push(ch);
                continue;
            }
            out.extend(piece.replace(ClipTextRun {
                text: ch.to_string(),
                font: run.font.clone(),
                underline,
                strike,
                ..run
            }));
        }
        out.extend(piece.or(Some(run)));
    }
    out
}

fn emphasize(style: &mut ClipTextRun, flags: u32) {
    style.bold |= flags & BOLD != 0;
    style.italic |= flags & ITALIC != 0;
}

/// The words of a text in their styles. `style` is the layer's own look
/// and `flags` its emphasis.
pub(super) fn read(
    text: &str,
    mut style: ClipTextRun,
    flags: u32,
    ranges: Option<&[u8]>,
    faces: &Faces,
) -> Vec<ClipTextRun> {
    if let Some(runs) = ranges.and_then(|data| styled(text, &style, flags, data, faces)) {
        return runs;
    }
    // A short or unfamiliar list must not cost the layer its words.
    emphasize(&mut style, flags);
    style.text = text.replace("\r\n", "\n").replace('\r', "\n");
    vec![style]
}

/// Only accept a complete, contiguous list. Walk the original text once
/// so neither non-BMP characters nor CRLF normalization displace the
/// following range.
fn styled(
    text: &str,
    style: &ClipTextRun,
    flags: u32,
    data: &[u8],
    faces: &Faces,
) -> Option<Vec<ClipTextRun>> {
    let spans = spans(data)?;
    // Bound the family bytes cloned into the styles. An untrusted layer
    // can pair a long name with tiny spans.
    if spans.len().saturating_mul(style.font.len()) > 1 << 22 {
        return None;
    }
    let mut runs = Vec::<ClipTextRun>::new();
    let mut chars = text.chars();
    let mut offset = 0_u32;
    let mut after_cr = false;
    for span in &spans {
        if span.start != offset || span.end == offset {
            return None;
        }
        let mut run = style.clone();
        if !span.face.is_empty() {
            let (family, own) = faces.named(&span.face);
            run.font = family;
            (run.bold, run.italic) = (own & BOLD != 0, own & ITALIC != 0);
        }
        if span.fields & OWN_COLOR != 0 {
            run.color[..3].copy_from_slice(&span.color);
        }
        if span.fields & OWN_SIZE != 0 && span.scale.is_finite() && span.scale > 0.0 {
            run.size = (f64::from(style.size) * span.scale / 100.0) as f32;
        }
        // For mixed text, a regular span can override a bold default.
        let default = if spans.len() == 1 { flags } else { 0 };
        emphasize(&mut run, default | u32::from(span.flags));
        while offset < span.end {
            let ch = chars.next()?;
            offset = offset.checked_add(ch.len_utf16() as u32)?;
            if offset > span.end {
                return None;
            }
            if ch != '\n' || !after_cr {
                run.text.push(if ch == '\r' { '\n' } else { ch });
            }
            after_cr = ch == '\r';
        }
        if run.text.is_empty() {
            continue;
        }
        if let Some(last) = runs.last_mut()
            && (last.bold, last.italic, &last.font, last.size, last.color)
                == (run.bold, run.italic, &run.font, run.size, run.color)
        {
            last.text.push_str(&run.text);
        } else {
            runs.push(run);
        }
    }
    chars.next().is_none().then_some(runs)
}

#[cfg(test)]
mod tests {
    use super::super::{
        content_of_columns, le, le_list, record_bytes, records_of, short_records, text_blobs,
        text_of,
    };
    use super::le32_at;
    use crate::clip::{ClipContent, column, read, write};
    use crate::sqlite::Value;

    fn ranges(spans: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut data = le(spans.len() as u32);
        for &(start, len, flags) in spans {
            data.extend(le(start));
            data.extend(le(len));
            data.extend(le(26));
            data.extend(le(flags));
            data.extend([0; 14]);
        }
        data
    }

    /// The bytes are those of a text Clip Studio wrote.
    #[test]
    fn lines_under_and_through_words_come_and_go() {
        let struck = [&le_list(&[1, 3, 3, 2])[..], &[1, 0]].concat();
        let under = [&le_list(&[1, 1, 2, 2])[..], &[1, 0]].concat();
        let records = record_bytes(&[
            (16, under.clone()),
            (20, struck.clone()),
            (31, b"Example Regular".to_vec()),
        ]);
        let mut text = text_of(b"l2-text1", &records).unwrap();
        let looks: Vec<(&str, bool, bool)> = text
            .runs
            .iter()
            .map(|run| (run.text.as_str(), run.underline, run.strike))
            .collect();
        assert_eq!(
            looks,
            [
                ("l", false, false),
                ("2-", true, false),
                ("tex", false, true),
                ("t1", false, false)
            ]
        );
        // They are written as they were read, and a change is alone.
        let written = |text: &crate::clip::ClipText| {
            let blobs = text_blobs(text, 72.0);
            let records = records_of(&blobs.attributes).unwrap();
            [16, 20].map(|id| super::super::kept(&records, id).unwrap().to_vec())
        };
        assert_eq!(written(&text), [under, struck.clone()]);
        text.runs[1].underline = false;
        assert_eq!(written(&text), [Vec::new(), struck]);
        // A line break of two characters counts as two.
        let across = [&le_list(&[1, 3, 1, 2])[..], &[1, 0]].concat();
        let two = text_of(b"a\r\nb", &record_bytes(&[(16, across)])).unwrap();
        assert!(two.runs[1].underline && two.runs[1].text == "b");
        assert!(!two.runs[0].underline && two.runs[0].text == "a\n");
    }

    #[test]
    fn edited_text_writes_native_ranges_and_a_short_list_default() {
        let before = record_bytes(&[
            (11, ranges(&[(0, 1, 1), (1, 2, 0), (3, 1, 2)])),
            (31, b"Example Regular".to_vec()),
            (33, le(1)),
        ]);
        let mut text = text_of(b"abcd", &before).unwrap();
        text.runs[0].text = "\u{1f642}A\n".to_owned();
        text.runs[2].bold = true;
        let blobs = text_blobs(&text, 72.0);
        let records = records_of(&blobs.attributes).unwrap();
        let get = |id| records.iter().find(|r| r.0 == id).unwrap().1;
        assert_eq!(get(11), ranges(&[(0, 4, 1), (4, 2, 0), (6, 1, 3)]));
        assert_eq!(get(33), le(1));
        assert_eq!(get(31), b"Example Regular");
        assert_eq!(text_of(&blobs.string, &blobs.attributes), Some(text));
        let bytes = short_records(&blobs.add).unwrap();
        assert_eq!(&record(bytes, 11)[8..10], &[1, 0]);
        let short = text_of(&blobs.string, bytes).unwrap();
        assert_eq!(short.runs.len(), 1);
        assert!(short.runs[0].bold && !short.runs[0].italic);
    }

    fn record(bytes: &[u8], id: u32) -> &[u8] {
        records_of(bytes)
            .unwrap()
            .into_iter()
            .find(|r| r.0 == id)
            .unwrap()
            .1
    }

    #[test]
    fn native_edit_keeps_short_style_metadata_and_counts_crlf_in_every_range() {
        use crate::clip::{ClipBitmap, ClipDocument, ClipLayer};
        let mut short = le_list(&[1, 14]);
        short.extend([1, 0, 0x54, 0x32]);
        short.extend([0; 10]);
        let attributes = |spans| {
            record_bytes(&[
                (11, spans),
                (31, b"Tahoma Regular".to_vec()),
                (32, le(3200)),
                (33, le(1)),
                (44, le(4861)),
                (50, le(178)),
            ])
        };
        let extra = attributes(short.clone());
        let mut add = le(extra.len() as u32);
        add.extend(extra);
        let mut doc = ClipDocument::new(32, 32, 350.0);
        let mut layer = ClipLayer::raster("Sample", 0, 0, ClipBitmap::color(32, 32, &[]));
        layer.columns = vec![
            ("TextLayerString".into(), Value::Blob(b"x\r\ny".to_vec())),
            (
                "TextLayerAttributes".into(),
                Value::Blob(attributes(ranges(&[(0, 4, 1)]))),
            ),
            ("TextLayerAddAttributesV01".into(), Value::Blob(add)),
        ];
        doc.root.children.push(layer);
        let source = read(&write(&doc).unwrap()).unwrap();
        for flags in 0..=3 {
            let mut edited = source.clone();
            let Some(ClipContent::Text(text)) = &mut edited.root.children[0].content else {
                panic!("expected native text");
            };
            assert_eq!(text.runs[0].text, "x\ny");
            text.runs[0].text = "\u{1f642}\nA".into();
            text.runs[0].bold = flags & 1 != 0;
            text.runs[0].italic = flags & 2 != 0;
            let mut last = text.runs[0].clone();
            last.text = "z".into();
            last.bold = !last.bold;
            text.runs.push(last);
            let file = read(&write(&edited).unwrap()).unwrap();
            let layer = &file.layers()[0];
            let blob = |name| column(&layer.columns, name).and_then(Value::bytes).unwrap();
            assert_eq!(blob("TextLayerString"), "\u{1f642}\r\nAz".as_bytes());
            let full = blob("TextLayerAttributes");
            let extra = short_records(blob("TextLayerAddAttributesV01")).unwrap();
            assert_eq!(
                record(full, 11),
                ranges(&[(0, 5, flags), (5, 1, flags ^ 1)])
            );
            short[8] = flags as u8;
            assert_eq!(record(extra, 11), short);
            for attrs in [full, extra] {
                assert_eq!(record(attrs, 33), le(flags));
                assert_eq!(record(attrs, 44), le(4861));
                assert_eq!(record(attrs, 50), le(178));
                assert_eq!(le32_at(record(attrs, 39), 0), Some(6));
            }
            for id in [12, 13, 18, 26, 29, 30, 65] {
                assert_eq!(le32_at(record(full, id), 8), Some(6));
            }
            assert_eq!(layer.content, edited.layers()[0].content);
        }
    }

    #[test]
    fn short_emphasis_fallback_requires_the_observed_record_shape() {
        let mut data = le_list(&[1, 14]);
        data.extend([1, 0, 0x54, 0x32]);
        data.extend([0; 10]);
        let valid = text_of(b"ok", &record_bytes(&[(11, data.clone())])).unwrap();
        assert!(valid.runs[0].bold && !valid.runs[0].italic);
        for attrs in [
            &text_blobs(&valid, 350.).attributes,
            &text_blobs(&valid, 72.).attributes,
        ] {
            assert_eq!(record(attrs, 33), le(1));
        }
        assert_eq!(record(&text_blobs(&valid, 350.).attributes, 44), le(4861));
        data.pop();
        let invalid = text_of(b"ok", &record_bytes(&[(11, data)])).unwrap();
        assert!(!invalid.runs[0].bold && !invalid.runs[0].italic);
    }

    #[test]
    fn regular_face_with_native_bold_and_signed_origin() {
        for (default, span) in [(0, 1), (1, 1), (1, 0)] {
            let attributes = record_bytes(&[
                (11, ranges(&[(0, 5, span)])),
                (31, b"Example Regular".to_vec()),
                (32, le(2450)),
                (33, le(default)),
                (42, le_list(&[-18, 530, 412, 630])),
            ]);
            let text = text_of(b"A\r\nBC", &attributes).unwrap();
            assert_eq!(text.at, [-18.0, 530.0]);
            let run = &text.runs[0];
            assert_eq!(run.text, "A\nBC");
            assert_eq!(run.font, "Example");
            assert_eq!(run.size, 24.5);
            assert!(run.bold && !run.italic);
        }
    }

    #[test]
    fn mixed_emphasis_uses_utf16_offsets_before_normalizing_breaks() {
        let spans = ranges(&[(0, 3, 0), (3, 2, 1), (5, 1, 1), (6, 1, 2)]);
        let attributes = record_bytes(&[(11, spans), (33, le(1))]);
        let text = text_of("\u{1f642}\r\nABZ".as_bytes(), &attributes).unwrap();
        let styles: Vec<_> = text
            .runs
            .iter()
            .map(|run| (run.text.as_str(), run.bold, run.italic))
            .collect();
        assert_eq!(
            styles,
            [
                ("\u{1f642}\n", false, false),
                ("AB", true, false),
                ("Z", false, true)
            ]
        );
    }

    #[test]
    fn invalid_or_partial_ranges_use_the_layer_default_for_the_whole_text() {
        let words = "\u{1f642}x";
        for spans in [
            le(u32::MAX),
            ranges(&[(0, 1, 1), (1, 2, 1)]),
            ranges(&[(0, 2, 1), (1, 1, 0)]),
            ranges(&[(0, 2, 1), (2, u32::MAX, 1)]),
            ranges(&[(0, 2, 1)]),
            ranges(&[(0, 4, 1)]),
        ] {
            let attributes = record_bytes(&[(11, spans), (33, le(2))]);
            let text = text_of(words.as_bytes(), &attributes).unwrap();
            assert_eq!(text.runs.len(), 1);
            assert_eq!(text.runs[0].text, words);
            assert!(!text.runs[0].bold && text.runs[0].italic);
        }
    }

    #[test]
    fn intact_short_list_recovers_the_default_style() {
        let short = record_bytes(&[(31, b"Example Regular".to_vec()), (33, le(1))]);
        let mut add = le(short.len() as u32);
        add.extend(short);
        let mut columns = vec![
            ("TextLayerString".to_owned(), Value::Blob(b"ABC".to_vec())),
            ("TextLayerAttributes".to_owned(), Value::Blob(vec![0, 1])),
            ("TextLayerAddAttributesV01".to_owned(), Value::Blob(add)),
        ];
        let Some(ClipContent::Text(text)) = content_of_columns(&columns, [0; 2]) else {
            panic!("expected the fallback text layer");
        };
        assert_eq!(text.runs[0].font, "Example");
        assert!(text.runs[0].bold);
        columns[2].1 = Value::Blob(le(100));
        assert!(content_of_columns(&columns, [0; 2]).is_none());
    }

    #[test]
    fn unchanged_native_mixed_text_keeps_its_original_ranges() {
        use crate::clip::{ClipBitmap, ClipDocument, ClipLayer};
        let attributes = record_bytes(&[
            (11, ranges(&[(0, 1, 0), (1, 1, 1)])),
            (31, b"Example Regular".to_vec()),
        ]);
        let mut doc = ClipDocument::new(32, 32, 72.0);
        let content = ClipContent::Text(text_of(b"ab", &attributes).unwrap());
        let mut layer =
            ClipLayer::generated("Sample", content, 0, 0, ClipBitmap::color(32, 32, &[]));
        layer.columns = vec![
            ("TextLayerString".to_owned(), Value::Blob(b"ab".to_vec())),
            (
                "TextLayerAttributes".to_owned(),
                Value::Blob(attributes.clone()),
            ),
        ];
        doc.root.children.push(layer);
        let back = read(&write(&doc).unwrap()).unwrap();
        let layer = &back.root.children[0];
        assert_eq!(
            column(&layer.columns, "TextLayerAttributes").and_then(Value::bytes),
            Some(attributes.as_slice())
        );
        assert_eq!(layer.content, doc.root.children[0].content);
    }

    /// A stretch of record 11 in a color, a size and a face of its own.
    fn own(start: u32, len: u32, color: [u8; 3], scale: f64, face: &str) -> Vec<u8> {
        let units: Vec<u16> = face.encode_utf16().collect();
        let mut data = [start, len, 26 + 2 * units.len() as u32]
            .map(u32::to_le_bytes)
            .concat();
        data.extend([0, 3]);
        data.extend(color.iter().flat_map(|c| [*c, *c]));
        data.extend(scale.to_le_bytes());
        data.extend((units.len() as u16).to_le_bytes());
        data.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        data
    }

    fn list_57(pairs: &[(&str, &str)]) -> Vec<u8> {
        let mut data = (pairs.len() as u16).to_le_bytes().to_vec();
        for (face, family) in pairs {
            data.extend(super::short_text(face));
            data.extend(super::short_text(family));
        }
        data
    }

    #[test]
    fn a_stretch_has_its_own_color_size_and_face() {
        let mut spans = le(3);
        spans.extend(own(0, 2, [0, 0, 0], 100.0, ""));
        spans.extend(own(2, 1, [200, 10, 20], 150.0, "Impact Regular"));
        spans.extend(own(3, 2, [0, 0, 255], 50.0, "Tahoma Bold"));
        let mut faces = list_57(&[
            ("Tahoma Regular", "Tahoma"),
            ("Impact Regular", "Impact"),
            ("Tahoma Bold", "Tahoma"),
        ]);
        faces.extend([9, 9, 9, 9]);
        let attributes = record_bytes(&[
            (11, spans),
            (31, b"Tahoma Regular".to_vec()),
            (32, le(2000)),
            (57, faces.clone()),
        ]);
        let text = text_of(b"abcde", &attributes).unwrap();
        let looks: Vec<_> = text
            .runs
            .iter()
            .map(|r| (r.text.as_str(), r.font.as_str(), r.size, r.color, r.bold))
            .collect();
        assert_eq!(
            looks,
            [
                ("ab", "Tahoma", 20.0, [0, 0, 0, 255], false),
                ("c", "Impact", 30.0, [200, 10, 20, 255], false),
                ("de", "Tahoma", 10.0, [0, 0, 255, 255], true),
            ]
        );
        assert_eq!(
            super::super::clip_studio_fit(&ClipContent::Text(text.clone())),
            Some(false)
        );
        let blobs = text_blobs(&text, 72.0);
        assert_eq!(text_of(&blobs.string, &blobs.attributes), Some(text));
    }

    #[test]
    fn a_bold_face_reads_as_bold() {
        let read = |face: &str, family: &str| {
            let attributes = record_bytes(&[
                (31, face.as_bytes().to_vec()),
                (57, list_57(&[("Other Bold", "Other"), (face, family)])),
            ]);
            let run = text_of(b"x", &attributes).unwrap().runs.remove(0);
            assert_eq!(run.font, family);
            (run.bold, run.italic)
        };
        assert_eq!(read("Tahoma Bold", "Tahoma"), (true, false));
        assert_eq!(read("Anime Ace Semi-Bold", "Anime Ace"), (true, false));
        assert_eq!(read("Wild Words BoldItalic", "WildWords"), (true, true));
        assert_eq!(read("Komika Title Heavy", "Komika Title"), (true, false));
        assert_eq!(read("Lato Oblique", "Lato"), (false, true));
        assert_eq!(
            read("Meiryo Bold", "\u{30e1}\u{30a4}\u{30ea}\u{30aa}"),
            (true, false)
        );
        assert_eq!(read("Cooper Bold", "Cooper Bold"), (false, false));
        assert_eq!(read("Boldini Regular", "Boldini"), (false, false));
    }

    #[test]
    fn a_face_stays_while_its_emphasis_does() {
        let columns: crate::clip::Columns = vec![
            ("TextLayerString".into(), Value::Blob(b"Title".to_vec())),
            (
                "TextLayerAttributes".into(),
                Value::Blob(record_bytes(&[
                    (31, b"Tahoma Bold".to_vec()),
                    (57, list_57(&[("Tahoma Bold", "Tahoma")])),
                ])),
            ),
        ];
        let Some(ClipContent::Text(mut text)) = content_of_columns(&columns, [0; 2]) else {
            panic!("a text");
        };
        assert!(text.runs[0].bold);
        for (bold, face, flags) in [(true, "Tahoma Bold", 0), (false, "Tahoma Regular", 0)] {
            text.runs[0].text = "New title".into();
            text.runs[0].bold = bold;
            let blobs = super::super::text_blobs_from(&text, None, 72.0, &columns);
            assert_eq!(record(&blobs.attributes, 31), face.as_bytes());
            assert_eq!(record(&blobs.attributes, 33), le(flags));
            assert_eq!(
                text_of(&blobs.string, &blobs.attributes),
                Some(text.clone())
            );
        }
    }

    #[test]
    fn an_edit_keeps_the_records_it_does_not_change() {
        let list = |spans: &[(u32, u32, u8)]| {
            let mut data = le(spans.len() as u32);
            for &(start, len, value) in spans {
                data.extend([start, len, 2].map(u32::to_le_bytes).concat());
                data.extend([value, 9]);
            }
            data
        };
        let turned = le_list(&[50, 0, 2050, 200, 2000, 1200, 0, 1000]);
        let columns: crate::clip::Columns = vec![
            ("TextLayerString".into(), Value::Blob(b"one two".to_vec())),
            (
                "TextLayerAttributes".into(),
                Value::Blob(record_bytes(&[
                    (12, list(&[(0, 7, 2)])),
                    (16, list(&[(4, 3, 1)])),
                    (30, vec![1, 2, 3]),
                    (31, b"Tahoma Regular".to_vec()),
                    (32, le(1200)),
                    (34, vec![1, 2, 3, 4, 0, 0, 0, 5, 0, 0, 0, 6]),
                    (42, le_list(&[10, 20, 30, 30])),
                    (54, vec![4; 20]),
                    (59, le(1200)),
                    (64, turned.clone()),
                    (990, vec![5, 5]),
                ])),
            ),
        ];
        let Some(ClipContent::Text(before)) = content_of_columns(&columns, [0; 2]) else {
            panic!("a text");
        };
        assert_eq!(before.align, crate::clip::ClipAlign::Center);
        let mut text = before.clone();
        assert!(!text.runs[0].underline && text.runs[1].underline);
        text.runs[0].text = "one or ".into();
        let edit = |text: &crate::clip::ClipText, room| {
            super::super::text_blobs_from(text, room, 72.0, &columns).attributes
        };
        let data = edit(&text, Some([40.0, 10.0]));
        assert_eq!(record(&data, 12), list(&[(0, 10, 2)]));
        assert_eq!(record(&data, 16), list(&[(7, 3, 1)]));
        assert_eq!(record(&data, 34), [1, 2, 3, 4, 0, 0, 0, 5, 0, 0, 0, 6]);
        assert_eq!(record(&data, 42), le_list(&[10, 20, 50, 30]));
        assert_eq!(record(&data, 54), [4; 20]);
        assert_eq!(record(&data, 59), le(1200));
        assert_eq!(
            record(&data, 64),
            le_list(&[50, 0, 4050, 400, 4000, 1400, 0, 1000])
        );
        assert_eq!(record(&data, 990), [5, 5]);
        // Moved only: the box keeps its size, the corners their angles.
        let mut moved = before;
        moved.at = [15.0, 18.0];
        let data = edit(&moved, Some([99.0, 99.0]));
        assert_eq!(record(&data, 42), le_list(&[15, 18, 35, 28]));
        assert_eq!(record(&data, 64), turned);
    }

    #[test]
    fn stretches_follow_the_words() {
        use super::Moved;
        let moved = |old, new| Moved::between(old, new);
        // Typed at a border: the new words join the ones before them.
        let typed = moved("abcd", "abXcd");
        assert_eq!([0, 2, 3, 4].map(|at| typed.border(at)), [0, 3, 4, 5]);
        let start = moved("abcd", "Xabcd");
        assert_eq!([0, 1, 4].map(|at| start.border(at)), [0, 2, 5]);
        let gone = moved("abcd", "ad");
        assert_eq!([0, 1, 2, 3, 4].map(|at| gone.border(at)), [0, 1, 1, 1, 2]);
        let all = moved("abcd", "\u{1f642}");
        assert_eq!([0, 2, 4].map(|at| all.border(at)), [0, 0, 2]);
    }

    #[test]
    #[ignore = "set SUE_CLIP_TEXT_DIR to the local two-page fixture directory"]
    fn local_page_text() {
        let dir = std::path::PathBuf::from(std::env::var_os("SUE_CLIP_TEXT_DIR").unwrap());
        for (page, count, bold) in [(1, 6, 3), (2, 4, 0)] {
            let file = dir.join(format!("page{page:04}.clip"));
            let doc = read(&std::fs::read(file).unwrap()).unwrap();
            let mut found = 0;
            let mut emphasized = 0;
            for layer in doc.all_layers() {
                let Some(ClipContent::Text(text)) = &layer.content else {
                    continue;
                };
                found += 1;
                assert_eq!(text.runs.len(), 1);
                let run = &text.runs[0];
                assert_eq!(run.font, "Tahoma");
                assert!(!run.text.is_empty() && !run.text.contains('\r'));
                if run.bold {
                    emphasized += 1;
                }
                if page == 1 && layer.id == 6 {
                    assert!(run.bold);
                    assert_eq!(run.size, 32.0);
                    assert_eq!(text.at, [118.0, 178.0]);
                }
            }
            assert_eq!((found, emphasized), (count, bold));
        }
    }
}

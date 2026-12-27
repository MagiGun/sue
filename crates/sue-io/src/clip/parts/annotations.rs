//! The optional timeline-annotations document part, version 1.
//! Each tag fixes its fields. No project property names come from a file.

use super::{CodecError, Reader, Result, Writer, finished, path, read_path, read_u32};
use crate::clip::{
    ClipAnnotation as Entry, ClipAnnotations, ClipDrawingRole as Role, ClipLayerPath,
    ClipTick as Tick, ClipTrackTarget as Target,
};

const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_NAME: usize = 4096;
const FRAMES: u32 = 100_000;

fn valid_path(layer: &ClipLayerPath) -> bool {
    (1..=64).contains(&layer.0.len())
}

fn valid_target(target: &Target) -> bool {
    match target {
        Target::Cels(layer) | Target::Layer(layer) | Target::Camera(layer) => valid_path(layer),
        Target::Audio(_) => true,
    }
}

fn valid_text(name: &str) -> bool {
    name.len() <= MAX_NAME && !name.chars().any(char::is_control)
}

impl Entry {
    /// Whether this entry fits the file's limits on text, frames and
    /// paths. Targets are resolved separately against the actual timeline.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        match self {
            Entry::Label(frame, name) => *frame < FRAMES && valid_text(name),
            Entry::Tick(target, frame, _) => *frame < FRAMES && valid_target(target),
            Entry::Note(target, frame, range, name) => {
                *range > 0
                    && frame.checked_add(*range).is_some_and(|end| end <= FRAMES)
                    && valid_target(target)
                    && valid_text(name)
                    && !name.trim().is_empty()
            }
            Entry::Wanted(folder, frame, name) => {
                *frame < FRAMES && valid_path(folder) && valid_text(name) && !name.trim().is_empty()
            }
            Entry::Drawing(cel, _) => cel.0.len() >= 2 && valid_path(cel),
        }
    }
}

// The wire order is also the order of the derived comparison on Entry.
// A tick, a note and a request can all share the same frame.
fn same_slot(a: &Entry, b: &Entry) -> bool {
    match (a, b) {
        (Entry::Label(i, _), Entry::Label(j, _)) => i == j,
        (Entry::Tick(x, i, _), Entry::Tick(y, j, _))
        | (Entry::Note(x, i, ..), Entry::Note(y, j, ..)) => x == y && i == j,
        (Entry::Wanted(x, i, _), Entry::Wanted(y, j, _)) => x == y && i == j,
        (Entry::Drawing(x, _), Entry::Drawing(y, _)) => x == y,
        _ => false,
    }
}

impl TryFrom<Vec<Entry>> for ClipAnnotations {
    type Error = CodecError;

    fn try_from(mut entries: Vec<Entry>) -> Result<Self> {
        if entries.len() > Self::LIMIT {
            return Err(CodecError::new("too many timeline annotations", 0));
        }
        let mut w = Writer::new();
        w.len(entries.len());
        for entry in &entries {
            if !entry.is_valid() {
                return Err(CodecError::new(
                    "invalid timeline annotation",
                    w.as_bytes().len(),
                ));
            }
            write_entry(&mut w, entry);
            if w.as_bytes().len() > MAX_BYTES {
                return Err(CodecError::new("timeline annotations exceed size limit", 0));
            }
        }
        entries.sort_unstable();
        if entries.windows(2).any(|pair| same_slot(&pair[0], &pair[1])) {
            return Err(CodecError::new("duplicate timeline annotation", 0));
        }
        Ok(Self(entries))
    }
}

fn write_target(w: &mut Writer, target: &Target) {
    let layer = match target {
        Target::Cels(layer) => (0, layer),
        Target::Layer(layer) => (1, layer),
        Target::Camera(layer) => (2, layer),
        Target::Audio(slot) => {
            w.u8(3);
            w.varint(u64::from(*slot));
            return;
        }
    };
    w.u8(layer.0);
    path(w, layer.1);
}

fn write_entry(w: &mut Writer, entry: &Entry) {
    match entry {
        Entry::Label(frame, name) => {
            w.u8(0);
            w.varint(u64::from(*frame));
            w.str(name);
        }
        Entry::Tick(target, frame, kind) => {
            w.u8(1);
            write_target(w, target);
            w.varint(u64::from(*frame));
            w.u8(match kind {
                Tick::InBetween => 0,
                Tick::InBetweenDone => 1,
                Tick::ReverseSheet => 2,
            });
        }
        Entry::Note(target, frame, range, name) => {
            w.u8(2);
            write_target(w, target);
            w.varint(u64::from(*frame));
            w.varint(u64::from(*range));
            w.str(name);
        }
        Entry::Wanted(folder, frame, name) => {
            w.u8(3);
            path(w, folder);
            w.varint(u64::from(*frame));
            w.str(name);
        }
        Entry::Drawing(cel, role) => {
            w.u8(4);
            path(w, cel);
            w.u8(match role {
                Role::Key => 0,
                Role::Breakdown => 1,
                Role::Between => 2,
            });
        }
    }
}

/// The version 1 bytes of the annotations alone.
#[must_use]
pub fn encode_annotations(notes: &ClipAnnotations) -> Vec<u8> {
    let mut w = Writer::new();
    w.len(notes.entries().len());
    for entry in notes.entries() {
        write_entry(&mut w, entry);
    }
    w.into_bytes()
}

fn read_target(r: &mut Reader<'_>) -> Result<Target> {
    match r.u8()? {
        0 => Ok(Target::Cels(read_path(r)?)),
        1 => Ok(Target::Layer(read_path(r)?)),
        2 => Ok(Target::Camera(read_path(r)?)),
        3 => Ok(Target::Audio(read_u32(r)?)),
        _ => Err(r.error("unknown annotation target")),
    }
}

fn name(r: &mut Reader<'_>) -> Result<String> {
    let bytes = r.bytes()?;
    if bytes.len() > MAX_NAME {
        return Err(r.error("annotation name is too long"));
    }
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| r.error("annotation name is not UTF-8"))
}

fn read_entry(r: &mut Reader<'_>) -> Result<Entry> {
    match r.u8()? {
        0 => Ok(Entry::Label(read_u32(r)?, name(r)?)),
        1 => Ok(Entry::Tick(
            read_target(r)?,
            read_u32(r)?,
            match r.u8()? {
                0 => Tick::InBetween,
                1 => Tick::InBetweenDone,
                2 => Tick::ReverseSheet,
                _ => return Err(r.error("unknown tick mark")),
            },
        )),
        2 => Ok(Entry::Note(
            read_target(r)?,
            read_u32(r)?,
            read_u32(r)?,
            name(r)?,
        )),
        3 => Ok(Entry::Wanted(read_path(r)?, read_u32(r)?, name(r)?)),
        4 => Ok(Entry::Drawing(
            read_path(r)?,
            match r.u8()? {
                0 => Role::Key,
                1 => Role::Breakdown,
                2 => Role::Between,
                _ => return Err(r.error("unknown drawing role")),
            },
        )),
        _ => Err(r.error("unknown timeline annotation")),
    }
}

/// Read annotations without following any layer references.
///
/// # Errors
/// Rejects malformed, unordered, duplicate or excessive annotations.
pub fn decode_annotations(bytes: &[u8]) -> Result<ClipAnnotations> {
    if bytes.len() > MAX_BYTES {
        return Err(CodecError::new("timeline annotations exceed size limit", 0));
    }
    let mut r = Reader::new(bytes);
    let count = r.len(3)?;
    if count > ClipAnnotations::LIMIT {
        return Err(r.error("too many timeline annotations"));
    }
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let entry = read_entry(&mut r)?;
        if !entry.is_valid()
            || entries
                .last()
                .is_some_and(|last| last > &entry || same_slot(last, &entry))
        {
            return Err(r.error("invalid or repeated timeline annotation"));
        }
        entries.push(entry);
    }
    finished(&r)?;
    Ok(ClipAnnotations(entries))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{ClipDocument, ClipRow, read, write};
    use crate::sqlite::Value;

    #[test]
    fn annotations_are_optional_and_separate_from_the_timeline() {
        let mut doc = ClipDocument::new(8, 8, 72.0);
        let empty = write(&doc).unwrap();
        doc.annotations = Some(ClipAnnotations::default());
        assert_eq!(write(&doc).unwrap(), empty);
        let folder = ClipLayerPath(vec![1]);
        let notes = ClipAnnotations::try_from(vec![
            Entry::Drawing(ClipLayerPath(vec![1, 0]), Role::Key),
            Entry::Label(8, "A: cut".into()),
            Entry::Note(Target::Audio(1), 2, 2, "Beat".into()),
            Entry::Wanted(folder.clone(), 2, "A2".into()),
            Entry::Tick(Target::Cels(folder), 2, Tick::InBetween),
            Entry::Tick(
                Target::Layer(ClipLayerPath(vec![3])),
                0,
                Tick::InBetweenDone,
            ),
            Entry::Tick(
                Target::Camera(ClipLayerPath(vec![4])),
                3,
                Tick::ReverseSheet,
            ),
        ])
        .unwrap();
        let bytes = encode_annotations(&notes);
        assert_eq!(decode_annotations(&bytes).unwrap(), notes);
        for end in 0..bytes.len() {
            assert!(decode_annotations(&bytes[..end]).is_err());
        }
        doc.annotations = Some(notes);
        let file = write(&doc).unwrap();
        let back = read(&file).unwrap();
        assert_eq!(back.annotations, doc.annotations);
        assert!(back.timeline.is_none());
        assert_eq!(write(&back).unwrap(), file);
    }

    #[test]
    fn limits_and_invalid_values_are_checked_before_attaching_properties() {
        for entry in [
            Entry::Label(FRAMES, String::new()),
            Entry::Label(0, "X".repeat(MAX_NAME + 1)),
            Entry::Label(0, "a\n4:b".into()),
            Entry::Note(Target::Audio(1), 0, 2, "a\tb".into()),
            Entry::Note(Target::Audio(1), 1, u32::MAX, "a".into()),
            Entry::Note(Target::Audio(1), 0, 0, "b".into()),
            Entry::Wanted(ClipLayerPath(vec![]), 0, "A".into()),
            Entry::Drawing(ClipLayerPath(vec![0]), Role::Between),
            Entry::Tick(
                Target::Layer(ClipLayerPath(vec![1; 65])),
                0,
                Tick::ReverseSheet,
            ),
        ] {
            let mut w = Writer::new();
            w.len(1);
            write_entry(&mut w, &entry);
            assert!(ClipAnnotations::try_from(vec![entry]).is_err());
            assert!(decode_annotations(w.as_bytes()).is_err());
        }
        assert!(decode_annotations(&[1, 4, 2, 0, 1, 9]).is_err());
        assert!(decode_annotations(&[2, 0, 1, 0, 0, 1, 1, b'b']).is_err());
        assert!(decode_annotations(&[1, 0, 1, 0, 0]).is_err());
        assert!(decode_annotations(&vec![0; MAX_BYTES + 1]).is_err());
        let mut count = Writer::new();
        count.len(ClipAnnotations::LIMIT + 1);
        count.raw(&vec![0; 3 * (ClipAnnotations::LIMIT + 1)]);
        assert!(decode_annotations(count.as_bytes()).is_err());
    }

    #[test]
    fn unknown_versions_and_bad_rows_stay_opaque() {
        let mut doc = ClipDocument::new(8, 8, 72.0);
        for (version, bytes) in [(2, vec![1, 0, 1, 1, b'A']), (1, vec![1, 0, 1, 1, b'\n'])] {
            doc.foreign.rows.push(ClipRow {
                table: "SueDocumentPart".into(),
                columns: vec![
                    ("Kind".into(), Value::Text("timeline-annotations".into())),
                    ("Version".into(), Value::Integer(version)),
                    ("Data".into(), Value::Blob(bytes)),
                ],
            });
        }
        let saved = write(&doc).unwrap();
        let decoded = read(&saved).unwrap();
        assert!(decoded.annotations.is_none());
        assert_eq!(
            decoded
                .foreign
                .rows
                .iter()
                .filter(|row| row.table == "SueDocumentPart")
                .count(),
            2
        );
        assert_eq!(write(&decoded).unwrap(), saved);
    }
}

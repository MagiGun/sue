//! The optional PNG in CanvasPreview is separate from SueDocumentPart.
//! This shape is taken from a user-supplied Clip Studio animation. Never
//! reinterpret an unknown encoding or another canvas's row.

use super::{ClipDocument, ClipPicture, ClipTable};
use crate::sqlite::Value;
use sue_core::RasterTile2D;

const COLUMNS: [&str; 7] = [
    "_PW_ID",
    "MainId",
    "CanvasId",
    "ImageType",
    "ImageWidth",
    "ImageHeight",
    "ImageData",
];
const TABLE: &str = "CREATE TABLE CanvasPreview(_PW_ID INTEGER PRIMARY KEY AUTOINCREMENT, MainId INTEGER DEFAULT NULL, CanvasId INTEGER DEFAULT NULL, ImageType INTEGER DEFAULT NULL, ImageWidth INTEGER DEFAULT NULL, ImageHeight INTEGER DEFAULT NULL, ImageData BLOB DEFAULT NULL)";
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_BYTES: usize = 12 << 20;

fn bytes_match(bytes: &[u8], w: u32, h: u32) -> bool {
    w > 0
        && h > 0
        && u64::from(w) * u64::from(h) <= MAX_PIXELS
        && bytes.len() <= MAX_BYTES
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR")
        && bytes.get(16..20) == Some(&w.to_be_bytes()[..])
        && bytes.get(20..24) == Some(&h.to_be_bytes()[..])
}

pub(super) fn decode(data: &[u8], width: u32, height: u32) -> Option<ClipPicture> {
    if !bytes_match(data, width, height) {
        return None;
    }
    let tile = crate::raster::decode_png(data).ok()?.tile;
    if (tile.width(), tile.height()) != (width, height) {
        return None;
    }
    Some(ClipPicture {
        width,
        height,
        rgba: tile.bytes()?.to_vec(),
    })
}

/// Write the PNG cover without changing the live layer stack. For
/// larger canvases, use Sue's small preview alone. Leave unsupported
/// rows, duplicate matches and other canvases entirely untouched.
pub fn set_canvas_preview(doc: &mut ClipDocument, tile: &RasterTile2D) -> bool {
    let (w, h) = (tile.width(), tile.height());
    if (w, h) != (doc.width, doc.height) || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return false;
    }
    let canvas = if doc.canvas_id == 0 { 1 } else { doc.canvas_id };
    // 8 bits a channel, as in every .clip file.
    let mut tile = tile.clone();
    tile.set_deep(false);
    let Ok(data) = crate::raster::encode_png(&tile) else {
        return false;
    };
    if !bytes_match(&data, w, h) {
        return false;
    }
    let table = doc
        .foreign
        .tables
        .iter_mut()
        .find(|table| table.name.eq_ignore_ascii_case("CanvasPreview"));
    let width = Value::Integer(i64::from(w));
    let height = Value::Integer(i64::from(h));
    if let Some(table) = table {
        let index = |key: &str| {
            table
                .columns
                .iter()
                .position(|name| name.eq_ignore_ascii_case(key))
        };
        let (Some(id), Some(kind), Some(x), Some(y), Some(blob)) = (
            index("CanvasId"),
            index("ImageType"),
            index("ImageWidth"),
            index("ImageHeight"),
            index("ImageData"),
        ) else {
            return false;
        };
        let mut matches = table.rows.iter_mut().filter(|(_, row)| {
            row.get(id).and_then(Value::int) == Some(canvas)
                && row.get(kind).and_then(Value::int) == Some(1)
        });
        let Some((_, row)) = matches.next() else {
            return false;
        };
        if matches.next().is_some()
            || row.len() <= x.max(y).max(blob)
            || !row[blob]
                .bytes()
                .is_some_and(|data| data.starts_with(b"\x89PNG\r\n\x1a\n"))
        {
            return false;
        }
        row[x] = width;
        row[y] = height;
        row[blob] = Value::Blob(data);
        return true;
    }
    doc.foreign.tables.push(ClipTable {
        name: "CanvasPreview".into(),
        sql: TABLE.into(),
        columns: COLUMNS.map(String::from).to_vec(),
        rows: vec![(
            1,
            vec![
                Value::Integer(1),
                Value::Integer(1),
                Value::Integer(canvas),
                Value::Integer(1),
                width,
                height,
                Value::Blob(data),
            ],
        )],
    });
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::{canvas_preview, read, write};
    use std::io::Cursor;
    fn rgb(v: u8) -> RasterTile2D {
        RasterTile2D::from_bytes(
            3,
            2,
            sue_core::PixelFormat::Rgba8,
            [v, 34, 78, 255].repeat(6),
        )
        .unwrap()
    }
    #[test]
    fn native_canvas_preview_roundtrips_without_sue_parts() {
        let mut doc = ClipDocument::new(3, 2, 72.);
        doc.canvas_id = 12;
        assert!(set_canvas_preview(&mut doc, &rgb(56)));
        let bytes = write(&doc).unwrap();
        let (picture, size) = canvas_preview(&mut Cursor::new(&bytes), || false).unwrap();
        assert_eq!(size, [3, 2]);
        assert_eq!(picture.rgba, rgb(56).bytes().unwrap());
        let mut back = read(&bytes).unwrap();
        assert!(back.preview.is_none());
        assert!(set_canvas_preview(&mut back, &rgb(112)));
        let bytes = write(&back).unwrap();
        let (picture, _) = canvas_preview(&mut Cursor::new(&bytes), || false).unwrap();
        assert_eq!(picture.rgba, rgb(112).bytes().unwrap());
        assert!(canvas_preview(&mut Cursor::new(&bytes), || true).is_none());
    }
    #[test]
    fn native_canvas_preview_protects_other_canvases_columns_and_unknown_formats() {
        let mut doc = ClipDocument::new(3, 2, 72.);
        doc.canvas_id = 8;
        assert!(set_canvas_preview(&mut doc, &rgb(1)));
        let table = &mut doc.foreign.tables[0];
        table.columns.push("Style".into());
        let row = &mut table.rows[0].1;
        row.push(Value::Text("Future".into()));
        let mut other = row.clone();
        other[2] = Value::Integer(9);
        table.rows.push((2, other.clone()));
        assert!(set_canvas_preview(&mut doc, &rgb(42)));
        let table = &mut doc.foreign.tables[0];
        assert_eq!(table.rows[1].1, other);
        assert_eq!(table.rows[0].1[7].text(), Some("Future"));
        table.rows[0].1[3] = Value::Integer(77);
        let before = doc.foreign.clone();
        assert!(!set_canvas_preview(&mut doc, &rgb(63)));
        assert_eq!(before, doc.foreign);
        let data = other[6].bytes().unwrap();
        assert!(decode(data, 2, 3).is_none());
        assert!(decode(data, u32::MAX, u32::MAX).is_none());
    }
    #[test]
    #[ignore = "set SUE_CLIP_TUTORIAL to the native 36-frame animation"]
    fn local_native_canvas_preview() {
        let path = std::env::var_os("SUE_CLIP_TUTORIAL").unwrap();
        let (picture, size) =
            canvas_preview(&mut std::fs::File::open(path).unwrap(), || false).unwrap();
        assert_eq!(size, [2334, 1658]);
        assert_eq!([picture.width, picture.height], size);
        assert_eq!(picture.rgba.len(), 2334 * 1658 * 4);
    }
}

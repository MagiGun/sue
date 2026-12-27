//! The picture kept in Sue's document parts or Clip Studio's CanvasPreview.

use std::io::{Read, Seek, SeekFrom};

use super::{ClipPicture, Database, Rows, parts, plain_part};
use crate::clip::container::{be64, sniff};

/// The saved preview and original canvas dimensions, without loading
/// the external bitmaps. A foreign file with no such preview can use the
/// regular reader. A nonstandard header is walked by chunk sizes.
pub fn canvas_preview<R: Read + Seek + ?Sized>(
    input: &mut R,
    cancelled: impl Fn() -> bool,
) -> Option<(ClipPicture, [u32; 2])> {
    let len = input.seek(SeekFrom::End(0)).ok()?;
    input.rewind().ok()?;
    let mut header = [0; 24];
    input.read_exact(&mut header).ok()?;
    if !sniff(&header) {
        return None;
    }
    let mut at = be64(&header, 16)?;
    for _ in 0..4096 {
        if cancelled() || at.checked_add(16)? > len {
            return None;
        }
        input.seek(SeekFrom::Start(at)).ok()?;
        let mut chunk = [0; 16];
        input.read_exact(&mut chunk).ok()?;
        if !chunk.starts_with(b"CHNK") {
            return None;
        }
        let size = be64(&chunk, 8)?;
        at = (at + 16).checked_add(size)?;
        if at > len {
            return None;
        }
        if &chunk[4..8] == b"Head" && size == 40 {
            input.read_exact(&mut header).ok()?;
            if be64(&header, 0)? == 256 && be64(&header, 16)? == 16 {
                let offset = be64(&header, 8)?;
                if offset >= at {
                    at = offset;
                }
            }
        } else if &chunk[4..8] == b"SQLi" {
            if size > 16 << 20 {
                return None;
            }
            let mut bytes = vec![0; size as usize];
            input.read_exact(&mut bytes).ok()?;
            return (!cancelled()).then(|| saved(&bytes))?;
        }
    }
    None
}

fn saved(bytes: &[u8]) -> Option<(ClipPicture, [u32; 2])> {
    let database = Database::open(bytes).ok()?;
    let table = database.table("Canvas").ok()??;
    let canvas = Rows::new(Some(&table), None);
    let side = |column| {
        let value = canvas.value(0, column)?.real()?.round();
        (1.0..=300_000.0).contains(&value).then_some(value as u32)
    };
    let size = [side("CanvasWidth")?, side("CanvasHeight")?];
    if let Some(small) = sue_part(&database) {
        return Some((small, size));
    }
    let id = canvas.int(0, "MainId");
    let table = database.table("CanvasPreview").ok()??;
    let covers = Rows::new(Some(&table), None);
    let cover = (0..table.rows.len()).find_map(|i| {
        if covers.int(i, "ImageType") != 1 || covers.int(i, "CanvasId") != id {
            return None;
        }
        let w = u32::try_from(covers.int(i, "ImageWidth")).ok()?;
        let h = u32::try_from(covers.int(i, "ImageHeight")).ok()?;
        let data = covers.value(i, "ImageData")?.bytes()?;
        Some((data, w, h))
    })?;
    let image = crate::clip::cover::decode(cover.0, cover.1, cover.2)?;
    Some((image, size))
}

fn sue_part(database: &Database<'_>) -> Option<ClipPicture> {
    let entry = database
        .schema()
        .iter()
        .find(|entry| entry.name == "SueDocumentPart")?;
    let table = database.table(&entry.name).ok()??;
    let rows = Rows::new(Some(&table), Some(&entry.sql));
    let data = (0..table.rows.len()).find_map(|row| {
        let (kind, data) = plain_part(&rows, row, &["Kind", "Version", "Data"])?;
        (kind == "preview").then_some(data)
    })?;
    parts::decode_picture(data).ok()
}

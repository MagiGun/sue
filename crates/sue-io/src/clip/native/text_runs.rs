//! Clip Studio can apply emphasis to a regular face. Record 33 has
//! the layer default and record 11 has the individual character ranges.

use super::{ClipTextRun, le32_at};

pub(super) fn flags(run: &ClipTextRun) -> u32 {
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

/// Full record 11. Offsets count UTF-16 code units in TextLayerString,
/// including both surrogates and every line break. Only split where the
/// emphasis changes. Other style differences stay in Sue's text part.
pub(super) fn write(runs: &[ClipTextRun]) -> Vec<u8> {
    let mut data = vec![0; 4];
    let mut start = 0_u32;
    let mut end = 0_u32;
    let mut spans = runs.iter().filter(|run| !run.text.is_empty()).peekable();
    while let Some(run) = spans.next() {
        let length = u32::try_from(run.text.encode_utf16().count()).unwrap_or(u32::MAX);
        end = end.saturating_add(length);
        if spans.peek().is_some_and(|next| flags(next) == flags(run)) {
            continue;
        }
        data.extend(start.to_le_bytes());
        data.extend((end - start).to_le_bytes());
        data.extend(26_u32.to_le_bytes());
        data.extend(flags(run).to_le_bytes());
        data.extend([0; 14]);
        start = end;
    }
    let count = u32::try_from((data.len() - 4) / 30).unwrap_or(u32::MAX);
    data[..4].copy_from_slice(&count.to_le_bytes());
    data
}

fn emphasize(style: &mut ClipTextRun, flags: u32) {
    style.bold |= flags & 1 != 0;
    style.italic |= flags & 2 != 0;
}

pub(super) fn read(
    text: &str,
    mut style: ClipTextRun,
    flags: u32,
    ranges: Option<&[u8]>,
) -> Vec<ClipTextRun> {
    if let Some(runs) = ranges.and_then(|data| styled(text, &style, flags, data)) {
        return runs;
    }
    // A short or unfamiliar list must not cost the layer its words.
    emphasize(&mut style, flags);
    style.text = text.replace("\r\n", "\n").replace('\r', "\n");
    vec![style]
}

/// Each entry of the observed full list has a UTF-16 start and length,
/// the tag 26, then 18 bytes. Only accept a complete, contiguous list.
/// Walk the original text once so neither non-BMP characters nor CRLF
/// normalization displace the following range.
fn styled(text: &str, style: &ClipTextRun, flags: u32, data: &[u8]) -> Option<Vec<ClipTextRun>> {
    let count = usize::try_from(le32_at(data, 0)?).ok()?;
    let (entries, tail) = data.get(4..)?.as_chunks::<30>();
    // Bound both the number of styles and the family bytes cloned into
    // them. An untrusted layer can pair a long name with tiny spans.
    if !tail.is_empty()
        || entries.len() != count
        || count == 0
        || count > 65_536
        || count.saturating_mul(style.font.len()) > 1 << 22
    {
        return None;
    }
    let mut runs = Vec::<ClipTextRun>::new();
    let mut chars = text.chars();
    let mut offset = 0_u32;
    let mut after_cr = false;
    for entry in entries {
        if le32_at(entry, 0)? != offset || le32_at(entry, 8)? != 26 {
            return None;
        }
        let end = offset.checked_add(le32_at(entry, 4)?)?;
        if end == offset {
            return None;
        }
        let mut run = style.clone();
        // For mixed text, a regular span can override a bold default.
        let default = if count == 1 { flags } else { 0 };
        emphasize(&mut run, default | le32_at(entry, 12)?);
        while offset < end {
            let ch = chars.next()?;
            offset = offset.checked_add(ch.len_utf16() as u32)?;
            if offset > end {
                return None;
            }
            if ch != '\n' || !after_cr {
                run.text.push(if ch == '\r' { '\n' } else { ch });
            }
            after_cr = ch == '\r';
        }
        if let Some(last) = runs.last_mut()
            && (last.bold, last.italic) == (run.bold, run.italic)
        {
            last.text.push_str(&run.text);
        } else if !run.text.is_empty() {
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
        let Some(ClipContent::Text(text)) = content_of_columns(&columns) else {
            panic!("expected the fallback text layer");
        };
        assert_eq!(text.runs[0].font, "Example");
        assert!(text.runs[0].bold);
        columns[2].1 = Value::Blob(le(100));
        assert!(content_of_columns(&columns).is_none());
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

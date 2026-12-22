//! Round-trip script tables. The two IDs identify the text, and the
//! original words guard against edits since the file was handed out.
//! Row order, descriptive page numbers and file names do not identify it.

use std::collections::{BTreeMap, BTreeSet};

use sue_core::{Arena, EntityId};
use sue_io::DelimitedFormat;
use sue_model::foreign::Fingerprint;

use super::super::StoryEditor;
use super::language_tag;

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_CELLS: usize = 200_000;
// Bound the work of laying out any one block for the review pane.
const MAX_CELL_BYTES: usize = 64 * 1024;
const MAX_LANGUAGES: usize = 32;
const COLUMNS: [&str; 5] = ["page", "text", "page_id", "layer_id", "source"];
const PREFIX: &str = "draft:";
const BASE: &str = "base:";

#[derive(Clone, Debug)]
pub(super) struct Record {
    pub number: usize,
    pub page: EntityId,
    pub layer: EntityId,
    pub source: String,
    pub drafts: Vec<String>,
    pub bases: Vec<String>,
}

#[derive(Clone, Debug)]
pub(super) struct Sheet {
    pub languages: Vec<String>,
    pub rows: Vec<Record>,
}

/// A spreadsheet can evaluate even a quoted cell as a formula. Prefix
/// such cells, and double a literal leading apostrophe for reversibility.
fn guarded(text: &str) -> bool {
    text.starts_with(['\'', '\t', '\r', '\n'])
        || text.trim_start().starts_with(['=', '+', '-', '@'])
}

fn safe_cell(text: &str) -> String {
    if guarded(text) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

fn words(text: &str) -> String {
    let unguarded = text
        .strip_prefix('\'')
        .filter(|s| guarded(s))
        .unwrap_or(text);
    unguarded.replace("\r\n", "\n")
}

/// Detect a translation changed since export, including an inactive one.
/// The source has a separate, human-readable comparison. Use a text
/// prefix so spreadsheet programs leave leading zeroes alone.
pub(super) fn version(layer: EntityId, tag: &str, draft: Option<&str>) -> String {
    let mut print = Fingerprint::new();
    print.text(&layer.to_string());
    print.text(tag);
    print.word(u64::from(draft.is_some()));
    print.text(draft.unwrap_or_default());
    let bytes = print.finish();
    let mut short = [0; 8];
    short.copy_from_slice(&bytes[..8]);
    format!("v{:016x}", u64::from_be_bytes(short))
}

pub(super) fn targets(field: &str) -> Result<Vec<String>, String> {
    let mut seen = BTreeSet::new();
    if field.trim().is_empty() {
        return Ok(vec!["translation".to_owned()]);
    }
    field
        .split(',')
        .map(|tag| {
            let name = language_tag(tag).ok_or_else(|| tr!("script-invalid-tag"))?;
            if !seen.insert(name.clone()) {
                return Err(tr!("script-duplicate-tag", tag = name));
            }
            if seen.len() > MAX_LANGUAGES {
                return Err(tr!("script-too-big"));
            }
            Ok(name)
        })
        .collect()
}

pub(super) fn export(
    format: &DelimitedFormat,
    editor: &StoryEditor,
    arena: &Arena,
    languages: &[String],
) -> Result<Vec<u8>, String> {
    let fields = COLUMNS.len() + 2 * languages.len();
    if (editor.entries.len() + 1).saturating_mul(fields) > MAX_CELLS {
        return Err(tr!("script-too-big"));
    }
    let mut header: Vec<String> = COLUMNS.iter().map(|name| (*name).to_owned()).collect();
    header.extend(languages.iter().map(|tag| format!("{PREFIX}{tag}")));
    header.extend(languages.iter().map(|tag| format!("{BASE}{tag}")));
    let mut rows = vec![header];
    let mut size = 0;
    for entry in &editor.entries {
        let entity = arena
            .get_by_id(entry.layer)
            .map_err(|_| tr!("script-stale-export"))?;
        if entity.revision() != entry.revision || !entry.language.intact() {
            return Err(tr!("script-stale-export"));
        }
        let mut row = vec![
            entry.number.to_string(),
            entry.ordinal.to_string(),
            entry.page.to_string(),
            entry.layer.to_string(),
            safe_cell(entry.source()),
        ];
        for tag in languages {
            row.push(safe_cell(
                entry.saved_words(entity, tag).unwrap_or_default(),
            ));
        }
        for tag in languages {
            row.push(version(entry.layer, tag, entry.saved_words(entity, tag)));
        }
        if row.iter().any(|text| text.len() > MAX_CELL_BYTES) {
            return Err(tr!("script-cell-size", number = rows.len() + 1));
        }
        if row.iter().any(|text| text.contains('\0')) {
            return Err(tr!("script-encoding"));
        }
        size += row.iter().map(String::len).sum::<usize>();
        if size > MAX_BYTES {
            return Err(tr!("script-too-big"));
        }
        rows.push(row);
    }
    let data = format.write_rows(&rows);
    if data.len() > MAX_BYTES {
        return Err(tr!("script-too-big"));
    }
    Ok(data)
}

impl Sheet {
    pub(super) fn read(format: &DelimitedFormat, bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err(tr!("script-too-big"));
        }
        if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
            return Err(tr!("script-encoding"));
        }
        let mut table = format
            .read_rows_checked(bytes, MAX_CELLS)
            .map_err(|_| tr!("script-malformed"))?
            .into_iter();
        let header = table.next().ok_or_else(|| tr!("script-header"))?;
        if header.len() > COLUMNS.len() + MAX_LANGUAGES * 2 {
            return Err(tr!("script-too-big"));
        }
        let mut known = BTreeSet::new();
        let mut versions = BTreeMap::new();
        let mut languages = Vec::new();
        let mut columns = Vec::new();
        for (index, name) in header.iter().enumerate() {
            if !known.insert(name.as_str()) {
                return Err(tr!("script-header"));
            }
            if let Some(raw) = name.strip_prefix(PREFIX) {
                let tag = language_tag(raw).ok_or_else(|| tr!("script-invalid-tag"))?;
                if languages.contains(&tag) {
                    return Err(tr!("script-duplicate-tag", tag = tag));
                }
                languages.push(tag);
                columns.push(index);
            } else if let Some(raw) = name.strip_prefix(BASE) {
                let tag = language_tag(raw).ok_or_else(|| tr!("script-invalid-tag"))?;
                if versions.insert(tag, index).is_some() {
                    return Err(tr!("script-header"));
                }
            } else if !COLUMNS.contains(&name.as_str()) {
                return Err(tr!("script-header"));
            }
        }
        if languages.is_empty()
            || languages.len() != versions.len()
            || !COLUMNS.iter().all(|field| known.contains(*field))
        {
            return Err(tr!("script-header"));
        }
        let bases = languages
            .iter()
            .map(|tag| {
                versions
                    .get(tag)
                    .copied()
                    .ok_or_else(|| tr!("script-header"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let at = |field: &str| {
            header
                .iter()
                .position(|known| known == field)
                .ok_or_else(|| tr!("script-header"))
        };
        let (page, layer, source) = (at("page_id")?, at("layer_id")?, at("source")?);
        let mut rows = Vec::new();
        let mut seen = BTreeSet::new();
        for (index, fields) in table.enumerate() {
            let number = index + 2;
            if fields.iter().any(|text| text.len() > MAX_CELL_BYTES) {
                return Err(tr!("script-cell-size", number = number));
            }
            if fields.iter().all(|text| text.trim().is_empty()) {
                continue;
            }
            if fields.len() != header.len() {
                return Err(tr!(
                    "script-columns",
                    number = number,
                    expected = header.len()
                ));
            }
            let id = |at: usize| {
                fields[at]
                    .trim()
                    .parse::<EntityId>()
                    .ok()
                    .filter(|id| !id.is_nil())
                    .ok_or_else(|| tr!("script-id", number = number))
            };
            let (page, layer) = (id(page)?, id(layer)?);
            if !seen.insert(layer) {
                return Err(tr!("script-duplicate-row", number = number));
            }
            rows.push(Record {
                number,
                page,
                layer,
                source: words(&fields[source]),
                drafts: columns.iter().map(|&index| words(&fields[index])).collect(),
                bases: bases.iter().map(|&index| fields[index].clone()).collect(),
            });
        }
        if rows.is_empty() {
            return Err(tr!("script-empty"));
        }
        Ok(Self { languages, rows })
    }
}

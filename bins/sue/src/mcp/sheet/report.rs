//! Keep numeric track and frame IDs authoritative, including for repeated
//! names, reserved tracks and explicit rows without instructions.
use super::*;

// Avoid multiplying a huge imported note by the number of batched calls.
// Mark shortened values explicitly and never return the shortened tuple
// as an ordinary values array.
const SHORT: usize = 1024;
const SINGLE: usize = 64 * 1024;

fn short(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit)]
}

pub(in super::super) fn summary(cues: &Cues) -> Json {
    let mut fields = json!({});
    for (name, kind) in FIELDS {
        let [header, field, ..] = cues.extension_counts(kind, 0, 0);
        fields[name] = json!({
            "columns":cues.names(kind).len(),
            "heading_extensions":header,"field_extensions":field
        });
    }
    fields
}

pub(super) fn heading(name: Option<&str>, full: bool, out: &mut Json) {
    let limit = if full { SINGLE } else { SHORT };
    out["heading"] = json!(name.map(|s| short(s, limit)));
    out["heading_truncated"] = name.is_some_and(|s| s.len() > limit).into();
}

pub(super) fn columns(cues: &Cues, field: Option<&str>, offset: usize, out: &mut Json) {
    let mut columns = FIELDS
        .into_iter()
        .filter(|(name, _)| field.is_none_or(|v| v == *name))
        .flat_map(|(name, kind)| {
            cues.names(kind)
                .iter()
                .enumerate()
                .map(move |(track, title)| (name, kind, track, title))
        })
        .skip(offset);
    let list = columns
        .by_ref()
        .take(PAGE)
        .map(|(name, kind, track, title)| {
            let extra = cues.extension_counts(kind, track, 0)[2];
            let mut column = json!({
                "field":name,"track":track,"track_extensions":extra,
                "rows":cues.records(kind,track).count(),"cues":cues.cells(kind,track).count()
            });
            heading(Some(title), false, &mut column);
            column
        })
        .collect::<Vec<_>>();
    out["next_offset"] = json!(columns.next().map(|_| offset.saturating_add(PAGE)));
    out["columns"] = Json::Array(list);
}

fn record(cues: &Cues, kind: CueKind, track: usize, frame: u32, limit: usize) -> Json {
    let values = cues.cell(kind, track, frame).unwrap_or_default();
    let [_, _, _, row, instruction] = cues.extension_counts(kind, track, frame);
    let mut result = json!({
        "frame":frame,"present":row.is_some(),"frame_extensions":row,
        "instruction_extensions":instruction,
        "continues":values.first().is_some_and(|s|s==xdts::HOLD)
    });
    let bytes = values.iter().map(String::len).sum::<usize>();
    if bytes > limit {
        result["values"] = Json::Null;
        result["value_bytes"] = bytes.into();
        result["truncated"] = true.into();
        let per_field = SHORT / values.len();
        result["snippet"] = json!(
            values
                .iter()
                .map(|s| short(s, per_field))
                .collect::<Vec<_>>()
        );
    } else {
        result["values"] = json!(values);
    }
    result
}

pub(super) fn rows(
    cues: &Cues,
    kind: CueKind,
    track: usize,
    frame: Option<u32>,
    offset: usize,
    out: &mut Json,
) {
    out["track_extensions"] = json!(cues.extension_counts(kind, track, 0)[2]);
    if let Some(f) = frame {
        let mut row = record(cues, kind, track, f, SINGLE);
        if row["continues"] == true {
            row["source_frame"] = json!(
                cues.cells(kind, track)
                    .take_while(|(at, _)| *at < f)
                    .filter(|(_, values)| values[0] != xdts::HOLD)
                    .map(|(at, _)| at)
                    .last()
            );
        }
        out["record"] = row;
    } else {
        let mut rows = cues.records(kind, track).skip(offset);
        out["rows"] = Json::Array(
            rows.by_ref()
                .take(PAGE)
                .map(|(f, _)| record(cues, kind, track, f, SHORT))
                .collect(),
        );
        out["next_offset"] = json!(rows.next().map(|_| offset.saturating_add(PAGE)));
    }
}

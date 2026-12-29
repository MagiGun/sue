//! Carry MaterialFile metadata separately from the existing borrowed archive format.
use super::{
    Archive, BTreeMap, BrushPreset, Budget, NewTable, Reader, Row, Table, Value, Writer, create,
    kept, kept_materials, put_extra, values,
};

pub(super) fn keep(
    preset: &mut BrushPreset,
    files: &Table,
    types: &BTreeMap<String, String>,
    budget: &mut Budget,
) -> Result<(), String> {
    let (Some(path), Some(data)) = (files.column("OriginalPath"), files.column("FileData")) else {
        return Ok(());
    };
    let columns: Vec<_> = files
        .columns
        .iter()
        .enumerate()
        .filter(|(i, name)| *i != data && !name.eq_ignore_ascii_case("_PW_ID"))
        .collect();
    if columns.len() <= 1 {
        return Ok(());
    }
    let mut out = Writer::new();
    // Only the archives that actually fit the retention budget. Use the
    // last exact path as material resolution does, and never copy FileData.
    for archive in kept_materials(preset) {
        let Some((_, source)) = files.rows.iter().rev().find(|(_, row)| {
            row.get(path).and_then(Value::text) == Some(archive.path)
                && row.get(data).and_then(Value::bytes).is_some()
        }) else {
            continue;
        };
        let start = out.as_bytes().len();
        out.len(columns.len());
        // Debit the borrowed payload before writing it. The remaining
        // charge below includes labels, types and the row framing.
        let mut payload = 0;
        for &(index, name) in &columns {
            let value = source.get(index).unwrap_or(&Value::Null);
            if let Some(bytes) = value.bytes() {
                budget.charge(bytes.len())?;
                payload += bytes.len();
            }
            let kind = types.get(name).map_or("", String::as_str);
            Row::write_cell(&mut out, name, kind, value);
        }
        budget.charge(out.as_bytes().len() - start - payload)?;
    }
    let bytes = out.into_bytes();
    if !bytes.is_empty() {
        put_extra(preset, kept::MATERIAL_ROWS, bytes);
    }
    Ok(())
}

fn saved(preset: &BrushPreset) -> BTreeMap<String, Row> {
    let mut rows = BTreeMap::new();
    let mut reader = Reader::new(preset.extra(kept::MATERIAL_ROWS).unwrap_or_default());
    while !reader.is_empty() {
        let Some(row) = Row::read(&mut reader) else {
            break;
        };
        if let Some(path) = row.get("OriginalPath").and_then(Value::text) {
            rows.insert(path.to_owned(), row);
        }
    }
    rows
}

pub(super) fn table(preset: &BrushPreset, used: &[Archive<'_>]) -> NewTable {
    let mut saved = saved(preset);
    let mut entries = Vec::with_capacity(used.len());
    for source in used {
        let mut row = saved.remove(source.path).unwrap_or_default();
        let catalog = source
            .path
            .strip_suffix(":data:material_0.layer")
            .unwrap_or(source.path);
        for (name, kind, default) in [
            ("InstallFolder", "INTEGER", Value::Integer(0)),
            ("OriginalPath", "TEXT", Value::Text(source.path.to_owned())),
            ("OldMaterial", "INTEGER", Value::Integer(0)),
            ("FileData", "BLOB", Value::Null),
            ("CatalogPath", "TEXT", Value::Text(catalog.to_owned())),
            ("MaterialUuid", "TEXT", Value::Text(String::new())),
        ] {
            if row.get(name).is_none() {
                row.set(name, kind, default);
            }
        }
        entries.push(row);
    }
    let (sql, columns) = create("MaterialFile", &entries.iter().collect::<Vec<_>>());
    let data = columns
        .iter()
        .position(|key| key.eq_ignore_ascii_case("FileData"));
    let rows = entries
        .into_iter()
        .zip(used)
        .zip(1_i64..)
        .map(|((row, source), id)| {
            let mut cells = values(&row, &columns);
            if let Some(at) = data {
                cells[at + 1] = Value::Blob(source.data.to_vec());
            }
            (id, cells)
        })
        .collect();
    NewTable {
        name: "MaterialFile".to_owned(),
        sql,
        rows,
    }
}

#[test]
fn the_material_budget_includes_the_exact_encoded_metadata_once() {
    let mut preset = BrushPreset::new("Catalog");
    let mut archive = Writer::new();
    archive.len(1);
    archive.bytes(&[]);
    archive.str(".:catalog");
    archive.bytes(b"opaque");
    put_extra(&mut preset, kept::MATERIALS, archive.into_bytes());
    let files = Table {
        name: "MaterialFile".to_owned(),
        columns: ["OriginalPath", "FileData", "Other"]
            .map(str::to_owned)
            .to_vec(),
        rows: vec![(
            1,
            vec![
                Value::Text(".:catalog".to_owned()),
                Value::Blob(b"opaque".to_vec()),
                Value::Blob(vec![9; 300]),
            ],
        )],
    };
    let mut budget = Budget {
        remaining: 800,
        opaque: 0,
    };
    let types = BTreeMap::new();
    keep(&mut preset, &files, &types, &mut budget).unwrap();
    let cost = preset.extra(kept::MATERIAL_ROWS).unwrap().len();
    assert_eq!(budget.remaining, 800 - cost);
    for limit in [299, cost - 1] {
        budget.remaining = limit;
        assert_eq!(
            keep(&mut preset, &files, &types, &mut budget).unwrap_err(),
            super::MATERIAL_LIMIT
        );
    }
    budget.remaining = cost;
    keep(&mut preset, &files, &types, &mut budget).unwrap();
    assert_eq!(budget.remaining, 0);
}

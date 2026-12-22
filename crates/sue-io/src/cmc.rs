//! Page order in a Clip Studio Paint story index (`.cmc`).
//! The caller resolves the returned names beside the index and checks that
//! each is a regular file there, including after resolving filesystem links.

use crate::sqlite::{Database, Table, Value};
use std::collections::{HashMap, HashSet};

/// Maximum index size in bytes. Callers can bound the file read up front.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_NODES: usize = 4096;

/// Read the sibling `.clip` basenames in story order without opening any pages.
///
/// # Errors
/// Returns an error if the index is broken, exceeds 16 MiB or 4096 nodes,
/// or contains anything other than a tree of distinct local page links.
pub fn read(bytes: &[u8]) -> Result<Vec<String>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("the story index exceeds 16 MiB".to_owned());
    }
    let db = Database::open_bounded(bytes, MAX_NODES, 256)?;
    if !bytes.len().is_multiple_of(db.page_size()) {
        return Err("the story index ends in a partial database page".to_owned());
    }
    let project = table(&db, "Project")?;
    let [(_, row)] = project.rows.as_slice() else {
        return Err("expected one project in the story index".to_owned());
    };
    let root = index(&row[column(&project, "ProjectRootCanvasNode")?])?;
    drop(project);

    let canvas = table(&db, "CanvasNode")?;
    let id = column(&canvas, "MainId")?;
    let next = column(&canvas, "NextIndex")?;
    let child = column(&canvas, "FirstChildIndex")?;
    let link = column(&canvas, "LinkPath")?;
    let mut nodes = HashMap::new();
    for (_, row) in &canvas.rows {
        let id = index(&row[id])?;
        if id == 0 || nodes.insert(id, row).is_some() {
            return Err("zero or duplicate node ID in the story index".to_owned());
        }
    }

    // MainId is independent of both SQLite row order and the file number.
    // Remove visited nodes so even a cycle through a folder fails promptly.
    let mut pending = vec![root];
    let mut pages = Vec::new();
    let mut names = HashSet::new();
    while let Some(id) = pending.pop() {
        let row = nodes
            .remove(&id)
            .ok_or("missing or repeated node in the story index")?;
        let sibling = index(&row[next])?;
        let first = index(&row[child])?;
        if id == root && (sibling != 0 || first == 0) {
            return Err("invalid story root or empty project".to_owned());
        }
        if sibling != 0 {
            pending.push(sibling);
        }
        match (&row[link], first) {
            (Value::Text(path), 0) => {
                let name =
                    basename(path).ok_or("expected a sibling .clip page in the story index")?;
                if !names.insert(name.to_lowercase().to_uppercase()) {
                    return Err("duplicate .clip page in the story index".to_owned());
                }
                pages.push(name.to_owned());
            }
            (Value::Null, child) if child != 0 => pending.push(child),
            _ => return Err("unsupported page or folder link in the story index".to_owned()),
        }
    }
    if !nodes.is_empty() {
        return Err("unlinked nodes in the story index".to_owned());
    }
    Ok(pages)
}

fn table(db: &Database<'_>, name: &str) -> Result<Table, String> {
    let mut entries = db
        .schema()
        .iter()
        .filter(|e| e.kind == "table" && e.name == name);
    let entry = entries
        .next()
        .ok_or_else(|| format!("missing {name} table in the story index"))?;
    if entries.next().is_some() || entry.sql.len() > 64 * 1024 {
        return Err(format!("duplicate or oversized {name} table definition"));
    }
    db.table(name)?
        .ok_or_else(|| format!("invalid {name} table in the story index"))
}

fn column(table: &Table, name: &str) -> Result<usize, String> {
    table
        .column(name)
        .filter(|&i| {
            !table.columns[i + 1..]
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| format!("missing or ambiguous {name} in the story index"))
}

fn index(value: &Value) -> Result<i64, String> {
    match value {
        Value::Integer(i) if *i >= 0 => Ok(*i),
        _ => Err("invalid node index in the story".to_owned()),
    }
}

fn basename(path: &str) -> Option<&str> {
    let name = path.strip_prefix(".:")?;
    let (stem, extension) = name.rsplit_once('.')?;
    // Apply the same checks everywhere. A backslash is a separator on
    // Windows and a colon can select a drive or alternate data stream.
    if !extension.eq_ignore_ascii_case("clip")
        || name.encode_utf16().count() > 255
        || stem.is_empty()
        || stem.starts_with('.')
        || stem != stem.trim()
        || stem.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', '\u{fffd}'])
        || stem.chars().any(|c| {
            c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    let base = stem.split('.').next()?.trim_end().to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    ) || base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"))
        .is_some_and(|n| matches!(n, "¹" | "²" | "³") || matches!(n.as_bytes(), [b'0'..=b'9']))
    {
        return None;
    }
    Some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sqlite::{NewTable, Value::Integer, write};

    fn node(id: i64, next: i64, first: i64, path: Option<&str>) -> Vec<Value> {
        vec![
            Integer(id),
            Integer(next),
            Integer(first),
            path.map_or(Value::Null, |s| Value::Text(s.to_owned())),
        ]
    }

    fn story(nodes: Vec<Vec<Value>>) -> Vec<u8> {
        write(&[
            NewTable {
                name: "Project".into(),
                sql: "CREATE TABLE Project(ProjectRootCanvasNode INTEGER)".into(),
                rows: vec![(1, vec![Integer(20)])],
            },
            NewTable {
                name: "CanvasNode".into(),
                sql: "CREATE TABLE CanvasNode(MainId INTEGER, NextIndex INTEGER, FirstChildIndex INTEGER, LinkPath TEXT)".into(),
                rows: (1..).zip(nodes).collect(),
            },
        ])
    }

    #[test]
    fn round_trip_follows_links_across_folders_instead_of_sorting() {
        let bytes = story(vec![
            node(4, 0, 0, Some(".:a.clip")),
            node(20, 0, 42, None),
            node(3, 0, 0, Some(".:第二頁.CLIP")),
            node(42, 4, 89, None),
            node(89, 3, 0, Some(".:Z first.clip")),
        ]);
        assert_eq!(
            read(&bytes).unwrap(),
            ["Z first.clip", "第二頁.CLIP", "a.clip"]
        );
    }

    #[test]
    fn only_simple_sibling_clip_names_are_accepted() {
        for path in [
            "page.clip",
            ".:",
            ".:.clip",
            ".:..clip",
            ".:../a.clip",
            ".:dir/a.clip",
            r".:..\a.clip",
            r".:\\host\share\a.clip",
            r".:C:\a.clip",
            ".:C:a.clip",
            ".:/a.clip",
            ".:a:b.clip",
            ".:a.clip.exe",
            ".:a.clip ",
            ".: a.clip",
            ".:a*.clip",
            ".:a?.clip",
            ".:a\0.clip",
            ".:a\n.clip",
            ".:a\u{202e}.clip",
            ".:CON.clip",
            ".:nUl .page.clip",
            ".:COM1.extra.clip",
            ".:lpt².clip",
            ".:CONIN$.clip",
        ] {
            let bytes = story(vec![node(20, 0, 1, None), node(1, 0, 0, Some(path))]);
            assert!(read(&bytes).is_err(), "{path:?}");
        }
        assert!(basename(&format!(".:{}.clip", "a".repeat(251))).is_none());
    }

    #[test]
    fn broken_trees_fail_without_returning_partial_stories() {
        let page = |id, next| node(id, next, 0, Some(".:a.clip"));
        for rest in [
            vec![],
            vec![page(1, 1)],
            vec![page(1, 20)],
            vec![page(1, 2)],
            vec![page(1, -1)],
            vec![page(1, 0), page(1, 0)],
            vec![page(1, 0), node(2, 0, 0, Some(".:b.clip"))],
            vec![page(1, 2), node(2, 0, 0, Some(".:A.CLIP"))],
            vec![
                node(1, 2, 0, Some(".:É.clip")),
                node(2, 0, 0, Some(".:é.clip")),
            ],
            vec![node(1, 0, 0, None)],
            vec![node(1, 0, 1, None)],
            vec![node(1, 0, 2, Some(".:folder.clip")), page(2, 0)],
            vec![vec![
                Value::Real(1.0),
                Integer(0),
                Integer(0),
                Value::Text(".:a.clip".into()),
            ]],
        ] {
            let mut nodes = vec![node(20, 0, 1, None)];
            nodes.extend(rest);
            assert!(read(&story(nodes)).is_err());
        }
        assert!(read(&story(vec![node(20, 0, 0, None)])).is_err());
    }

    #[test]
    fn rejects_bad_databases_and_caps_size_before_loading_nodes() {
        assert!(read(b"").is_err());
        assert!(read(&write(&[])).is_err());
        let mut bytes = story(vec![node(20, 0, 1, None), node(1, 0, 0, Some(".:a.clip"))]);
        bytes.pop();
        assert!(read(&bytes).is_err());
        bytes.resize(MAX_BYTES + 1, 0);
        assert!(read(&bytes).unwrap_err().contains("16 MiB"));
        let nodes = vec![node(20, 0, 1, None); MAX_NODES + 1];
        assert!(read(&story(nodes)).unwrap_err().contains("too many rows"));
    }

    #[test]
    #[ignore = "set SUE_CMC_SAMPLE to the original two-page .cmc file"]
    fn sample() {
        let path = std::env::var_os("SUE_CMC_SAMPLE").expect("SUE_CMC_SAMPLE");
        let bytes = std::fs::read(path).unwrap();
        assert_eq!(read(&bytes).unwrap(), ["page0001.clip", "page0002.clip"]);
    }
}

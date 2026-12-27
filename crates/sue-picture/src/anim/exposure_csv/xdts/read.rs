use super::*;
use crate::doc::Edit;
use serde_json::Value;
use sue_core::{Rate, txn::SetProperty};
use sue_model::SequenceEdit;

fn malformed() -> String {
    tr!("xdts-malformed")
}

fn array<'a>(node: &'a Value, key: &str) -> Result<&'a [Value], String> {
    node[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(malformed)
}

fn number(node: &Value, key: &str) -> Result<u32, String> {
    node[key]
        .as_u64()
        .and_then(|n| n.try_into().ok())
        .ok_or_else(malformed)
}

fn header_number(header: &Value, key: &str) -> Result<u32, String> {
    header[key]
        .as_str()
        .filter(|s| (1..=4).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| tr!("xdts-header"))
}

fn parse(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > MAX_BYTES {
        return Err(tr!("xdts-large"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| malformed())?;
    let (first, body) = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .split_once('\n')
        .ok_or_else(malformed)?;
    if first.strip_suffix('\r').unwrap_or(first) != MAGIC {
        return Err(malformed());
    }
    serde_json::from_str(body)
        .map_err(|e| tr!("xdts-json", line = e.line() + 1, column = e.column()))
}

// trackNo indexes the names array, regardless of the order of the records.
fn columns(table: &Value) -> Result<&[Value], String> {
    let mut columns = None;
    for header in array(table, "timeTableHeaders")? {
        let names = array(header, "names")?;
        if !names.iter().all(Value::is_string) {
            return Err(malformed());
        }
        match number(header, "fieldId")? {
            0 if columns.is_none() => columns = Some(names),
            3 | 5 => (),
            _ => return Err(tr!("xdts-fields")),
        }
    }
    columns.ok_or_else(|| tr!("xdts-no-tracks"))
}

#[derive(Default)]
struct Frame<'a> {
    cell: Option<&'a str>,
    tick: Option<TrackLabel>,
    mark: Option<Role>,
}

impl<'a> Frame<'a> {
    fn add(&mut self, data: &'a Value, frame: u32) -> Result<(), String> {
        let invalid = || tr!("xdts-instruction", frame = frame + 1);
        let [value] = array(data, "values")? else {
            return Err(invalid());
        };
        let text = value.as_str().ok_or_else(invalid)?;
        let duplicate = match (number(data, "id")?, text) {
            (0, TICK) => self.tick.replace(TrackLabel::InBetween).is_some(),
            (0, REVERSE) => self.tick.replace(TrackLabel::ReverseSheet).is_some(),
            (0, name) if !name.trim().is_empty() => self.cell.replace(name).is_some(),
            (1, KEY) => self.mark.replace(Role::Key).is_some(),
            (1, BREAKDOWN) => self.mark.replace(Role::Breakdown).is_some(),
            _ => return Err(invalid()),
        };
        if duplicate {
            return Err(invalid());
        }
        Ok(())
    }
}

fn instructions(track: &Value, duration: u32) -> Result<BTreeMap<u32, Frame<'_>>, String> {
    let mut frames = BTreeMap::<u32, Frame<'_>>::new();
    for record in array(track, "frames")? {
        let frame = number(record, "frame")?;
        if frame >= duration {
            return Err(tr!("xdts-duration"));
        }
        for data in array(record, "data")? {
            frames.entry(frame).or_default().add(data, frame)?;
        }
    }
    Ok(frames)
}

fn set_ticks(track: &mut Track, duration: u32, ticks: BTreeMap<u32, &str>) -> Result<(), String> {
    let mut pairs = Vec::new();
    for (frame, name) in local_labels(track)? {
        if frame < duration
            && matches!(
                TrackLabel::from_name(name),
                Some(TrackLabel::InBetween | TrackLabel::ReverseSheet)
            )
        {
            continue;
        }
        if ticks.contains_key(&frame) {
            return Err(tr!("xdts-label-conflict", frame = frame + 1));
        }
        pairs.push((frame, name));
    }
    pairs.extend(ticks);
    pairs.sort_unstable();
    let text = pairs
        .into_iter()
        .map(|(at, kind)| format!("{at}:{kind}"))
        .collect::<Vec<_>>()
        .join(";");
    if text.is_empty() {
        track.properties.remove(editing::TRACK_LABELS);
    } else {
        track.properties.set(editing::TRACK_LABELS, text);
    }
    Ok(())
}

struct Sheet<'a> {
    names: Names<'a>,
    picture: EntityId,
    duration: u32,
    length: u32,
    grow: bool,
    rate: Rate,
    roles: BTreeMap<EntityId, Role>,
}

impl Sheet<'_> {
    fn apply_track(
        &mut self,
        track: &mut Track,
        folder: &str,
        source: &Value,
    ) -> Result<(), String> {
        let mut entries = Vec::new();
        let mut held = None;
        let mut ticks = BTreeMap::new();
        for (at, frame) in instructions(source, self.duration)? {
            if let Some(cell) = frame.cell.filter(|name| *name != HOLD) {
                held = if cell == BLANK {
                    None
                } else {
                    Some(self.names.cel(track, folder, at + 1, cell)?)
                };
                entries.push((at, held));
            }
            if let Some(tick) = frame.tick {
                ticks.insert(at, tick.name());
            }
            if let Some(role) = frame.mark {
                let invalid = || tr!("xdts-mark-conflict", frame = at + 1, folder = folder);
                let id = held.ok_or_else(invalid)?;
                if self.roles.insert(id, role).is_some_and(|old| old != role) {
                    return Err(invalid());
                }
            }
        }
        set_ticks(track, self.duration, ticks)?;

        // A shorter cut may end halfway through a native hold. Restore
        // its old exposure at that boundary and keep subsequent keys.
        let old = anim::keys(track, self.rate);
        if self.duration < self.length {
            let boundary = old.partition_point(|(at, _)| *at < self.duration);
            let outside = anim::cel_at(track, self.rate, self.duration);
            if held != outside && old.get(boundary).is_none_or(|(at, _)| *at != self.duration) {
                entries.push((self.duration, outside));
            }
            entries.extend_from_slice(&old[boundary..]);
        }
        if old != entries || self.grow {
            replace(track, self.rate, self.length, self.picture, entries);
        }
        Ok(())
    }
}

/// Prepare a single undoable import onto existing layers. Only supplied
/// cell tracks and frames within the table's duration are replaced. Grow
/// a shorter timeline, keep the native frame rate and retain drawing roles
/// where the sheet supplies no drawing mark.
///
/// # Errors
/// Reject invalid files, unresolved or locked targets and instructions
/// Sue cannot represent before any changes reach the document.
pub fn import(arena: &Arena, picture: EntityId, bytes: &[u8]) -> Result<Option<Edit>, String> {
    let root = parse(bytes)?;
    if !root["version"].is_i64() && !root["version"].is_u64() {
        return Err(malformed());
    }
    let [table] = array(&root, "timeTables")? else {
        return Err(tr!("xdts-tables"));
    };
    let duration = number(table, "duration")?;
    if !(1..=100_000).contains(&duration) {
        return Err(tr!("xdts-duration"));
    }
    let name = table["name"].as_str().ok_or_else(malformed)?;
    let columns = columns(table)?;
    let sequence = anim::timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let old_length = anim::length(arena, picture);
    let mut sheet = Sheet {
        names: Names::new(arena, picture, sequence),
        picture,
        duration,
        length: old_length.max(duration),
        grow: duration > old_length,
        rate: sequence.rate,
        roles: BTreeMap::new(),
    };
    let mut next = sequence.clone();
    let mut selected = BTreeSet::new();
    let fields = table.get("fields").ok_or_else(|| tr!("xdts-no-tracks"))?;
    for field in fields.as_array().ok_or_else(malformed)? {
        let kind = number(field, "fieldId")?;
        if !matches!(kind, 0 | 3 | 5) {
            return Err(tr!("xdts-fields"));
        }
        for source in array(field, "tracks")? {
            let index = number(source, "trackNo")? as usize;
            if kind != 0 {
                // Empty dialog and camera placeholders are common.
                for frame in array(source, "frames")? {
                    if !array(frame, "data")?.is_empty() {
                        return Err(tr!("xdts-other-fields"));
                    }
                }
                continue;
            }
            let folder = columns
                .get(index)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| tr!("xdts-track"))?;
            let row = sheet.names.folder(folder)?;
            if !selected.insert(row) {
                return Err(tr!("exposure-csv-duplicate-folder", folder = folder));
            }
            let track = &mut next.tracks[row];
            if !editing::range::editable(arena, track) {
                return Err(tr!("exposure-csv-locked", folder = folder));
            }
            sheet.apply_track(track, folder, source)?;
        }
    }
    if selected.is_empty() {
        return Err(tr!("xdts-no-tracks"));
    }

    let title = tr!("exposure-sheet");
    let mut edit = Edit::new(&title);
    let mut changed = false;
    if let Some(change) = SequenceEdit::between(picture, &title, sequence, &next) {
        edit = edit.then(change);
        changed = true;
    }
    for (id, role) in sheet.roles {
        let entity = arena.get_by_id(id).map_err(|_| malformed())?;
        if local_role(entity)? != Some(role) {
            if picture::is_locked(entity)
                || crate::doc::folders_around(arena, id)
                    .into_iter()
                    .any(|parent| arena.get_by_id(parent).is_ok_and(picture::is_locked))
            {
                return Err(tr!("xdts-locked-mark", cel = entity.name()));
            }
            edit = edit.then(SetProperty::new(id, drawing::PROPERTY, role.name()));
            changed = true;
        }
    }
    if sheet.length != old_length {
        edit = edit.then(SetProperty::new(
            picture,
            anim::LENGTH,
            i64::from(sheet.length),
        ));
        changed = true;
    }
    let settings = setup::Settings::of(arena, picture);
    if !name.is_empty() && name != settings.name {
        edit = edit.then(SetProperty::new(picture, setup::NAME, name));
        changed = true;
    }
    if let Some(header) = root.get("header") {
        for (key, property, old) in [
            ("scene", setup::SCENE, settings.scene),
            ("cut", setup::SHOT, settings.shot),
        ] {
            let value = header_number(header, key)?;
            if old != value {
                edit = edit.then(SetProperty::new(picture, property, i64::from(value)));
                changed = true;
            }
        }
    }
    Ok(changed.then_some(edit))
}

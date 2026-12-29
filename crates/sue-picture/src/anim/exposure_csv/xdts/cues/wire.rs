//! Use the same two validated sparse XDTS arrays for native storage and
//! interchange. Store unknown properties separately at their original level
//! so changing a cue updates only that instruction.

use super::*;
use read::{array, malformed, number};
use serde_json::json;
use write::write;

fn extra(node: &Value, keys: [&str; 2]) -> Result<Extra, String> {
    Ok(node
        .as_object()
        .ok_or_else(malformed)?
        .iter()
        .filter(|(key, _)| !keys.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect())
}

fn strings(node: &Value, key: &str, limit: usize) -> Result<Vec<String>, String> {
    let values = array(node, key)?;
    if values.len() > limit {
        return Err(invalid());
    }
    values
        .iter()
        .map(|s| s.as_str().map(String::from).ok_or_else(invalid))
        .collect()
}

fn column(track: &Value, duration: u32, kind: CueKind) -> Result<Column, String> {
    let mut rows = BTreeMap::new();
    for frame in array(track, "frames")? {
        let at = number(frame, "frame")?;
        if at >= duration {
            return Err(tr!("xdts-duration"));
        }
        let mut cell = Cell {
            frame_extra: extra(frame, ["frame", "data"])?,
            ..Default::default()
        };
        match array(frame, "data")? {
            [] => {}
            [item] if number(item, "id")? == 0 && !array(item, "values")?.is_empty() => {
                cell.values = strings(item, "values", kind.limit())?;
                cell.data_extra = extra(item, ["id", "values"])?;
            }
            _ => return Err(tr!("xdts-cue-cell", frame = at + 1)),
        }
        if rows.insert(at, cell).is_some() {
            return Err(invalid());
        }
    }
    let column = Column {
        extra: extra(track, ["trackNo", "frames"])?,
        rows,
    };
    column.check(kind)?;
    Ok(column)
}

// Write just one sparse row at a time, including metadata on empty rows.
fn object(extra: &Extra, mut fields: Value) -> Value {
    if let Some(map) = fields.as_object_mut() {
        map.extend(extra.clone());
    }
    fields
}

fn row(at: u32, cell: &Cell) -> Value {
    let data = if cell.values.is_empty() {
        Vec::new()
    } else {
        vec![object(
            &cell.data_extra,
            json!({"id":0,"values":cell.values}),
        )]
    };
    object(&cell.frame_extra, json!({"frame":at,"data":data}))
}

impl Cues {
    /// Read the active sequence's cue columns. No property means an empty sheet.
    ///
    /// # Errors
    /// A damaged property, unknown encoding or unsupported instruction.
    pub fn of(sequence: &Sequence) -> Result<Self, String> {
        let Some(property) = sequence.properties.get(PROPERTY) else {
            return Ok(Self::default());
        };
        let text = property.as_str().ok_or_else(invalid)?;
        read::check_size(text)?;
        let data: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        if data["v"] != 1 || data.as_object().is_none_or(|map| map.len() != 3) {
            return Err(invalid());
        }
        let fields = array(&data, "fields")?;
        if array(&data, "timeTableHeaders")?
            .iter()
            .chain(fields)
            .any(|item| !matches!(number(item, "fieldId"), Ok(3 | 5)))
        {
            return Err(invalid());
        }
        Self::from_table(&data, fields, anim::MAX_TIMELINE_FRAMES)
    }

    pub(in super::super) fn from_table(
        table: &Value,
        fields: &[Value],
        duration: u32,
    ) -> Result<Self, String> {
        let mut cues = Self::default();
        for header in array(table, "timeTableHeaders")? {
            let lane = match number(header, "fieldId")? {
                0 => continue,
                3 => &mut cues.dialogue,
                5 => &mut cues.camera,
                _ => return Err(tr!("xdts-fields")),
            };
            if lane.header.is_some() {
                return Err(invalid());
            }
            lane.header = Some(extra(header, ["fieldId", "names"])?);
            lane.names = strings(header, "names", MAX_TRACKS)?;
        }
        let mut remaining = MAX_RECORDS;
        for field in fields {
            let kind = match number(field, "fieldId")? {
                0 => continue,
                3 => CueKind::Dialogue,
                5 => CueKind::Camera,
                _ => return Err(tr!("xdts-fields")),
            };
            let lane = cues.lane_mut(kind);
            if lane.field.is_some() {
                return Err(invalid());
            }
            lane.field = Some(extra(field, ["fieldId", "tracks"])?);
            for track in array(field, "tracks")? {
                let index = number(track, "trackNo")? as usize;
                if index >= lane.names.len() || lane.tracks.contains_key(&index) {
                    return Err(invalid());
                }
                remaining = remaining
                    .checked_sub(array(track, "frames")?.len())
                    .ok_or_else(|| tr!("xdts-cue-size"))?;
                lane.tracks.insert(index, column(track, duration, kind)?);
            }
        }
        Ok(cues)
    }

    pub(in super::super) fn write_headers(
        &self,
        out: &mut Vec<u8>,
        mut comma: bool,
    ) -> Result<(), String> {
        for (id, lane) in [(3, &self.dialogue), (5, &self.camera)] {
            if let Some(extra) = &lane.header {
                if comma {
                    out.push(b',');
                }
                write(
                    out,
                    &object(extra, json!({"fieldId":id,"names":lane.names})),
                )?;
                comma = true;
            }
        }
        Ok(())
    }

    pub(in super::super) fn write_fields(
        &self,
        out: &mut Vec<u8>,
        mut comma: bool,
    ) -> Result<(), String> {
        let mut remaining = MAX_RECORDS;
        for (id, lane) in [(3, &self.dialogue), (5, &self.camera)] {
            let Some(extra) = &lane.field else { continue };
            if comma {
                out.push(b',');
            }
            write(out, &object(extra, json!({"fieldId":id})))?;
            out.pop(); // Open the object again to stream the track array.
            out.extend_from_slice(br#","tracks":["#);
            for (i, (&index, column)) in lane.tracks.iter().enumerate() {
                remaining = remaining
                    .checked_sub(column.rows.len())
                    .ok_or_else(|| tr!("xdts-cue-size"))?;
                if i > 0 {
                    out.push(b',');
                }
                write(out, &object(&column.extra, json!({"trackNo":index})))?;
                out.pop();
                out.extend_from_slice(br#","frames":["#);
                for (j, (&frame, cell)) in column.rows.iter().enumerate() {
                    if j > 0 {
                        out.push(b',');
                    }
                    write(out, &row(frame, cell))?;
                }
                out.extend_from_slice(b"]}");
            }
            out.extend_from_slice(b"]}");
            comma = true;
        }
        Ok(())
    }

    pub(in super::super) fn store(&self, sequence: &mut Sequence) -> Result<(), String> {
        if self.dialogue.header.is_none()
            && self.dialogue.field.is_none()
            && self.camera.header.is_none()
            && self.camera.field.is_none()
        {
            return Ok(());
        }
        let mut out = br#"{"v":1,"timeTableHeaders":["#.to_vec();
        self.write_headers(&mut out, false)?;
        out.extend_from_slice(br#"],"fields":["#);
        self.write_fields(&mut out, false)?;
        out.extend_from_slice(b"]}");
        let text = String::from_utf8(out).map_err(|_| invalid())?;
        read::check_size(&text)?;
        sequence.properties.set(PROPERTY, text);
        Ok(())
    }
}

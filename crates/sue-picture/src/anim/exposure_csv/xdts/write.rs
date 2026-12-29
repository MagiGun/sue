use super::*;
use serde_json::{Value, json};
use sue_model::Sequence;

// JSON escaping can expand a single string several times. Bound writes
// while serializing each sparse frame, including strings authored locally.
struct Limited<'a>(&'a mut Vec<u8>);

impl std::io::Write for Limited<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

pub(super) fn write(out: &mut Vec<u8>, value: &Value) -> Result<(), String> {
    serde_json::to_writer(Limited(out), value).map_err(|_| tr!("xdts-large"))
}

fn columns(arena: &Arena, picture: EntityId, sequence: &Sequence) -> Vec<usize> {
    let order: BTreeMap<_, _> = picture::layers(arena, picture)
        .into_iter()
        .enumerate()
        .map(|(i, id)| (id, i))
        .collect();
    let mut columns = anim::folders(sequence);
    // Legacy unlinked tracks follow the layer stack in sequence order.
    columns.sort_by_key(|&i| {
        anim::track_folder(&sequence.tracks[i])
            .and_then(|id| order.get(&id).copied())
            .unwrap_or(usize::MAX)
    });
    columns
}

#[derive(Default)]
struct Frame<'a> {
    cell: Option<&'a str>,
    mark: Option<&'static str>,
    tick: Option<&'static str>,
}

impl Frame<'_> {
    fn record(self, frame: u32) -> Value {
        let mut data = Vec::new();
        for symbol in [self.cell, self.tick].into_iter().flatten() {
            data.push(json!({"id": 0, "values": [symbol]}));
        }
        if let Some(mark) = self.mark {
            data.push(json!({"id": 1, "values": [mark]}));
        }
        json!({"frame": frame, "data": data})
    }
}

struct Sheet<'a> {
    arena: &'a Arena,
    names: Names<'a>,
    duration: u32,
    rate: sue_core::Rate,
    between: BTreeSet<EntityId>,
    completed: usize,
}

impl<'a> Sheet<'a> {
    fn frames(&mut self, track: &Track, folder: &str) -> Result<BTreeMap<u32, Frame<'a>>, String> {
        let mut frames = BTreeMap::<u32, Frame<'a>>::new();
        for clip in track.clips() {
            let at = anim::key_frame(clip, self.rate);
            if at >= self.duration || frames.contains_key(&at) {
                return Err(tr!("exposure-csv-invalid-key"));
            }
            let record = frames.entry(at).or_default();
            if let Some(id) = anim::key_cel(clip) {
                let cel = self
                    .arena
                    .get_by_id(id)
                    .map_err(|_| tr!("exposure-csv-invalid-key"))?;
                let name = cel.name();
                if name.trim().is_empty() {
                    return Err(tr!("exposure-csv-unnamed"));
                }
                if matches!(name, BLANK | HOLD | TICK | REVERSE) {
                    return Err(tr!("xdts-reserved", cel = name));
                }
                if self.names.cel(track, folder, at + 1, name)? != id {
                    return Err(tr!("exposure-csv-invalid-key"));
                }
                record.cell = Some(name);
                record.mark = match local_role(cel)? {
                    Some(Role::Key) => Some(KEY),
                    Some(Role::Breakdown) => Some(BREAKDOWN),
                    Some(Role::Between) => {
                        self.between.insert(id);
                        None
                    }
                    None => None,
                };
            } else if clip.properties.get(editing::WANTED_CEL).is_some() {
                return Err(tr!("xdts-planned", folder = folder, frame = at + 1));
            } else {
                record.cell = Some(BLANK);
            }
        }
        for (at, kind) in local_labels(track)? {
            if at >= self.duration {
                return Err(tr!("xdts-local-label"));
            }
            let symbol = match TrackLabel::from_name(kind) {
                Some(TrackLabel::InBetween) => TICK,
                Some(TrackLabel::ReverseSheet) => REVERSE,
                Some(TrackLabel::InBetweenDone) => {
                    self.completed += 1;
                    continue;
                }
                None => return Err(tr!("xdts-local-label")),
            };
            if frames.entry(at).or_default().tick.replace(symbol).is_some() {
                return Err(tr!("xdts-local-label"));
            }
        }
        Ok(frames)
    }
}

/// Write cell timing and drawing marks in bottom-to-top layer order,
/// followed by dialogue and camera columns in track-number order.
/// The second return value counts distinct in-between drawings and
/// completed ticks whose local marks have no XDTS equivalent. Their
/// exposures still export. The native artwork and marks are untouched.
///
/// # Errors
/// Invalid or ambiguous names, missing drawings, invalid timing or
/// unrepresentable instructions, or a file exceeding the byte limit.
pub fn export_with_report(arena: &Arena, picture: EntityId) -> Result<(Vec<u8>, usize), String> {
    let sequence = anim::timeline(arena, picture)
        .ok_or_else(|| tr!("make-timeline-first-animation-timeline-new"))?;
    let settings = setup::Settings::of(arena, picture);
    if settings.scene > 9999 || settings.shot > 9999 {
        return Err(tr!("xdts-header"));
    }
    let columns = columns(arena, picture, sequence);
    let cues = Cues::of(sequence)?;
    cues.check_length(anim::length(arena, picture))?;
    let drawings = !columns.is_empty();
    if !drawings && !cues.has_columns() {
        return Err(tr!("exposure-csv-no-folders"));
    }
    let mut sheet = Sheet {
        arena,
        names: Names::new(arena, picture, sequence),
        duration: anim::length(arena, picture),
        rate: sequence.rate,
        between: BTreeSet::new(),
        completed: 0,
    };

    let mut out = MAGIC.as_bytes().to_vec();
    out.extend_from_slice(b"\r\n{\"version\":5,\"header\":");
    write(
        &mut out,
        &json!({"cut": settings.shot.to_string(), "scene": settings.scene.to_string()}),
    )?;
    out.extend_from_slice(br#","timeTables":[{"duration":"#);
    write(&mut out, &json!(sheet.duration))?;
    out.extend_from_slice(br#","name":"#);
    write(&mut out, &json!(settings.name))?;
    out.extend_from_slice(br#","timeTableHeaders":["#);
    if drawings {
        out.extend_from_slice(br#"{"fieldId":0,"names":["#);
    }
    for (i, &index) in columns.iter().enumerate() {
        let name = anim::track_name(arena, &sequence.tracks[index]);
        if name.trim().is_empty() {
            return Err(tr!("exposure-csv-unnamed"));
        }
        sheet.names.folder(&name)?;
        if i > 0 {
            out.push(b',');
        }
        write(&mut out, &Value::String(name))?;
    }
    if drawings {
        out.extend_from_slice(b"]}");
    }
    cues.write_headers(&mut out, drawings)?;
    out.extend_from_slice(br#"],"fields":["#);
    if drawings {
        out.extend_from_slice(br#"{"fieldId":0,"tracks":["#);
    }
    for (i, &index) in columns.iter().enumerate() {
        let track = &sequence.tracks[index];
        let folder = anim::track_name(arena, track);
        if i > 0 {
            out.push(b',');
        }
        out.extend_from_slice(br#"{"trackNo":"#);
        write(&mut out, &json!(i))?;
        out.extend_from_slice(br#","frames":["#);
        for (j, (frame, record)) in sheet.frames(track, &folder)?.into_iter().enumerate() {
            if j > 0 {
                out.push(b',');
            }
            write(&mut out, &record.record(frame))?;
        }
        out.extend_from_slice(b"]}");
    }
    if drawings {
        out.extend_from_slice(b"]}");
    }
    cues.write_fields(&mut out, drawings)?;
    out.extend_from_slice(b"]}]}\r\n");
    read::check_size(std::str::from_utf8(&out).map_err(|_| read::malformed())?)?;
    Ok((out, sheet.between.len() + sheet.completed))
}

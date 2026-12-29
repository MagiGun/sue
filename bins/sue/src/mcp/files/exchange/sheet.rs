//! Check the same sheet the artist would open. Reading the table list does
//! not validate its instructions. Only a selected, validated table can edit.
use super::super::super::sheet::summary;
use super::*;
use anim::{
    SheetFormat,
    xdts::{self, CueKind, Cues},
};
use std::collections::BTreeSet;
use std::io::Read;
use sue_core::{Arena, EntityId};
use sue_model::{Sequence, picture};

const PAGE: usize = 16;

fn validate(a: &Json, format: SheetFormat, import: bool, preview: bool) -> Result<(), String> {
    for key in a.as_object().ok_or("Supply sheet arguments.")?.keys() {
        let allowed = match key.as_str() {
            "action" | "name" | "preview" => true,
            "table" => import && format == SheetFormat::Xdts,
            "table_offset" => {
                import && format == SheetFormat::Xdts && preview && a.get("table").is_none()
            }
            "if_source" => import,
            "allow_omissions" => !import && !preview,
            _ => false,
        };
        if !allowed {
            return Err(format!("Unexpected {key} for this sheet operation."));
        }
    }
    Ok(())
}

fn number(a: &Json, key: &str) -> Result<usize, String> {
    a[key]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .ok_or_else(|| format!("Use an integer {key} from zero."))
}

fn choose(
    bytes: &[u8],
    a: &Json,
    preview: bool,
    reply: &mut Json,
) -> Result<Option<usize>, String> {
    let tables = xdts::tables(bytes)?;
    let count = tables.len();
    if count == 0 {
        return Err("This XDTS file has no tables.".into());
    }
    reply["table_count"] = count.into();
    let info = |(index, t): (usize, &xdts::TableInfo)| {
        json!({
            "table":index,"duration":t.duration,"name":&t.name[..t.name.floor_char_boundary(512)],
            "name_truncated":t.name.len()>512
        })
    };
    if a.get("table").is_none() && count > 1 {
        if !preview {
            return Err(format!(
                "This XDTS file has {count} tables. Preview the list and supply a zero-based table index."
            ));
        }
        let offset = if a.get("table_offset").is_some() {
            number(a, "table_offset")?
        } else {
            0
        };
        let next = offset.saturating_add(PAGE);
        reply["selection_required"] = true.into();
        reply["tables"] = Json::Array(
            tables
                .iter()
                .enumerate()
                .skip(offset)
                .take(PAGE)
                .map(info)
                .collect(),
        );
        reply["next_offset"] = json!((next < count).then_some(next));
        return Ok(None);
    }
    let index = if a.get("table").is_some() {
        number(a, "table")?
    } else {
        0
    };
    let table = tables
        .get(index)
        .ok_or("Choose a table number from the XDTS preview.")?;
    reply["selected"] = info((index, table));
    reply["selection_required"] = false.into();
    reply["other_tables"] = (count - 1).into();
    if count > 1 {
        let warning = "Only the selected table is imported. XDTS export writes one active timeline. Keep the original file.";
        reply["warning"] = warning.into();
    }
    Ok(Some(index))
}

// CSV carries drawing timing alone. Count each exposed drawing's role
// once, plus the individual marks on the drawing tracks.
fn csv_marks(arena: &Arena, seq: &Sequence) -> Result<usize, String> {
    let mut marked = BTreeSet::new();
    let mut ticks = 0;
    for index in anim::folders(seq) {
        let track = &seq.tracks[index];
        // Include labels newer than this reader, as XDTS does.
        if let Some(labels) = track.properties.get(anim::editing::TRACK_LABELS) {
            let raw = labels.as_str().ok_or("The track labels are malformed.")?;
            ticks += raw.split(';').filter(|pair| !pair.is_empty()).count();
        }
        for (_, cel) in anim::keys(track, seq.rate) {
            if let Some(id) = cel
                && arena
                    .get_by_id(id)
                    .is_ok_and(|e| e.property(anim::cels::drawing::PROPERTY).is_some())
            {
                marked.insert(id);
            }
        }
    }
    Ok(marked.len() + ticks)
}

impl Session {
    fn read_sheet(&self, name: &str, limit: usize) -> Result<Vec<u8>, String> {
        let too_large = || format!("Use a UTF-8 exposure sheet up to {limit} bytes.");
        if self.input_path(name)?.1 > limit as u64 {
            return Err(too_large());
        }
        let target = self.input_copy(name)?;
        let mut bytes = Vec::new();
        let read = std::fs::File::open(&target)
            .and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes));
        let _ = std::fs::remove_file(&target);
        read.map_err(err)?;
        if bytes.len() > limit {
            return Err(too_large());
        }
        Ok(bytes)
    }

    fn export_sheet(
        &self,
        pic: EntityId,
        format: SheetFormat,
        name: &str,
        a: &Json,
        preview: bool,
    ) -> Answer {
        let arena = &self.runtime.engine.world.arena;
        let seq =
            anim::timeline(arena, pic).ok_or("Create a timeline before exporting a sheet.")?;
        let cues = Cues::of(seq)?;
        let fields = summary(&cues);
        let mut columns = 0;
        let mut omitted_fields = false;
        if format == SheetFormat::Csv {
            for kind in [CueKind::Dialogue, CueKind::Camera] {
                columns += cues.names(kind).len();
                let [header, field, ..] = cues.extension_counts(kind, 0, 0);
                omitted_fields |= header.is_some() || field.is_some();
            }
        }
        drop(cues);
        let (bytes, omitted) = format.encode(arena, pic)?;
        let marks = if format == SheetFormat::Csv {
            csv_marks(arena, seq)?
        } else {
            omitted
        };
        let lossy = marks != 0 || omitted_fields;
        let mut warnings = Vec::new();
        if omitted_fields {
            warnings.push(format!("CSV omits dialogue and camera data, including {columns} reserved columns. Export XDTS to keep them."));
        }
        if marks != 0 {
            warnings.push(format!(
                "This format omits {marks} drawing marks. The native sheet keeps them."
            ));
        }
        if lossy && !preview && a["allow_omissions"] != true {
            return Err(format!(
                "{} Preview, then send allow_omissions true to publish this copy.",
                warnings.join(" ")
            ));
        }
        let mut reply = if preview {
            json!({"file":name,"preview":true,"bytes":bytes.len()})
        } else {
            self.publish(name, |out| out.write_all(&bytes))?
        };
        reply["frames"] = anim::length(arena, pic).into();
        reply["rate"] = json!(rates::pair(seq.rate));
        reply["fields"] = fields;
        reply["omitted_marks"] = marks.into();
        reply["omitted_cue_columns"] = columns.into();
        reply["has_omissions"] = lossy.into();
        reply["warnings"] = json!(warnings);
        Ok(reply)
    }

    pub(in super::super) fn exchange_sheet(
        &mut self,
        args: &Json,
        name: &str,
        import: bool,
    ) -> Answer {
        let pic = self.active_picture()?;
        let format = SheetFormat::of(std::path::Path::new(name))?;
        let preview = args["preview"] == true;
        validate(args, format, import, preview)?;
        if !import {
            return self.export_sheet(pic, format, name, args, preview);
        }
        let arena = &self.runtime.engine.world.arena;
        if picture::is_locked(arena.get_by_id(pic).map_err(err)?) {
            return Err("The picture is locked.".into());
        }
        let bytes = self.read_sheet(name, format.limit())?;
        // A workspace file can change even while the document revision
        // stays fixed. This stamp checks for accidental input changes.
        let stamp = format!("{}-{:08x}", bytes.len(), sue_core::codec::crc32(&bytes));
        if args
            .get("if_source")
            .is_some_and(|value| value.as_str() != Some(stamp.as_str()))
        {
            return Err("The sheet file changed. Preview it again before importing.".into());
        }
        let mut reply = json!({"file":name,"preview":preview,"source_stamp":stamp,
            "frames":anim::length(arena,pic)});
        let next = match format {
            SheetFormat::Csv => format.decode(arena, pic, &bytes)?,
            SheetFormat::Xdts => {
                let Some(index) = choose(&bytes, args, preview, &mut reply)? else {
                    return Ok(reply);
                };
                xdts::import_table(arena, pic, &bytes, index)?
            }
        };
        reply["would_change"] = next.is_some().into();
        if !preview && let Some(edit) = next {
            self.context(|cx| cx.apply(ArenaEdit(edit))).map_err(err)?;
            self.frames(3);
        }
        reply["frames"] = anim::length(&self.runtime.engine.world.arena, pic).into();
        Ok(reply)
    }
}

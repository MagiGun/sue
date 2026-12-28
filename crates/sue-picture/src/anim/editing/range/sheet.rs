//! Exposure-only edits on the timeline's selection and clipboard. A
//! sheet never pastes motion keys. Repeat uses the ordinary timeline
//! operation so later keys on those tracks move with the inserted time.

use super::*;

#[cfg(test)]
mod tests;

/// One command on a rectangle of the exposure sheet.
#[derive(Debug)]
pub enum Command {
    /// Show the first exposure down to the bottom of each column.
    FillDown,
    /// A blank exposure.
    Blank,
    /// Continue the preceding exposure, removing the selected keys.
    Hold,
    /// Assign one drawing by its stable identity.
    Assign(EntityId),
    /// Assign a drawing or plan a cel that has not been made yet.
    Name(String),
    /// Paste linked exposures at the first picked frame.
    Paste,
    /// Insert additional linked copies after the selection.
    Repeat(Cycle),
    /// Space successive exposure starts this many frames apart.
    Step(u32),
}

/// The timeline clipboard can also contain camera rows and motion alone.
#[must_use]
pub fn can_paste(frames: &Frames) -> bool {
    !frames.is_empty() && frames.rows.iter().all(|row| row.target.kind == Kind::Cels)
}

/// Copy only the exposed drawing references, including leading holds,
/// blanks and requested names. Read-only columns can still be copied.
pub fn copy(arena: &Arena, picture: EntityId, selection: &Selection) -> Result<Frames, String> {
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    validate(sequence, length(arena, picture), selection)?;
    let mut rows = Vec::with_capacity(selection.tracks.len());
    for &i in &selection.tracks {
        let track = &sequence.tracks[i];
        let Some(target) = target(track).filter(|t| t.kind == Kind::Cels) else {
            return Err(tr!("timeline-incompatible-rows"));
        };
        rows.push(Row {
            target,
            runs: runs(track, selection, sequence.rate, picture),
            keys: Vec::new(),
        });
    }
    Ok(Frames {
        span: selection.span(),
        rate: Some(sequence.rate),
        rows,
    })
}

fn check_drawing(
    arena: &Arena,
    picture: EntityId,
    sequence: &Sequence,
    track: usize,
    cel: EntityId,
) -> Result<(), String> {
    if picture::picture_of(arena, cel) != Some(picture)
        || !anim::may_show(arena, sequence, track, cel)
    {
        return Err(tr!("timeline-incompatible-rows"));
    }
    if !arena
        .get_by_id(cel)
        .is_ok_and(|drawing| !picture::is_locked(drawing))
    {
        return Err(tr!("timeline-locked-rows"));
    }
    Ok(())
}

fn named(
    arena: &Arena,
    picture: EntityId,
    track: &Track,
    name: &str,
    frame: u32,
    rate: Rate,
) -> Result<Clip, String> {
    let literal = name.strip_prefix('\'').unwrap_or(name);
    if literal.is_empty() || literal.chars().any(char::is_control) {
        return Err(tr!("sheet-enter-name"));
    }
    let folder = anim::track_folder(track);
    let drawings = folder.map_or_else(
        || picture::layers(arena, picture),
        |id| anim::cels(arena, picture, id),
    );
    let mut matches = drawings.into_iter().filter(|&id| {
        arena
            .get_by_id(id)
            .is_ok_and(|entity| entity.name() == literal)
    });
    let first = matches.next();
    if matches.next().is_some() {
        return Err(tr!("sheet-ambiguous-name", name = literal));
    }
    let mut clip = key_clip(first, frame, picture, rate);
    if first.is_none() {
        if folder.is_none() {
            return Err(tr!("sheet-missing-name", name = literal));
        }
        clip.properties
            .set(crate::anim::editing::WANTED_CEL, literal);
    }
    Ok(clip)
}

// Removing keys can expose a long earlier hold. Restore the old exposure
// at the far edge only when a key was actually removed.
fn continue_hold(
    track: &mut Track,
    range: std::ops::Range<u32>,
    rate: Rate,
    length: u32,
    picture: EntityId,
) {
    let after = holds(track, range.end, rate, picture);
    let before = track.clips().len();
    track
        .clips_mut()
        .retain(|c| !range.contains(&anim::key_frame(c, rate)));
    if track.clips().len() == before {
        return;
    }
    if range.end < length && anim::key_frame(&after, rate) != range.end {
        place(track, after, range.end, rate, picture);
    }
    durations(track, rate, length);
}

// Keep the same cut across all picked columns. A column with fewer
// exposures holds its final drawing until the common end of the block.
fn space(
    track: &mut Track,
    selection: &Selection,
    result: &Selection,
    step: u32,
    rate: Rate,
    length: u32,
    picture: EntityId,
) {
    let source = runs(track, selection, rate, picture);
    if selection.end == result.end
        && source
            .iter()
            .enumerate()
            .all(|(i, (at, _))| *at == i as u32 * step)
    {
        return;
    }
    track.clips_mut().retain(|clip| {
        let at = anim::key_frame(clip, rate);
        at < selection.start || at >= selection.end
    });
    for clip in track.clips_mut() {
        let at = anim::key_frame(clip, rate);
        if at >= selection.end {
            clip.start = Time::from_frames(i64::from(at - selection.end + result.end), rate);
        }
    }
    // The last exposure remains the last exposure. A pre-existing hold
    // continues naturally, without introducing another timing key.
    for (i, (_, clip)) in source.into_iter().enumerate() {
        place(track, clip, result.start + i as u32 * step, rate, picture);
    }
    durations(track, rate, length);
}

/// Prepare one reversible operation and the resulting selected rectangle.
/// A single cell is an assignment until the next key. A block is bounded
/// by its selection, including on the far side of a pre-existing hold.
pub fn change(
    arena: &Arena,
    picture: EntityId,
    selection: &Selection,
    command: Command,
    clipboard: &Frames,
) -> Result<(Option<Edit>, Selection), String> {
    let sequence = timeline(arena, picture).ok_or_else(|| tr!("timeline-select-frames"))?;
    let length = length(arena, picture);
    validate(sequence, length, selection)?;
    let command = match command {
        Command::Name(s) if s.trim() == "x" => Command::Blank,
        Command::Name(s) if s.trim() == "|" => Command::Hold,
        other => other,
    };
    let paste = matches!(command, Command::Paste).then_some(clipboard);
    if paste.is_some_and(|f| !can_paste(f)) {
        return Err(tr!("timeline-incompatible-rows"));
    }
    let indices = destinations(sequence, selection, paste)?;
    // A disjoint horizontal selection must never silently include the
    // columns between its sources when displayed as a rectangle.
    if !anim::folders(sequence)
        .windows(indices.len())
        .any(|block| block == indices)
        || (indices.len() != 1 && matches!(command, Command::Name(_) | Command::Assign(_)))
    {
        return Err(tr!("timeline-incompatible-rows"));
    }
    check_targets(arena, sequence, &indices, paste)?;
    if arena.get_by_id(picture).is_ok_and(picture::is_locked) {
        return Err(tr!("timeline-locked-rows"));
    }
    let rate = sequence.rate;
    let mut result = Selection {
        tracks: indices,
        ..selection.clone()
    };
    let mut new_length = length;
    match command {
        Command::Paste => {
            result.end = result.start.saturating_add(clipboard.span);
            new_length = length.max(result.end);
        }
        Command::Step(step) => {
            if step == 0 {
                return Err(tr!("timeline-select-frames"));
            }
            let count = result
                .tracks
                .iter()
                .map(|&i| {
                    let keys = anim::visible_keys(
                        &sequence.tracks[i],
                        rate,
                        selection.start..selection.end,
                    );
                    1 + keys
                        .filter(|&(frame, _, _)| frame > selection.start)
                        .count() as u32
                })
                .max()
                .unwrap_or(1);
            result.end = result.start.saturating_add(count.saturating_mul(step));
            new_length = length.saturating_add(result.end.saturating_sub(selection.end));
        }
        _ => {}
    }
    if new_length > 100_000 {
        return Err(tr!("timeline-too-long"));
    }

    let shift = matches!(command, Command::Repeat(_))
        || matches!(command, Command::Step(_)) && selection.end != result.end;
    // Include the incoming hold and every later drawing an insertion or
    // retime would move. Validate all columns before building any edit.
    for (row, &i) in result.tracks.iter().enumerate() {
        let track = &sequence.tracks[i];
        if let Some(folder) = anim::track_folder(track) {
            if picture::picture_of(arena, folder) != Some(picture)
                || !anim::is_animation_folder(arena, folder)
            {
                return Err(tr!("timeline-incompatible-rows"));
            }
            if let Some(camera) = crate::three::world::owner(arena, folder) {
                crate::three::world::cels::check_folder(arena, picture, camera, folder)?;
            }
        }
        let end = if shift { length } else { result.end };
        if matches!(command, Command::Hold)
            && result.start > 0
            && let Some(cel) = anim::cel_at(track, rate, result.start - 1)
        {
            check_drawing(arena, picture, sequence, i, cel)?;
        }
        for (_, cel, _) in anim::visible_keys(track, rate, result.start..end) {
            if let Some(cel) = cel {
                check_drawing(arena, picture, sequence, i, cel)?;
            }
        }
        if let Some(frames) = paste {
            for (_, clip) in &frames.rows[row].runs {
                if let Some(cel) = anim::key_cel(clip) {
                    check_drawing(arena, picture, sequence, i, cel)?;
                }
            }
        }
    }
    if let Command::Repeat(cycle) = command {
        if cycle.copies == 0 {
            return Ok((None, result));
        }
        let edit = super::change(arena, picture, selection, Operation::Repeat(cycle))?;
        result.start = selection.end;
        result.end = result.start.saturating_add(cycle.extra(selection.span()));
        return Ok((edit, result));
    }

    let mut out = sequence.clone();
    extend_ancestors(arena, &mut out, &result.tracks, length, new_length)?;
    for (row, &i) in result.tracks.iter().enumerate() {
        let track = &mut out.tracks[i];
        let start = selection.start;
        let end = if selection.span() == 1 && selection.tracks.len() == 1 && paste.is_none() {
            let next = track
                .clips()
                .partition_point(|clip| anim::key_frame(clip, rate) <= start);
            track
                .clips()
                .get(next)
                .map_or(length, |clip| anim::key_frame(clip, rate))
        } else {
            result.end
        };
        match &command {
            Command::Step(step) => {
                space(track, selection, &result, *step, rate, new_length, picture)
            }
            Command::FillDown if selection.span() <= 1 => {}
            Command::FillDown => continue_hold(track, start + 1..end, rate, length, picture),
            Command::Hold => continue_hold(track, start..end, rate, length, picture),
            Command::Paste => overlay(
                track,
                start..end,
                &clipboard.rows[row].runs,
                rate,
                new_length,
                picture,
            ),
            Command::Repeat(_) => unreachable!(),
            _ => {
                let clip = match &command {
                    Command::Name(name) => named(arena, picture, track, name.trim(), start, rate)?,
                    Command::Assign(id) => key_clip(Some(*id), start, picture, rate),
                    _ => key_clip(None, start, picture, rate),
                };
                if let Some(cel) = anim::key_cel(&clip) {
                    check_drawing(arena, picture, sequence, i, cel)?;
                }
                overlay(track, start..end, &[(0, clip)], rate, length, picture);
            }
        }
    }
    let label = tr!("exposure-sheet");
    let mut edit = Edit::new(&label);
    if let Some(changed) = SequenceEdit::between(picture, &label, sequence, &out) {
        edit = edit.then(changed);
    }
    if new_length != length {
        edit = edit.then(SetProperty::new(picture, LENGTH, i64::from(new_length)));
    }
    Ok(((!edit.is_empty()).then_some(edit), result))
}

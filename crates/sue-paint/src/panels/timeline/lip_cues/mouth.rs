//! Mouth exposures are ordinary cel keys. A preview remembers its input
//! track so approving a replacement never approves a different drawing.

use super::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Notes,
    Loudness,
    Timings,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mouth {
    pub mode: Mode,
    pub sound_open: bool,
    pub closed: Option<EntityId>,
    pub half: Option<EntityId>,
    pub open: Option<EntityId>,
    pub lead: i32,
    pub hold: u32,
    pub text: String,
    pub symbols: BTreeMap<String, Option<EntityId>>,
    pub replace: bool,
    preview: Option<Arc<(Track, Plan)>>,
}

impl Default for Mouth {
    fn default() -> Self {
        Self {
            mode: Mode::Notes,
            sound_open: false,
            closed: None,
            half: None,
            open: None,
            lead: 0,
            hold: 1,
            text: String::new(),
            symbols: BTreeMap::new(),
            replace: false,
            preview: None,
        }
    }
}

/// The pasted sheet names the first frame of each sound, numbered from
/// one at the trimmed clip's start. A missing first row leaves the lead-in
/// untouched. Reject a bad row instead of quietly pasting a partial take.
pub(super) fn timings(text: &str) -> Result<Vec<(u32, &str)>, String> {
    if text.len() > 256 * 1024 {
        return Err(tr!("lip-sheet-limit"));
    }
    let mut rows = Vec::new();
    let mut symbols = BTreeSet::new();
    let mut previous = 0;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let error = || tr!("lip-sheet-row", line = i + 1);
        let mut parts = line.split_whitespace();
        let frame = parts
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|&frame| frame > previous)
            .ok_or_else(error)?;
        let symbol = parts.next().ok_or_else(error)?;
        if parts.next().is_some() || symbol.len() > 32 || symbol.chars().any(char::is_control) {
            return Err(error());
        }
        symbols.insert(symbol);
        if symbols.len() > 32 || rows.len() == FRAME_LIMIT {
            return Err(tr!("lip-sheet-limit"));
        }
        rows.push((frame - 1, symbol));
        previous = frame;
    }
    if rows.is_empty() {
        return Err(tr!("lip-sheet-empty"));
    }
    Ok(rows)
}

#[derive(Debug, PartialEq)]
pub(super) struct Plan {
    source: (u64, Rate, u32),
    pub keys: Vec<(u32, EntityId)>,
    pub end: u32,
    pub conflicts: usize,
}

impl LipCues {
    pub(super) fn drawings(
        &self,
        arena: &Arena,
        picture: EntityId,
        sequence: &Sequence,
        clip: &Clip,
        key: (u64, Rate, u32),
    ) -> Result<(usize, Plan), String> {
        let (index, track, peaks, gain) = self.inputs(arena, sequence, clip, key)?;
        let folder = anim::track_folder(track)
            .filter(|id| editing::range::layer_editable(arena, *id))
            .ok_or_else(|| tr!("lip-changed"))?;
        let cels = anim::cels(arena, picture, folder);
        if cels.is_empty() {
            return Err(tr!("lip-no-drawings"));
        }
        let keys = self
            .mouth
            .cues(peaks, &cels, gain, AudioClipForm::factor(self.threshold))?;
        let plan = self.mouth.place(peaks, track, keys)?;
        // Preview and Apply both pass here. A lock can change without
        // changing the track we reviewed. Include the incoming hold and
        // every drawing the replacement would displace, once per cel.
        let outgoing = anim::visible_keys(track, sequence.rate, plan.keys[0].0..plan.end)
            .filter_map(|(_, cel, _)| cel);
        let mut checked = HashSet::new();
        for cel in plan.keys.iter().map(|&(_, cel)| cel).chain(outgoing) {
            if !checked.insert(cel) {
                continue;
            }
            if anim::cel_folder(arena, cel) != Some(folder)
                || sue_model::picture::picture_of(arena, cel) != Some(picture)
            {
                return Err(tr!("lip-changed"));
            }
            if !editing::range::layer_editable(arena, cel) {
                return Err(tr!("timeline-locked-rows"));
            }
        }
        Ok((index, plan))
    }
}

impl Mouth {
    fn cues(
        &self,
        peaks: &Peaks,
        cels: &[EntityId],
        gain: f32,
        threshold: f32,
    ) -> Result<Vec<(u32, EntityId)>, String> {
        let pick = |id: Option<EntityId>| {
            id.filter(|id| cels.contains(id))
                .ok_or_else(|| tr!("lip-pick-drawings"))
        };
        if self.mode == Mode::Timings {
            let rows = timings(&self.text)?;
            let mut choices = BTreeMap::new();
            let mut keys = Vec::with_capacity(rows.len());
            for (at, symbol) in rows {
                if at as usize >= peaks.values.len() {
                    return Err(tr!(
                        "lip-sheet-outside",
                        frame = at + 1,
                        last = peaks.values.len()
                    ));
                }
                let cel = match choices.get(symbol) {
                    Some(&cel) => cel,
                    None => {
                        let cel = pick(self.symbols.get(symbol).copied().flatten())?;
                        choices.insert(symbol, cel);
                        cel
                    }
                };
                keys.push((at, cel));
            }
            return Ok(keys);
        }

        let (closed, open) = (pick(self.closed)?, pick(self.open)?);
        let half = self.half.map(|id| pick(Some(id))).transpose()?;
        if closed == open || half == Some(closed) || half == Some(open) {
            return Err(tr!("lip-distinct"));
        }
        let mut keys = Vec::new();
        let mut state = closed;
        let mut next = 0;
        for (i, &peak) in peaks.values.iter().enumerate() {
            // With two cels use the same 6 dB hysteresis as the labels.
            // With three, leave a band between half and full on the way down.
            let level = peak * gain;
            let release = if half.is_some() {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                0.5
            };
            state = if level >= threshold * if state == open { release } else { 1.0 } {
                open
            } else if let Some(mid) = half
                && level >= threshold * if state == closed { 0.5 } else { 0.25 }
            {
                mid
            } else {
                closed
            };
            let frame = i as u32;
            if frame >= next && keys.last().is_none_or(|&(_, cel)| cel != state) {
                keys.push((frame, state));
                next = frame.saturating_add(self.hold.max(1));
            }
        }
        Ok(keys)
    }

    fn place(
        &self,
        peaks: &Peaks,
        track: &Track,
        cues: Vec<(u32, EntityId)>,
    ) -> Result<Plan, String> {
        let (_, rate, length) = peaks.key;
        let shift = |offset| {
            (i64::from(peaks.first) + i64::from(offset) - i64::from(self.lead))
                .clamp(0, i64::from(length)) as u32
        };
        let end = shift(peaks.values.len() as u32);
        let mut keys = Vec::with_capacity(cues.len());
        for (offset, cel) in cues {
            let frame = shift(offset);
            if frame >= end {
                break;
            }
            // Several early changes may precede frame one. Keep the one
            // still showing there. Adjacent aliases can use a single key.
            if let Some((last, shown)) = keys.last_mut() {
                if *last == frame {
                    *shown = cel;
                    continue;
                }
                if *shown == cel {
                    continue;
                }
            }
            keys.push((frame, cel));
        }
        let &(start, _) = keys.first().ok_or_else(|| tr!("lip-shift-outside"))?;
        // A key at the left edge supersedes an earlier hold. Protect even
        // an explicit blank key, and names waiting for a drawing to exist.
        let conflicts = anim::visible_keys(track, rate, start..end)
            .filter(|(frame, cel, wanted)| *frame >= start || cel.is_some() || wanted.is_some())
            .count();
        Ok(Plan {
            source: peaks.key,
            keys,
            end,
            conflicts,
        })
    }

    pub fn forget(&mut self) {
        self.preview = None;
        self.replace = false;
    }

    pub fn reviewed(&self) -> Option<&Plan> {
        self.preview.as_ref().map(|pair| &pair.1)
    }

    fn matches(&self, track: &Track, plan: &Plan) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|pair| &pair.0 == track && &pair.1 == plan)
    }

    pub fn review(&mut self, track: &Track, plan: Plan) {
        if !self.matches(track, &plan) {
            self.replace = false;
            self.preview = Some(Arc::new((track.clone(), plan)));
        }
    }

    pub fn commit(&self, track: &mut Track, picture: EntityId, plan: Plan) -> Result<(), String> {
        if !self.matches(track, &plan) || (plan.conflicts > 0 && !self.replace) {
            return Err(tr!("lip-review-again"));
        }
        let (_, rate, length) = plan.source;
        if !editing::replace_cels(track, rate, length, &plan.keys, plan.end, picture) {
            return Err(tr!("lip-changed"));
        }
        Ok(())
    }
}

impl Plan {
    pub fn summary(&self) -> String {
        tr!(
            "lip-drawing-preview",
            count = self.keys.len(),
            start = self.keys[0].0 + 1,
            end = self.end
        )
    }
}

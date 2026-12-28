//! Bounds and permission checks shared by the preview, dialog and MCP.
//! Saving instructions never generates a mask or requires a tracker.
use super::{MAX_DRAWINGS, Pins, ink_for_cel, settings};
use crate::{anim, doc};
use std::collections::{HashMap, HashSet};
use sue_core::{Arena, CHILD, EntityId, Rate, txn::SetProperty};
use sue_model::Track;

/// Combined cost of cropped masks and both copies of their scanlines.
pub const REVIEW_BYTES: usize = if cfg!(target_pointer_width = "32") {
    64 << 20
} else {
    192 << 20
};

/// Zero-based limiting exposure for clients, plus localized dialog copy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReviewError {
    Rejected(String),
    Drawings(u32),
    Masks(u32),
    Ink(u32),
}

impl ReviewError {
    /// One-based frames in Paint follow the range controls.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Self::Rejected(reason) => reason.clone(),
            Self::Drawings(frame) => tr!(
                "color-pins-drawing-limit",
                count = MAX_DRAWINGS,
                frame = *frame + 1
            ),
            Self::Masks(frame) => tr!(
                "color-pins-mask-limit",
                mib = REVIEW_BYTES >> 20,
                frame = *frame + 1
            ),
            Self::Ink(frame) => tr!("color-pins-ink-limit", frame = *frame + 1),
        }
    }
}

impl From<String> for ReviewError {
    fn from(s: String) -> Self {
        Self::Rejected(s)
    }
}

/// Marks live on the folder shared between takes. Honor every timeline
/// using that folder, even if a different take is active when saving.
#[must_use]
pub fn editable(arena: &Arena, page: EntityId, layer: EntityId) -> bool {
    if !anim::editing::range::layer_editable(arena, layer) {
        return false;
    }
    let mut path = vec![layer];
    path.extend(doc::folders_around(arena, layer));
    for (i, &id) in path.iter().enumerate() {
        if arena.relations().sources(id, CHILD) != [page]
            || (i > 0 && !doc::is_folder(arena, id))
            || arena.relations().sources(id, doc::MEMBER).as_slice()
                != path.get(i + 1).copied().as_slice()
        {
            return false;
        }
    }
    for aside in arena.relations().targets(page, anim::setup::OTHER_TIMELINE) {
        let Some(seq) = anim::timeline(arena, aside) else {
            return false;
        };
        if seq.tracks.iter().filter(|row| row.locked).any(|row| {
            anim::track_folder(row)
                .or_else(|| anim::setup::track_layer(row))
                .is_some_and(|id| path.contains(&id))
        }) {
            return false;
        }
    }
    true
}

pub(super) fn editable_track(
    arena: &Arena,
    page: EntityId,
    folder: EntityId,
) -> Result<(&Track, Rate), String> {
    let seq = anim::timeline(arena, page).ok_or_else(|| tr!("color-pins-folder"))?;
    let index = anim::track_of(seq, folder).ok_or_else(|| tr!("color-pins-folder"))?;
    let track = &seq.tracks[index];
    if !anim::is_animation_folder(arena, folder) {
        return Err(tr!("color-pins-folder"));
    }
    if track.locked || !editable(arena, page, folder) {
        return Err(tr!("color-pins-locked"));
    }
    Ok((track, seq.rate))
}

fn cel_for_mark(arena: &Arena, folder: EntityId, ink: EntityId) -> Option<EntityId> {
    let mut cel = ink;
    for parent in doc::folders_around(arena, ink) {
        if parent == folder {
            return (ink_for_cel(arena, cel) == Some(ink)).then_some(cel);
        }
        if anim::is_animation_folder(arena, parent) {
            return None;
        }
        cel = parent;
    }
    None
}

// Keep previously saved, dormant anchors when narrowing a range. Check
// every new or moved anchor, even those outside the current review.
fn changed_anchors(
    arena: &Arena,
    page: EntityId,
    folder: EntityId,
    track: &Track,
    pins: &Pins,
    old: &Pins,
) -> Result<(), String> {
    let mut exposed = HashSet::new();
    let mut checked = HashSet::new();
    let invalid = || tr!("color-pins-invalid");
    for pin in &pins.pins {
        let before = old.get(pin.id);
        if before.is_some_and(|p| p.marks == pin.marks) {
            continue;
        }
        let saved = before
            .into_iter()
            .flat_map(|p| &p.marks)
            .map(|m| (m.ink, m.at))
            .collect::<HashMap<_, _>>();
        for m in &pin.marks {
            if saved.get(&m.ink) == Some(&m.at) {
                continue;
            }
            let source = doc::raster(arena, m.ink).ok_or_else(invalid)?;
            if m.at[0] >= source.width() as f32 || m.at[1] >= source.height() as f32 {
                return Err(invalid());
            }
            if !checked.insert(m.ink) {
                continue;
            }
            if !editable(arena, page, m.ink) {
                return Err(tr!("color-pins-locked"));
            }
            exposed.insert(cel_for_mark(arena, folder, m.ink).ok_or_else(invalid)?);
        }
    }
    if !exposed.is_empty() {
        for cel in track.clips().iter().filter_map(anim::key_cel) {
            exposed.remove(&cel);
            if exposed.is_empty() {
                break;
            }
        }
    }
    if !exposed.is_empty() {
        return Err(invalid());
    }
    Ok(())
}

pub(super) fn change(
    arena: &Arena,
    page: EntityId,
    folder: EntityId,
    pins: &Pins,
) -> Result<Option<SetProperty>, String> {
    let (track, _) = editable_track(arena, page, folder)?;
    let saved = Pins::read(arena, folder)
        .filter(|_| pins.valid())
        .ok_or_else(|| tr!("color-pins-invalid"))?;
    if &saved == pins {
        return Ok(None);
    }
    changed_anchors(arena, page, folder, track, pins, &saved)?;
    Ok(Some(SetProperty::new(
        folder,
        settings::PROPERTY,
        pins.encode(),
    )))
}

/// Build one undoable folder edit for explicit marks only. An existing
/// review must additionally verify its captured revision before calling.
pub fn save_marks(
    arena: &Arena,
    page: EntityId,
    folder: EntityId,
    pins: &Pins,
) -> Result<doc::Edit, String> {
    let step = change(arena, page, folder, pins)?.ok_or_else(|| tr!("color-pins-no-change"))?;
    Ok(doc::Edit::new(tr!("color-pins-keep")).then(step))
}

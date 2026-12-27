//! Opt-in conversion of native Clip Studio cel assignments to Sue's
//! existing timeline model. The neutral reader and writer keep the original
//! tables, columns and external chunks without synthesizing Sue parts.

mod mixer;
#[cfg(test)]
mod tests;
mod tree;

use super::{
    ClipAnimationFolder, ClipCel, ClipContent, ClipDocument, ClipLayer, ClipTable, ClipTimeline,
    column,
};
use crate::sqlite::Value;
use std::collections::{HashMap, HashSet};

// The editor builds the sequence one assignment at a time. Bound that
// work across the whole document as well as bounding individual mixers.
const MAX_KEYS: usize = 4096;
const MAX_TRACKS: usize = 512;
const MAX_LAYERS: usize = 16_384;
type Id = [u8; 16];
type Folders = HashMap<Id, ClipAnimationFolder>;

impl ClipDocument {
    /// Promote a single enabled native timeline and its verified image
    /// cels for editing. Call on the import copy, after reading the file.
    /// Returns false without changing anything if Sue already supplied a
    /// timeline, any assignment is ambiguous, or the clip needs features
    /// beyond constant cel exposures. Retains all foreign data.
    pub fn import_native_timeline(&mut self) -> bool {
        let Some((timeline, mut folders)) = plan(self) else {
            return false;
        };
        // The tree and its unique UUIDs were checked in full before the
        // first write. Only folder content changes, never layer placement.
        fn apply(layers: &mut [ClipLayer], folders: &mut Folders) {
            for layer in layers {
                if let Some(folder) = uuid(&layer.uuid).and_then(|id| folders.remove(&id)) {
                    layer.content = Some(ClipContent::AnimationFolder(folder));
                } else {
                    apply(&mut layer.children, folders);
                }
            }
        }
        apply(&mut self.root.children, &mut folders);
        self.timeline = Some(timeline);
        true
    }
}

#[derive(Clone, Copy)]
struct Row<'a> {
    columns: &'a [String],
    values: &'a [Value],
}

impl<'a> Row<'a> {
    fn get(self, name: &str) -> Option<&'a Value> {
        self.values.get(
            self.columns
                .iter()
                .position(|c| c.eq_ignore_ascii_case(name))?,
        )
    }

    fn int(self, name: &str) -> Option<i64> {
        match self.get(name)? {
            Value::Integer(n) => Some(*n),
            _ => None,
        }
    }

    fn frame(self, name: &str) -> Option<u32> {
        let n = self.get(name)?.real()?;
        ((0.0..=100_000.).contains(&n) && n.fract() == 0.).then_some(n as u32)
    }
}

fn rows<'a>(doc: &'a ClipDocument, name: &str, max: usize) -> Option<Vec<Row<'a>>> {
    let mut tables = doc
        .foreign
        .tables
        .iter()
        .filter(|t| t.name.eq_ignore_ascii_case(name));
    let ClipTable { columns, rows, .. } = tables.next()?;
    let mut unique = HashSet::new();
    if tables.next().is_some()
        || columns.len() > 128
        || rows.len() > max
        || columns
            .iter()
            .any(|s| s.len() > 128 || !unique.insert(s.to_ascii_lowercase()))
    {
        return None;
    }
    Some(
        rows.iter()
            .map(|(_, values)| Row { columns, values })
            .collect(),
    )
}

// Clip Studio's text UUIDs can use 10-4-4-4-10 groups. The corresponding
// track stores the same 16 bytes directly, without UUID field swapping.
fn uuid(text: &str) -> Option<Id> {
    if !matches!(text.len(), 32 | 36) {
        return None;
    }
    let mut id = [0; 16];
    let mut digits = text.bytes().filter(|&b| b != b'-');
    for byte in &mut id {
        let hi = char::from(digits.next()?).to_digit(16)?;
        let lo = char::from(digits.next()?).to_digit(16)?;
        *byte = (hi * 16 + lo) as u8;
    }
    (digits.next().is_none() && id != [0; 16]).then_some(id)
}

#[derive(Default)]
struct Layers<'a> {
    by_id: HashMap<Id, &'a ClipLayer>,
    animated: HashSet<Id>,
    count: usize,
}

impl<'a> Layers<'a> {
    fn visit(&mut self, children: &'a [ClipLayer], depth: usize, in_cel: bool) -> Option<()> {
        if children.is_empty() {
            return Some(());
        }
        self.count = self.count.checked_add(children.len())?;
        if depth > 64 || self.count > MAX_LAYERS {
            return None;
        }
        for layer in children {
            if layer.columns.len() > 512
                || matches!(
                    layer.content,
                    Some(ClipContent::AnimationFolder(_) | ClipContent::Camera(_))
                )
            {
                return None;
            }
            let animated = match column(&layer.columns, "AnimationFolder") {
                Some(Value::Integer(1)) => true,
                None | Some(Value::Null | Value::Integer(0)) => false,
                _ => return None,
            };
            let id = uuid(&layer.uuid);
            if let Some(id) = id
                && self.by_id.insert(id, layer).is_some()
            {
                return None;
            }
            if animated {
                if in_cel || !layer.is_folder() || layer.content.is_some() {
                    return None;
                }
                self.animated.insert(id?);
            }
            self.visit(&layer.children, depth + 1, in_cel || animated)?;
        }
        Some(())
    }
}

fn settings(row: Row<'_>) -> Option<ClipTimeline> {
    let fps = row.get("FrameRate")?.real()?;
    let name = row.get("TimeLineName")?.text()?;
    let start = row.frame("StartFrame")?;
    let end = row.frame("EndFrame")?;
    let frames = match row.get("BiggestEndFrame") {
        None | Some(Value::Null) => end,
        _ => row.frame("BiggestEndFrame")?,
    };
    if !(1.0..=1000.).contains(&fps)
        || name.len() > 512
        || name.chars().any(char::is_control)
        || start >= end
        || end > frames
        || row
            .get("SmallestStartFrame")
            .is_some_and(|v| !matches!(v, Value::Null) && v.real() != Some(0.))
    {
        return None;
    }
    Some(ClipTimeline {
        name: name.into(),
        fps: fps as f32,
        frames,
        // Native end frames are exclusive. Sue's playback end is inclusive.
        playback: [start, end - 1],
        tracks: Vec::new(),
        audio: Vec::new(),
    })
}

fn plan(doc: &ClipDocument) -> Option<(ClipTimeline, Folders)> {
    if doc.timeline.is_some()
        || doc.sue.is_some()
        || doc.foreign.tables.len() > 4096
        || doc.foreign.rows.len() > 65_536
        || doc.foreign.rows.iter().any(|row| {
            row.table == "SueDocumentPart"
                && column(&row.columns, "Kind").and_then(Value::text) == Some("timeline")
        })
    {
        return None;
    }
    let bank = *rows(doc, "AnimationCutBank", 1)?.first()?;
    let time = *rows(doc, "TimeLine", 1)?.first()?;
    let bank_id = bank.int("MainId")?;
    let item = time.int("MainId")?;
    if bank_id <= 0
        || item <= 0
        || bank.int("Enable")? != 1
        || bank.int("CurrentIndex")? != 0
        || bank.int("FirstTimeLine")? != item
        || time.int("BankId")? != bank_id
        || time.int("NextTimeLine")? != 0
    {
        return None;
    }
    let timeline = settings(time)?;
    let mut tracks = HashMap::new();
    for row in rows(doc, "Track", MAX_TRACKS)? {
        let id = row.int("MainId")?;
        if id <= 0 || tracks.insert(id, row).is_some() {
            return None;
        }
    }
    let mut layers = Layers::default();
    layers.visit(&doc.root.children, 1, false)?;
    if layers.animated.is_empty() {
        return None;
    }
    let mut mixers = mixer::Mixers::new(doc)?;
    let mut folders = Folders::new();
    let mut remaining = MAX_KEYS;
    let mut next = time.int("FirstTrack")?;
    while next != 0 {
        let row = tracks.remove(&next)?;
        if row.int("BankId")? != bank_id || row.int("ItemId")? != item {
            return None;
        }
        next = row.int("TrackNextIndex")?;
        let id: Id = row.get("LayerUuidWithTrack")?.bytes()?.try_into().ok()?;
        let layer = layers.by_id.remove(&id)?;
        let folder = match row.int("TrackKind")? {
            2000 if layers.animated.remove(&id) => Some(layer),
            1000 if layer.is_folder() => None,
            2001 if !layer.is_folder() => None,
            2003 if layer.is_paper() => None,
            _ => return None,
        };
        let cels = mixers.track(row, &timeline, folder)?;
        if folder.is_some() {
            remaining = remaining.checked_sub(cels.len())?;
            folders.insert(id, ClipAnimationFolder { cels });
        }
    }
    (tracks.is_empty() && layers.animated.is_empty()).then_some((timeline, folders))
}

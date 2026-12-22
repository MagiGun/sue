//! A session reads a bounded set of locally registered poses only on demand.
//! Built-in gestures and user files share the same preview and apply paths.

use std::io::Read;
use std::path::Path;

use crate::figure::{Body, Kind, Pose, PosePart, Side};

#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub name: String,
    pub kind: Kind,
    pub pose: Pose,
}

pub(super) fn presets(active: &Body, kind: Kind) -> Vec<Entry> {
    let source = if kind == active.kind {
        *active
    } else {
        Body {
            kind,
            ..Body::default()
        }
    };
    source
        .presets()
        .iter()
        .enumerate()
        .map(|(index, label)| Entry {
            name: crate::localize(label),
            kind,
            pose: source.preset(index),
        })
        .collect()
}

fn decode(text: &str) -> Option<(Kind, Pose)> {
    let mut lines = text.lines();
    let key = lines.next()?.trim();
    let kind = Kind::from_key(key);
    // A registered pose of an imported rig does not contain its skeleton.
    // Keep it in Materials, where it can be applied to its original model.
    if key != kind.key() || kind == Kind::Imported {
        return None;
    }
    let line = lines.next()?.trim();
    let raw = line.strip_prefix("v1;")?;
    let count = Body {
        kind,
        ..Body::default()
    }
    .joints()
    .len();
    let mut read = 0;
    for joint in raw.split(';') {
        let mut values = joint.split(',');
        for _ in 0..3 {
            if !values.next()?.parse::<f32>().ok()?.is_finite() {
                return None;
            }
        }
        if values.next().is_some() {
            return None;
        }
        read += 1;
    }
    if read == 0 || read > count {
        return None;
    }
    Some((kind, Pose::from_text_for(line, count)))
}

/// Limit the number of file reads and their size, including when a
/// file grows after it appeared in the directory listing.
pub(super) fn saved(dir: &Path, active: Kind, cancelled: impl Fn() -> bool) -> Vec<Entry> {
    let Ok(list) = sue_platform::list_dir(&dir.join("poses"), true) else {
        return Vec::new();
    };
    let mut paths = list
        .into_iter()
        .map(|item| item.path)
        .filter(|file| {
            file.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pose"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut entries = Vec::new();
    for path in paths.into_iter().take(256) {
        if cancelled() {
            break;
        }
        let Ok(file) = sue_platform::fs::open(&path) else {
            continue;
        };
        let mut text = String::new();
        if file.take(65537).read_to_string(&mut text).is_err() || text.len() > 65536 {
            continue;
        }
        let Some((kind, pose)) = decode(&text) else {
            continue;
        };
        if !compatible(active, kind) {
            continue;
        }
        let Some(stem) = path.file_stem() else {
            continue;
        };
        entries.push(Entry {
            name: stem.to_string_lossy().into_owned(),
            kind,
            pose,
        });
    }
    entries
}

fn compatible(active: Kind, source: Kind) -> bool {
    source == active
        || source == Kind::Body
        || active == Kind::Body
        || (active == Kind::Imported && source == Kind::Head)
}

/// Axes belong to the figure: the left arm appears at the right in a
/// front view. Hand presets change fingers without replacing the wrist.
pub(super) fn parts(active: Kind, source: Kind) -> Vec<(PosePart, String)> {
    use PosePart::{All, Arm, Face, Hand, Head, Leg, Lower, Torso, Upper};
    use Side::{Left, Right};
    if active == Kind::Hand {
        return vec![(All, tr!("pose-lib-this-hand"))];
    }
    if active == Kind::Head || source == Kind::Head {
        return vec![(Head, tr!("pose-lib-head")), (Face, tr!("pose-lib-face"))];
    }
    if source == Kind::Hand {
        return vec![
            (All, tr!("pose-lib-both-hands")),
            (Hand(Left), tr!("pose-lib-hand-left")),
            (Hand(Right), tr!("pose-lib-hand-right")),
        ];
    }
    vec![
        (All, tr!("pose-lib-whole")),
        (Upper, tr!("pose-lib-upper")),
        (Lower, tr!("pose-lib-lower")),
        (Torso, tr!("pose-lib-torso")),
        (Head, tr!("pose-lib-head")),
        (Face, tr!("pose-lib-face")),
        (Arm(Left), tr!("pose-lib-arm-left")),
        (Arm(Right), tr!("pose-lib-arm-right")),
        (Hand(Left), tr!("pose-lib-hand-left")),
        (Hand(Right), tr!("pose-lib-hand-right")),
        (Leg(Left), tr!("pose-lib-leg-left")),
        (Leg(Right), tr!("pose-lib-leg-right")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_named_sue_poses_but_no_unsupported_or_nonfinite_targets() {
        for kind in [Kind::Body, Kind::Hand, Kind::Head] {
            let test = Body {
                kind,
                ..Body::default()
            }
            .standing();
            let line = format!("{}\n{}\n", kind.key(), test.to_text());
            let (got, pose) = decode(&line).unwrap();
            assert_eq!(got, kind);
            assert_eq!(pose.0.len(), test.0.len());
        }
        for invalid in [
            "hand\nv1;nan,0,0",
            "robot\nv1;1,1,1",
            "body\nv1;1,2",
            "head\n",
        ] {
            assert!(decode(invalid).is_none());
        }
    }
}

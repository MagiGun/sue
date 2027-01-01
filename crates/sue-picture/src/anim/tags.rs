//! Tags: named runs of frames on a timeline, such as `Idle` and `Walk` of
//! a game character, with a color and a way to play. A sprite sheet and
//! an Aseprite file carry them.
//!
//! A tag is a stretch [`Marker`] of the picture's [`Sequence`] that says
//! so ([`TAG`]). Other markers stay as they are.

use sue_core::txn::SetExtension;
use sue_core::{Arena, Color, EntityId, Rate, Time, Value};
use sue_io::ase::Play;
use sue_model::{Marker, Sequence};

use super::{frame_index, timeline};
use crate::doc::Edit;

/// This marker is a tag (`Bool`).
pub const TAG: &str = "anim.tag";
const COLOR: &str = "anim.tag.color";
const PLAY: &str = "anim.tag.play";
const REPEAT: &str = "anim.tag.repeat";
const NOTE: &str = "anim.tag.note";

/// The most tags a timeline lists. An Aseprite file counts them in 16 bits.
pub const MOST: usize = 65_535;

/// A named run of frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tag {
    /// Its name.
    pub name: String,
    /// Its first frame (from 0).
    pub from: u32,
    /// Its last frame.
    pub to: u32,
    /// Its color.
    pub color: [u8; 3],
    /// Which way a game plays it.
    pub play: Play,
    /// How often it plays (0: on and on).
    pub repeat: u16,
    /// What is written beside it.
    pub note: String,
}

fn is_tag(marker: &Marker) -> bool {
    marker.properties.get(TAG).and_then(Value::as_bool) == Some(true)
}

fn frames(marker: &Marker, rate: Rate) -> (i64, i64) {
    let from = frame_index(marker.at, rate);
    let end = frame_index(marker.at + marker.duration, rate);
    (from, end.max(from + 1))
}

/// Puts `marker` over the frames from `from` up to `end`.
fn place(marker: &mut Marker, (from, end): (i64, i64), rate: Rate) {
    marker.at = Time::from_frames(from, rate);
    marker.duration = Time::from_frames(end, rate) - marker.at;
}

impl Tag {
    fn of(marker: &Marker, rate: Rate) -> Option<Self> {
        if !is_tag(marker) {
            return None;
        }
        let whole = |key: &str| marker.properties.get(key).and_then(Value::as_i64);
        let text = |key: &str| marker.properties.get(key).and_then(Value::as_str);
        let (from, end) = frames(marker, rate);
        let frame = |at: i64| u32::try_from(at.max(0)).unwrap_or(u32::MAX);
        let [_, r, g, b] = (whole(COLOR).unwrap_or_default() as u32).to_be_bytes();
        Some(Self {
            name: marker.name.clone(),
            from: frame(from),
            to: frame(end - 1),
            color: [r, g, b],
            play: Play::named(text(PLAY).unwrap_or_default()),
            repeat: u16::try_from(whole(REPEAT).unwrap_or_default()).unwrap_or_default(),
            note: text(NOTE).unwrap_or_default().to_owned(),
        })
    }

    fn marker(&self, rate: Rate) -> Marker {
        let mut marker = Marker::new(Time::ZERO, self.name.clone());
        place(
            &mut marker,
            (i64::from(self.from), i64::from(self.to.max(self.from)) + 1),
            rate,
        );
        let [r, g, b] = self.color;
        let properties = &mut marker.properties;
        properties.set(TAG, true);
        properties.set(COLOR, i64::from(u32::from_be_bytes([0, r, g, b])));
        if self.play != Play::Forward {
            properties.set(PLAY, self.play.name());
        }
        if self.repeat > 0 {
            properties.set(REPEAT, i64::from(self.repeat));
        }
        if !self.note.is_empty() {
            properties.set(NOTE, self.note.clone());
        }
        marker
    }

    /// Its color, for a panel.
    #[must_use]
    pub fn paint(&self) -> Color {
        let [r, g, b] = self.color;
        Color::srgb8(r, g, b)
    }
}

/// The tags of `sequence`, in the order they were made.
#[must_use]
pub fn of(sequence: &Sequence) -> Vec<Tag> {
    let tags = sequence.markers.iter();
    tags.filter_map(|marker| Tag::of(marker, sequence.rate))
        .collect()
}

/// The tags of `picture`'s timeline.
#[must_use]
pub fn tags(arena: &Arena, picture: EntityId) -> Vec<Tag> {
    timeline(arena, picture).map(of).unwrap_or_default()
}

/// Gives `sequence` these tags in place of those it has.
pub fn put(sequence: &mut Sequence, tags: &[Tag]) {
    let rate = sequence.rate;
    sequence.markers.retain(|marker| !is_tag(marker));
    sequence
        .markers
        .extend(tags.iter().take(MOST).map(|tag| tag.marker(rate)));
}

/// The edit that gives `picture`'s timeline these tags, `None` without a
/// timeline or when it has them.
#[must_use]
pub fn set(arena: &Arena, picture: EntityId, tags: &[Tag], label: &str) -> Option<Edit> {
    let sequence = timeline(arena, picture)?;
    if of(sequence) == tags {
        return None;
    }
    let mut changed = sequence.clone();
    put(&mut changed, tags);
    Some(Edit::new(label).then(SetExtension::set(picture, changed)))
}

/// Keeps every tag on its frames when the timeline goes from rate `from`
/// to its own, and inside its `length`.
pub(super) fn retime(sequence: &mut Sequence, from: Rate, length: u32) {
    let rate = sequence.rate;
    change(sequence, from, rate, length, |span| span);
}

/// Moves the tags with the frames after `frame`, as Insert Frame and
/// Delete Frame move the keys: `by` frames more right after it, or `-by`
/// less. A tag over the place grows or shrinks, a tag all of whose frames
/// went goes too.
pub(super) fn shift(sequence: &mut Sequence, frame: u32, by: i64, length: u32) {
    let rate = sequence.rate;
    let cut = i64::from(frame) + 1;
    let moved = |at: i64| match by {
        _ if at < cut => at,
        0.. => at + by,
        _ => (at + by).max(cut),
    };
    change(sequence, rate, rate, length, |(from, end)| {
        // The end is the frame after the last one: a tag that ends with
        // `frame` does not grow.
        let end = if end == cut { end } else { moved(end) };
        (moved(from), end)
    });
}

fn change(
    sequence: &mut Sequence,
    from: Rate,
    to: Rate,
    length: u32,
    moved: impl Fn((i64, i64)) -> (i64, i64),
) {
    sequence.markers.retain_mut(|marker| {
        if !is_tag(marker) {
            return true;
        }
        let (first, end) = moved(frames(marker, from));
        let end = end.min(i64::from(length));
        if end <= first {
            return false;
        }
        place(marker, (first, end), to);
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tag(name: &str, from: u32, to: u32) -> Tag {
        Tag {
            name: name.to_owned(),
            from,
            to,
            color: [10, 20, 30],
            play: Play::PingPong,
            repeat: 3,
            note: "left, right".to_owned(),
        }
    }

    fn sequence(tags: &[Tag]) -> Sequence {
        let mut sequence = Sequence::new(Rate::new(13, 1), 48_000);
        sequence
            .markers
            .push(Marker::new(Time::SECOND, "a point of its own"));
        put(&mut sequence, tags);
        sequence
    }

    #[test]
    fn a_tag_keeps_all_it_has_beside_other_markers() {
        let tags = [tag("Idle", 0, 0), tag("Walk", 3, 11), Tag::default()];
        let sequence = sequence(&tags);
        assert_eq!(of(&sequence), tags);
        assert_eq!(sequence.markers.len(), 4);
        assert_eq!(sequence.markers[0].name, "a point of its own");
    }

    #[test]
    fn tags_move_with_the_frames() {
        let run = |from, to, frame, by, length| {
            let mut sequence = sequence(&[tag("Run", from, to)]);
            shift(&mut sequence, frame, by, length);
            of(&sequence).first().map(|tag| (tag.from, tag.to))
        };
        // Two frames after frame 4.
        assert_eq!(run(0, 4, 4, 2, 99), Some((0, 4)), "it ended there");
        assert_eq!(run(0, 5, 4, 2, 99), Some((0, 7)), "inside it");
        assert_eq!(run(5, 9, 4, 2, 99), Some((7, 11)), "before it");
        // The frames 5 and 6 go.
        assert_eq!(run(0, 9, 4, -2, 99), Some((0, 7)));
        assert_eq!(run(5, 6, 4, -2, 99), None, "nothing is left of it");
        assert_eq!(run(6, 9, 4, -2, 99), Some((5, 7)));
        assert_eq!(run(0, 9, 20, -2, 8), Some((0, 7)), "the end is cut");
    }

    #[test]
    fn a_new_rate_keeps_the_frames() {
        let mut sequence = sequence(&[tag("Run", 3, 7)]);
        let old = sequence.rate;
        sequence.rate = Rate::new(24, 1);
        retime(&mut sequence, old, 24);
        assert_eq!(of(&sequence), [tag("Run", 3, 7)]);
    }
}

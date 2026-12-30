//! The Audio Mixer: a strip for every audio track, for Dialogue, Music
//! and Effects, and for Master.
//!
//! What a strip does is kept beside its track: solo and the group it goes
//! to are properties of the track, a group's own switches are properties
//! of the timeline, and so are the effects of each. Level and pan sit on an entity of their own, made the
//! first time one of them moves, so they are keyed, eased, dragged and
//! undone by the same keys as a layer's.
//!
//! Muted always wins. While anything is soloed only what is soloed, or
//! goes to a soloed group, is heard.

use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{Arena, Entity, EntityId, FLICKS_PER_SECOND, Properties, Rate, Time, Value};
use sue_model::{Animation, Curve, Sequence, SequenceEdit, Track};

use super::super::{AUDIO, Edit, MIX_RATE, motion};

/// A strip's level in decibels: a channel of its keys, and its property.
pub const LEVEL: &str = "mix.level";
/// A strip's pan, -1 for left to 1 for right.
pub const PAN: &str = "mix.pan";
/// The lowest level. Down there a strip is silent.
pub const SILENT: f64 = -60.0;
/// The highest level.
pub const LOUDEST: f64 = 12.0;

const STRIP: &str = "strip";
const SOLO: &str = "solo";
const MUTE: &str = "mute";
const GROUP: &str = "mix.group";
const CLASS: &str = "sue.paint.mixer_strip";

const TICK: i64 = FLICKS_PER_SECOND / MIX_RATE as i64;
const _: () = assert!(TICK * MIX_RATE as i64 == FLICKS_PER_SECOND);
/// Keyed values are read every so many samples and joined by straight
/// lines. A frame at 24, 25 or 30 a second is a whole number of these, so
/// keys land on their exact sample and a held key does not click.
const GRID: u64 = 16;

/// Where a track goes before Master.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Voices.
    Dialogue,
    /// Songs and score.
    Music,
    /// Sound effects.
    Effects,
}

impl Group {
    /// All three, as the mixer shows them.
    pub const ALL: [Self; 3] = [Self::Dialogue, Self::Music, Self::Effects];

    fn word(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Music => "music",
            Self::Effects => "effects",
        }
    }

    /// `true` if some track of `sequence` goes to a group.
    #[must_use]
    pub fn used(sequence: &Sequence) -> bool {
        super::super::audio_tracks(sequence)
            .into_iter()
            .any(|track| Self::of(sequence, track).is_some())
    }

    /// The group a track goes to; `None` is straight to Master.
    #[must_use]
    pub fn of(sequence: &Sequence, track: usize) -> Option<Self> {
        let word = sequence.tracks.get(track)?.properties.str(GROUP)?;
        Self::ALL.into_iter().find(|group| group.word() == word)
    }
}

/// One strip of the mixer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Strip {
    /// The audio track at this place among the timeline's tracks.
    Track(usize),
    /// One of the three groups.
    Group(Group),
    /// The whole mix.
    Master,
}

impl Strip {
    /// Every strip of `sequence`, as the mixer shows them.
    #[must_use]
    pub fn all(sequence: &Sequence) -> Vec<Self> {
        super::super::audio_tracks(sequence)
            .into_iter()
            .map(Self::Track)
            .chain(Group::ALL.map(Self::Group))
            .chain([Self::Master])
            .collect()
    }

    pub(super) fn key(self, name: &str) -> String {
        match self {
            Self::Track(_) => format!("mix.{name}"),
            Self::Group(group) => format!("mix.{}.{name}", group.word()),
            Self::Master => format!("mix.master.{name}"),
        }
    }

    pub(super) fn properties(self, sequence: &Sequence) -> Option<&Properties> {
        match self {
            Self::Track(track) => sequence.tracks.get(track).map(|track| &track.properties),
            _ => Some(&sequence.properties),
        }
    }

    pub(super) fn properties_mut(self, sequence: &mut Sequence) -> Option<&mut Properties> {
        match self {
            Self::Track(track) => sequence
                .tracks
                .get_mut(track)
                .map(|track| &mut track.properties),
            _ => Some(&mut sequence.properties),
        }
    }

    fn flag(self, sequence: &Sequence, name: &str) -> bool {
        self.properties(sequence)
            .and_then(|all| all.get(&self.key(name)))
            .and_then(Value::as_bool)
            == Some(true)
    }

    fn set_flag(self, sequence: &mut Sequence, name: &str, on: bool) {
        let key = self.key(name);
        if let Some(all) = self.properties_mut(sequence) {
            if on {
                all.set(key, true);
            } else {
                all.remove(&key);
            }
        }
    }

    /// The entity with its level, pan and keys, once one of them moved.
    #[must_use]
    pub fn entity(self, sequence: &Sequence) -> Option<EntityId> {
        self.properties(sequence)?
            .get(&self.key(STRIP))
            .and_then(Value::as_entity)
    }

    /// The strip is muted.
    #[must_use]
    pub fn muted(self, sequence: &Sequence) -> bool {
        match self {
            Self::Track(track) => sequence.tracks.get(track).is_some_and(|track| track.muted),
            _ => self.flag(sequence, MUTE),
        }
    }

    /// The strip is soloed. Master cannot be.
    #[must_use]
    pub fn solo(self, sequence: &Sequence) -> bool {
        self != Self::Master && self.flag(sequence, SOLO)
    }

    /// Mute it, or let it be heard again.
    pub fn set_muted(self, sequence: &mut Sequence, on: bool) {
        match self {
            Self::Track(track) => {
                if let Some(track) = sequence.tracks.get_mut(track) {
                    track.muted = on;
                }
            }
            _ => self.set_flag(sequence, MUTE, on),
        }
    }

    /// Solo it, or stop.
    pub fn set_solo(self, sequence: &mut Sequence, on: bool) {
        if self != Self::Master {
            self.set_flag(sequence, SOLO, on);
        }
    }

    /// Something of this strip can be heard by the rules of mute and solo.
    #[must_use]
    pub fn heard(self, sequence: &Sequence) -> bool {
        if self.muted(sequence) || Self::Master.muted(sequence) {
            return false;
        }
        let any = Self::all(sequence).iter().any(|strip| strip.solo(sequence));
        match self {
            Self::Master => true,
            Self::Group(group) => {
                !any || self.solo(sequence)
                    || super::super::audio_tracks(sequence)
                        .into_iter()
                        .any(|track| {
                            Group::of(sequence, track) == Some(group)
                                && Self::Track(track).solo(sequence)
                        })
            }
            Self::Track(track) => {
                let group = Group::of(sequence, track).map(Self::Group);
                !group.is_some_and(|group| group.muted(sequence))
                    && (!any
                        || self.solo(sequence)
                        || group.is_some_and(|group| group.solo(sequence)))
            }
        }
    }

    /// Its track is locked: its level, its pan and where it goes stay.
    #[must_use]
    pub fn locked(self, sequence: &Sequence) -> bool {
        matches!(self, Self::Track(track)
            if sequence.tracks.get(track).is_some_and(|track| track.locked))
    }

    /// Its level in decibels and its pan at `time`.
    #[must_use]
    pub fn values(self, arena: &Arena, sequence: &Sequence, time: Time) -> [f64; 2] {
        let entity = self
            .entity(sequence)
            .and_then(|id| arena.get_by_id(id).ok());
        [LEVEL, PAN].map(|channel| match entity {
            Some(entity) => match curve(entity, channel) {
                Some(curve) => clean(channel, curve.sample(time)),
                None => still(entity, channel),
            },
            None => 0.0,
        })
    }

    /// `true` for each of level and pan that has keys.
    #[must_use]
    pub fn keyed(self, arena: &Arena, sequence: &Sequence) -> [bool; 2] {
        let entity = self
            .entity(sequence)
            .and_then(|id| arena.get_by_id(id).ok());
        [LEVEL, PAN].map(|channel| entity.is_some_and(|entity| curve(entity, channel).is_some()))
    }

    // The entity to change, made and tied to the strip if there is none.
    fn opened(
        self,
        arena: &Arena,
        picture: EntityId,
        sequence: &Sequence,
        label: String,
    ) -> Option<(Edit, EntityId)> {
        if let Some(id) = self.entity(sequence)
            && arena.get_by_id(id).is_ok()
        {
            return Some((Edit::new(label), id));
        }
        let name = match self {
            Self::Track(track) => sequence.tracks.get(track)?.name.clone(),
            _ => self.key(STRIP),
        };
        let entity = Entity::empty(name, CLASS);
        let id = entity.id();
        let mut after = sequence.clone();
        self.properties_mut(&mut after)?
            .set(self.key(STRIP), Value::Entity(id));
        let link = SequenceEdit::between(picture, label.clone(), sequence, &after)?;
        let edit = Edit::new(label).then(SpawnEntity::new(entity)).then(link);
        Some((edit, id))
    }

    /// The edit that sets level or pan. With keys on it, the key at
    /// `time` changes or a new one is made there, as with a layer.
    #[must_use]
    #[expect(
        clippy::too_many_arguments,
        reason = "the strip in its document, and what a key needs"
    )]
    pub fn set(
        self,
        arena: &Arena,
        picture: EntityId,
        sequence: &Sequence,
        channel: &'static str,
        value: f64,
        time: Time,
        ease: motion::Ease,
    ) -> Option<Edit> {
        let value = clean(channel, Some(value));
        let label = if channel == PAN {
            tr!("mixer-change-pan")
        } else {
            tr!("mixer-change-level")
        };
        let (edit, id) = self.opened(arena, picture, sequence, label)?;
        let keyed = arena
            .get_by_id(id)
            .is_ok_and(|entity| curve(entity, channel).is_some());
        Some(if keyed {
            edit.then(motion::key(arena, id, time, &[(channel, value)], ease))
        } else {
            edit.then(SetProperty::new(id, channel, value))
        })
    }

    /// The edit that keys level and pan as they are at `time`.
    #[must_use]
    pub fn key_here(
        self,
        arena: &Arena,
        picture: EntityId,
        sequence: &Sequence,
        time: Time,
        ease: motion::Ease,
    ) -> Option<Edit> {
        let [level, pan] = self.values(arena, sequence, time);
        let (edit, id) = self.opened(arena, picture, sequence, tr!("add-keyframe"))?;
        let values = [(LEVEL, level), (PAN, pan)];
        Some(edit.then(motion::key(arena, id, time, &values, ease)))
    }
}

/// Send a track to a group, or straight to Master.
pub fn set_group(sequence: &mut Sequence, track: usize, group: Option<Group>) {
    if let Some(track) = sequence.tracks.get_mut(track) {
        match group {
            Some(group) => track.properties.set(GROUP, group.word()),
            None => track.properties.remove(GROUP),
        };
    }
}

/// The entities of every strip of `sequence` that has one. A copy of a
/// timeline takes them along, so both keep their own keys.
#[must_use]
pub fn entities(sequence: &Sequence) -> Vec<EntityId> {
    Strip::all(sequence)
        .into_iter()
        .filter_map(|strip| strip.entity(sequence))
        .collect()
}

/// The entity with the level, pan and keys of an audio track.
#[must_use]
pub fn of_track(track: &Track) -> Option<EntityId> {
    let name = Strip::Track(0).key(STRIP);
    track.properties.get(&name).and_then(Value::as_entity)
}

/// The strip whose level, pan and keys `entity` holds.
#[must_use]
pub fn strip_of(sequence: &Sequence, entity: EntityId) -> Option<Strip> {
    Strip::all(sequence)
        .into_iter()
        .find(|strip| strip.entity(sequence) == Some(entity))
}

/// Puts the keys of every strip on whole frames of `rate`, close to where
/// they are. Sounds stay where they are at another rate, and so do these.
pub(in crate::anim) fn snap(arena: &Arena, sequence: &Sequence, rate: Rate) -> Vec<Edit> {
    entities(sequence)
        .into_iter()
        .filter_map(|id| {
            let times: Vec<_> = motion::key_times(arena, id)
                .into_iter()
                .map(|time| {
                    let frame = (time.seconds() * rate.as_f64()).round() as i64;
                    (time, Time::from_frames(frame, rate))
                })
                .collect();
            motion::drag_keys(arena, id, &times, false)
        })
        .collect()
}

/// `true` for the entity of a mixer strip.
#[must_use]
pub fn is_strip(entity: &Entity) -> bool {
    entity.class() == CLASS
}

/// Everything about the mixer that is heard, to tell one state from
/// another. Clips and mutes of tracks are the caller's.
#[must_use]
pub fn revision(arena: &Arena, sequence: &Sequence) -> Vec<u64> {
    Strip::all(sequence)
        .into_iter()
        .flat_map(|strip| {
            let group = match strip {
                Strip::Track(track) => Group::of(sequence, track).map_or(0, |g| g as u64 + 1),
                _ => 0,
            };
            let entity = strip
                .entity(sequence)
                .and_then(|id| arena.get_by_id(id).ok());
            [
                u64::from(strip.muted(sequence))
                    | u64::from(strip.solo(sequence)) << 1
                    | group << 2,
                entity.map_or(0, |entity| entity.revision().wrapping_add(1)),
                strip.effects(sequence).revision(),
            ]
        })
        .collect()
}

fn curve<'a>(entity: &'a Entity, channel: &str) -> Option<&'a Curve> {
    if !motion::keyframes_on(entity) {
        return None;
    }
    entity
        .ext::<Animation>()?
        .channel(channel)
        .filter(|curve| !curve.keys().is_empty())
}

/// The level or pan `entity` keeps while it has no keys.
#[must_use]
pub fn still(entity: &Entity, channel: &str) -> f64 {
    clean(channel, entity.property(channel).and_then(Value::as_f64))
}

fn clean(channel: &str, value: Option<f64>) -> f64 {
    let value = value.filter(|value| value.is_finite()).unwrap_or(0.0);
    if channel == PAN {
        value.clamp(-1.0, 1.0)
    } else {
        value.clamp(SILENT, LOUDEST)
    }
}

/// How much louder a level makes a sample.
#[must_use]
pub fn gain(level: f64) -> f32 {
    if level <= SILENT {
        0.0
    } else {
        10_f64.powf(level * 0.05) as f32
    }
}

/// Level and pan as the gains of the two sides. A pan turns the other
/// side down and leaves its own as it is, so a sound in the middle is the
/// sound that was recorded.
fn sides(level: f64, pan: f64) -> [f32; 2] {
    let gain = gain(level);
    [
        gain * (1.0 - pan.max(0.0)) as f32,
        gain * (1.0 + pan.min(0.0)) as f32,
    ]
}

/// Where the samples of a block lie on the timeline.
#[derive(Clone, Copy)]
pub(super) enum At<'a> {
    /// One after the other from here.
    From(u64),
    /// Wherever this says, for a shot that plays faster or backwards.
    Mapped(&'a dyn Fn(usize) -> f64),
}

impl At<'_> {
    pub(super) fn sample(self, index: usize) -> f64 {
        match self {
            Self::From(first) => first.saturating_add(index as u64) as f64,
            Self::Mapped(at) => at(index),
        }
    }
}

#[derive(PartialEq)]
enum Lane {
    Still(f64),
    Moving(Curve),
}

impl Lane {
    fn at(&self, channel: &str, time: Time) -> f64 {
        match self {
            Self::Still(value) => *value,
            Self::Moving(curve) => clean(channel, curve.sample(time)),
        }
    }
}

/// Level and pan of one strip, ready to be heard.
#[derive(PartialEq)]
pub(super) struct Fader {
    level: Lane,
    pan: Lane,
}

impl Fader {
    pub(super) fn new(arena: &Arena, sequence: &Sequence, strip: Strip) -> Self {
        let entity = strip
            .entity(sequence)
            .and_then(|id| arena.get_by_id(id).ok());
        let lane = |channel| match entity {
            Some(entity) => match curve(entity, channel) {
                Some(curve) => Lane::Moving(curve.clone()),
                None => Lane::Still(still(entity, channel)),
            },
            None => Lane::Still(0.0),
        };
        Self {
            level: lane(LEVEL),
            pan: lane(PAN),
        }
    }

    /// The value of a fader or dial while it is held.
    pub(super) fn hold(&mut self, channel: &str, value: f64) {
        let lane = Lane::Still(clean(channel, Some(value)));
        if channel == PAN {
            self.pan = lane;
        } else {
            self.level = lane;
        }
    }

    /// It changes nothing.
    pub(super) fn open(&self) -> bool {
        matches!((&self.level, &self.pan), (Lane::Still(level), Lane::Still(pan)) if *level == 0.0 && *pan == 0.0)
    }

    /// It lets nothing through, ever.
    pub(super) fn shut(&self) -> bool {
        matches!(self.level, Lane::Still(level) if level <= SILENT)
    }

    fn at(&self, step: u64) -> [f32; 2] {
        let time = Time(
            i64::try_from(step)
                .unwrap_or(i64::MAX)
                .saturating_mul(GRID as i64 * TICK),
        );
        sides(self.level.at(LEVEL, time), self.pan.at(PAN, time))
    }

    /// Turn a stereo block up, down and to the side.
    pub(super) fn apply(&self, at: At<'_>, block: &mut [f32]) {
        if self.open() {
            return;
        }
        let frames = block.as_chunks_mut::<2>().0;
        if let (Lane::Still(level), Lane::Still(pan)) = (&self.level, &self.pan) {
            let gains = sides(*level, *pan);
            for frame in frames {
                frame[0] *= gains[0];
                frame[1] *= gains[1];
            }
            return;
        }
        let mut known = None;
        let mut ends = [[0.0; 2]; 2];
        for (index, frame) in frames.iter_mut().enumerate() {
            let sample = at.sample(index).max(0.0);
            let step = sample as u64 / GRID;
            if known != Some(step) {
                ends = [
                    if known.is_some_and(|known| known + 1 == step) {
                        ends[1]
                    } else {
                        self.at(step)
                    },
                    self.at(step + 1),
                ];
                known = Some(step);
            }
            let part = ((sample - (step * GRID) as f64) / GRID as f64) as f32;
            for side in 0..2 {
                frame[side] *= ends[0][side] + (ends[1][side] - ends[0][side]) * part;
            }
        }
    }
}

/// `true` if `sequence` has an audio track to mix.
#[must_use]
pub fn has_tracks(sequence: &Sequence) -> bool {
    sequence.tracks.iter().any(|track| track.kind == AUDIO)
}

#[cfg(test)]
mod tests;

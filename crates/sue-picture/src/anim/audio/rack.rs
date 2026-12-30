//! Runs the effects of a strip so that any part of the timeline sounds as
//! it does in the whole.
//!
//! Filters, a compressor and a reverb remember what they heard. To keep
//! the mix free of history all the same, the timeline is cut into parts
//! of a fixed length, and each part is worked out from silence, begun
//! long enough before it that the difference cannot be heard. Two parts
//! meet in a short fade. A start in the middle therefore gives the very
//! samples that playing from the first frame gives, and so does an export
//! of a few frames.
//!
//! What was worked out last is kept, for the meters, for the limiter and
//! for the next mixer when a fader moves.

use std::sync::{Arc, Mutex, PoisonError};

use super::effects::{BLOCK, Chain, Effects, Plan};
use super::mix::At;

const STEP: u64 = BLOCK as u64;
/// Behind the newest sample this much is always kept: the limiter reads
/// a chunk of 1.4 s and then looks back over it.
const BEHIND: u64 = 72_000;
/// Kept sound comes in pieces of this many frames, so that a dial that
/// moves does not ask for a little more each time.
const PIECE: u64 = 1 << 16;
/// Frames read at once where a shot plays faster, slower or backwards.
const NEAR: usize = 256;

/// The sound that goes in: fills a silent block of [`BLOCK`] frames from
/// a frame on, and with it the sound the Compressor listens to where that
/// is another one.
pub(super) type Feed<'a> = &'a mut dyn FnMut(u64, &mut [f32], Option<&mut [f32]>);

/// How a plan lies on the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    /// The length of a part.
    length: u64,
    /// How long before its part a chain begins.
    lead: u64,
    /// How much later than it went in the sound comes out.
    late: u64,
}

impl Parts {
    fn new(plan: &Plan) -> Self {
        let lead = plan.settle();
        Self {
            // The chain of the part before is done with its fade when the
            // one of the part after begins, so two chains are enough.
            length: (lead + STEP).max(24_000).next_multiple_of(STEP),
            lead,
            late: plan.late(),
        }
    }

    /// Where the chain of `part` begins.
    fn begin(self, part: u64) -> u64 {
        (part * self.length).saturating_sub(self.lead)
    }

    /// The part whose chain has to run to hear frame `out`, with nothing
    /// known yet.
    fn of(self, out: u64) -> u64 {
        let block = (out + self.late) / STEP * STEP;
        let part = block / self.length;
        // Its first block still has the end of the part before.
        if part > 0 && block == part * self.length {
            part - 1
        } else {
            part
        }
    }

    /// The first frame that is right when only the chain of `part` ran.
    fn clear(self, part: u64) -> u64 {
        if part == 0 {
            0
        } else {
            part * self.length + STEP - self.late
        }
    }
}

/// The effects at work on one stretch of the timeline.
struct Run {
    /// The next block that goes in.
    head: u64,
    /// The first frame that was worked out right.
    from: u64,
    chains: [Chain; 2],
    /// The part each chain is in.
    parts: [Option<u64>; 2],
    /// The newest frames, each at its place on the timeline modulo the
    /// length.
    kept: Vec<[f32; 2]>,
}

impl Run {
    fn new(plan: &Plan, kept: u64) -> Self {
        Self {
            head: 0,
            from: 0,
            chains: [Chain::new(plan), Chain::new(plan)],
            parts: [None; 2],
            kept: vec![[0.0; 2]; kept as usize],
        }
    }

    /// The frame after the last that came out.
    fn done(&self, parts: Parts) -> u64 {
        self.head.saturating_sub(parts.late)
    }

    /// It can go on to frame `out`, or still has it.
    fn reaches(&self, parts: Parts, out: u64) -> bool {
        let oldest = self.done(parts).saturating_sub(self.kept.len() as u64);
        out >= self.from.max(oldest) && self.head >= parts.begin(parts.of(out))
    }

    /// Goes to where frame `out` can be worked out from.
    fn seek(&mut self, parts: Parts, out: u64) {
        let part = parts.of(out);
        self.head = parts.begin(part);
        self.from = parts.clear(part);
        self.parts = [None; 2];
    }

    /// Works out one more block.
    fn step(&mut self, plan: &Plan, parts: Parts, listens: bool, feed: Feed<'_>) {
        let mut sound = [0.0_f32; BLOCK * 2];
        let mut key = [0.0_f32; BLOCK * 2];
        feed(self.head, &mut sound, listens.then_some(&mut key[..]));
        let key = listens.then_some(&key[..]);
        let part = self.head / parts.length;
        let fades = part > 0 && self.head == part * parts.length;
        // The part before while it fades out, this one, and the next one
        // when it is near enough to begin.
        let mut run = |part: u64| {
            let slot = (part % 2) as usize;
            if self.head == parts.begin(part) {
                self.chains[slot].clear(plan);
                self.parts[slot] = Some(part);
            }
            (self.parts[slot] == Some(part)).then(|| {
                let mut out = sound;
                self.chains[slot].run(plan, &mut out, key);
                out
            })
        };
        let old = if fades { run(part - 1) } else { None };
        let new = run(part);
        if self.head >= parts.begin(part + 1) {
            run(part + 1);
        }
        let out = match (old, new) {
            (Some(old), Some(mut new)) => {
                let frames = new.as_chunks_mut::<2>().0.iter_mut();
                for (index, (new, old)) in frames.zip(old.as_chunks::<2>().0).enumerate() {
                    let share = (index + 1) as f32 / BLOCK as f32;
                    for side in 0..2 {
                        new[side] = old[side] + (new[side] - old[side]) * share;
                    }
                }
                new
            }
            (old, new) => new.or(old).unwrap_or([0.0; BLOCK * 2]),
        };
        let length = self.kept.len() as u64;
        for (index, frame) in out.as_chunks::<2>().0.iter().enumerate() {
            if let Some(at) = (self.head + index as u64).checked_sub(parts.late) {
                self.kept[(at % length) as usize] = *frame;
            }
        }
        self.head += STEP;
    }
}

/// Two runs, the one read last first: where two shots of a storyboard
/// play different places of one timeline, each keeps its own.
type Runs = Arc<Mutex<[Option<Box<Run>>; 2]>>;

/// The effects of one strip in a mixer.
pub(super) struct Rack {
    plan: Plan,
    parts: Parts,
    /// The Compressor listens to a sound of its own.
    listens: bool,
    kept: u64,
    runs: Runs,
}

impl Rack {
    /// `None` when the effects change nothing. `after` is how far back the
    /// strips behind this one read when they start somewhere.
    pub(super) fn new(effects: Effects, after: u64) -> Option<Self> {
        let plan = Plan::new(effects)?;
        let parts = Parts::new(&plan);
        Some(Self {
            plan,
            parts,
            listens: false,
            kept: (parts.length + after + BEHIND).next_multiple_of(PIECE),
            runs: Runs::default(),
        })
    }

    /// The Compressor follows another sound than the one it turns down.
    pub(super) fn listening(mut self) -> Self {
        self.listens = self.plan.listens();
        self
    }

    /// How far back of a frame its input is read at most.
    pub(super) fn reads(&self) -> u64 {
        self.parts.length + self.parts.lead + self.parts.late + STEP * 2
    }

    /// This long after its input ends its sound is nothing at all.
    pub(super) fn over(&self) -> u64 {
        self.parts.lead + self.parts.late + STEP * 2
    }

    /// How long its sound can still be heard after its input ended.
    pub(super) fn tail(&self) -> u64 {
        self.plan.tail()
    }

    pub(super) fn effects(&self) -> Effects {
        self.plan.effects
    }

    /// Goes on with what `old` worked out. The caller knows that both hear
    /// the same.
    pub(super) fn share(&mut self, old: &Self) {
        if self.effects() == old.effects() && self.listens == old.listens && self.kept <= old.kept {
            self.kept = old.kept;
            self.runs = Arc::clone(&old.runs);
        }
    }

    /// Fills a stereo block of at most [`BLOCK`] frames.
    pub(super) fn read(&self, at: At<'_>, out: &mut [f32], feed: Feed<'_>) {
        match at {
            At::From(first) => self.block(first, out, feed),
            At::Mapped(_) => self.mapped(at, out, feed),
        }
    }

    fn block(&self, first: u64, out: &mut [f32], feed: Feed<'_>) {
        let mut runs = self.runs.lock().unwrap_or_else(PoisonError::into_inner);
        let parts = self.parts;
        let ready =
            |run: &Option<Box<Run>>| run.as_ref().is_some_and(|run| run.reaches(parts, first));
        if !ready(&runs[0]) {
            runs.swap(0, 1);
            if !ready(&runs[0]) {
                runs[0]
                    .get_or_insert_with(|| Box::new(Run::new(&self.plan, self.kept)))
                    .seek(parts, first);
            }
        }
        let Some(run) = &mut runs[0] else {
            return;
        };
        let end = first + (out.len() / 2) as u64;
        while run.done(parts) < end {
            run.step(&self.plan, parts, self.listens, feed);
        }
        let from = (first % run.kept.len() as u64) as usize;
        let straight = (run.kept.len() - from).min(out.len() / 2);
        let (head, rest) = out.split_at_mut(straight * 2);
        head.copy_from_slice(run.kept[from..from + straight].as_flattened());
        rest.copy_from_slice(run.kept[..rest.len() / 2].as_flattened());
    }

    /// Between two samples in proportion, as a recording is read.
    fn mapped(&self, at: At<'_>, out: &mut [f32], feed: Feed<'_>) {
        let frames = out.len() / 2;
        let back = frames > 1 && at.sample(1) < at.sample(0);
        let mut near = [0.0; NEAR * 2];
        let mut known: Option<u64> = None;
        for (index, frame) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let place = at.sample(index);
            if place < 0.0 {
                *frame = [0.0; 2];
                continue;
            }
            let first = place as u64;
            let held = known.filter(|from| (*from..from + NEAR as u64 - 1).contains(&first));
            let from = held.unwrap_or_else(|| {
                let from = if back {
                    (first + 2).saturating_sub(NEAR as u64)
                } else {
                    first
                };
                self.block(from, &mut near, feed);
                known = Some(from);
                from
            });
            let left = (first - from) as usize * 2;
            let part = (place - first as f64) as f32;
            for side in 0..2 {
                let (a, b) = (near[left + side], near[left + 2 + side]);
                frame[side] = a + (b - a) * part;
            }
        }
    }
}

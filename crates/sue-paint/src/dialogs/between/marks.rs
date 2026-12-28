//! Controls for ordered feature pairs. Inputs in the editor are picture
//! pixels and percentages of the two oriented stroke lengths.
use super::Review;
use sue_picture::anim::between::{Anchor, MAX_ANCHORS, MAX_OFFSET};

const SEPARATION: f32 = 0.001;

pub(super) fn halfway(a: [f32; 2], b: [f32; 2], anchor: &Anchor) -> [f32; 2] {
    std::array::from_fn(|i| (a[i] + b[i]) * 0.5 + anchor.offset[i])
}

// Pick the largest span open on both lines. Subdividing an existing
// correspondence preserves its orientation and never stacks two handles.
pub(super) fn widest(anchors: &[Anchor]) -> Option<f32> {
    let mut previous = [0.; 2];
    let mut best = None;
    let mut room = 2. * SEPARATION;
    for next in anchors.iter().map(|a| [a.from, a.to]).chain([[1.; 2]]) {
        let gap = (next[0] - previous[0]).min(next[1] - previous[1]);
        if gap > room {
            room = gap;
            best = Some((next[0] + previous[0]) * 0.5);
        }
        previous = next;
    }
    best
}

fn seam(point: &Anchor) -> bool {
    point.from == 0. || point.from == 1.
}

pub(super) fn constrained(
    anchors: &[Anchor],
    index: usize,
    mut revised: Anchor,
    closed: bool,
) -> Anchor {
    let prev = index.checked_sub(1).and_then(|i| anchors.get(i));
    let next = anchors.get(index + 1);
    let old = anchors[index];
    let limit = |value: f32, read: fn(&Anchor) -> f32| {
        let low = (prev.map_or(0., read) + SEPARATION).min(read(&old));
        let high = (next.map_or(1., read) - SEPARATION).max(read(&old));
        let bound = |v: f32| v.clamp(0.0001, 0.9999);
        value.clamp(bound(low), bound(high))
    };
    if closed && seam(&old) || (revised.from == old.from && revised.to == old.to) {
        revised.from = old.from;
        revised.to = old.to;
    } else {
        let value = if revised.from != old.from {
            revised.from
        } else {
            revised.to
        };
        if !closed && prev.is_none() && value <= 0. {
            revised.from = 0.;
            revised.to = 0.;
        } else if !closed && next.is_none() && value >= 1. {
            revised.from = 1.;
            revised.to = 1.;
        } else {
            if seam(&old) {
                revised.from = value;
                revised.to = value;
            }
            revised.from = limit(revised.from, |p| p.from);
            revised.to = limit(revised.to, |p| p.to);
        }
    }
    if prev.is_some_and(|p| revised.from - p.from < 0.0001 || revised.to - p.to < 0.0001)
        || next.is_some_and(|p| p.from - revised.from < 0.0001 || p.to - revised.to < 0.0001)
    {
        return old;
    }
    revised.offset = revised
        .offset
        .map(|value| value.clamp(-MAX_OFFSET, MAX_OFFSET));
    revised
}

impl Review {
    pub(super) fn add_at(&mut self, at: f32) -> bool {
        let dot = self.plan.dot_pair(self.pair().from);
        let anchors = &self.pair().anchors;
        let from = if dot {
            0.5
        } else if at < SEPARATION {
            0.
        } else if at > 1. - SEPARATION {
            1.
        } else {
            at
        };
        if let Some(index) = anchors
            .iter()
            .position(|p| dot || (p.from - from).abs() < SEPARATION)
        {
            self.anchor = Some(index);
            return false;
        }
        if anchors.len() >= MAX_ANCHORS {
            return false;
        }
        let index = anchors.partition_point(|a| a.from < from);
        let (to, offset) = self.pair().mapped(from);
        if anchors.iter().any(|p| (p.to - to).abs() < SEPARATION)
            || (from != 0. && from != 1. && !(SEPARATION..=1. - SEPARATION).contains(&to))
        {
            return false;
        }
        let mark = Anchor { from, to, offset };
        let linked = self.plan.loop_pair(self.pair().from) && seam(&mark);
        if linked && anchors.len() + 2 > MAX_ANCHORS {
            self.warning = Some(tr!("between-seam"));
            return false;
        }
        self.remember(false);
        self.warning = None;
        let anchors = &mut self.plan.pairs[self.selected].anchors;
        if linked {
            anchors.insert(0, Anchor::default());
            anchors.push(Anchor {
                from: 1.,
                to: 1.,
                offset: [0., 0.],
            });
            self.anchor = Some(0);
        } else {
            anchors.insert(index, mark);
            self.anchor = Some(index);
        }
        self.card.changed();
        true
    }

    pub(super) fn adjust(&mut self, index: usize, revised: Anchor, save: bool) {
        let anchors = &self.pair().anchors;
        let closed = self.plan.loop_pair(self.pair().from);
        let revised = constrained(anchors, index, revised, closed);
        if revised == anchors[index] {
            return;
        }
        if save {
            self.remember(false);
        }
        let anchors = &mut self.plan.pairs[self.selected].anchors;
        anchors[index] = revised;
        if closed && seam(&revised) {
            for point in anchors.iter_mut().filter(|p| seam(p)) {
                point.offset = revised.offset;
            }
        }
        self.card.changed();
    }

    pub(super) fn remove(&mut self, index: usize) {
        self.remember(false);
        let closed = self.plan.loop_pair(self.pair().from);
        let anchors = &mut self.plan.pairs[self.selected].anchors;
        if closed && seam(&anchors[index]) {
            anchors.retain(|p| !seam(p));
        } else {
            anchors.remove(index);
        }
        self.anchor = anchors.len().checked_sub(1).map(|n| index.min(n));
        self.card.changed();
    }
}

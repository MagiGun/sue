//! Key the controls instead of baking angles. Intervening poses keep the
//! same two bone lengths, including after a timeline speed change.
use super::*;

pub(super) fn read<'a>(
    rest: [Point; 3],
    size: [u32; 2],
    time: Time,
    channel: impl Fn(usize) -> Option<&'a Curve>,
) -> Targets {
    let value = |i| {
        channel(i)
            .and_then(|c| c.sample(time))
            .filter(|x| x.is_finite())
            .unwrap_or(0.)
    };
    let point = |p: Point, start: usize| {
        std::array::from_fn(|i| p[i] + value(start + i).clamp(-8., 8.) * f64::from(size[i]))
    };
    // Even a timeline-wide easing operation must never interpolate a
    // switch or flip the elbow halfway to an artist's next key.
    let flip = channel(FLIP)
        .and_then(|c| {
            let keys = c.keys();
            let i = keys.partition_point(|k| k.time <= time);
            keys.get(i.saturating_sub(1))
        })
        .is_some_and(|key| key.value >= 0.5);
    Targets {
        root: point(rest[0], 0),
        goal: point(rest[2], 2),
        flip,
        twist: value(5).clamp(-3600., 3600.),
    }
}

impl Rig {
    #[must_use]
    pub fn channel_key_count(&self) -> usize {
        self.axes.iter().map(|a| a.curve.keys().len()).sum()
    }

    #[must_use]
    pub fn has_keys(&self) -> bool {
        self.axes.iter().any(|a| !a.curve.keys().is_empty())
    }

    #[must_use]
    pub fn targets(&self, time: Time) -> Targets {
        read(self.rest(), self.size(), time, |i| {
            Some(&self.axes[i].curve)
        })
    }

    #[must_use]
    pub fn times(&self) -> Vec<Time> {
        let mut times: Vec<_> = self
            .axes
            .iter()
            .flat_map(|a| a.curve.keys().iter().map(|k| k.time))
            .collect();
        times.sort_unstable();
        times.dedup();
        times
    }

    #[must_use]
    pub fn ease(&self, time: Time) -> Option<Ease> {
        self.axes
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != FLIP)
            .find_map(|(_, axis)| {
                let keys = axis.curve.keys();
                let i = keys.binary_search_by_key(&time, |k| k.time).ok()?;
                Some(Ease::of(keys[i].interpolation))
            })
    }

    /// The first pose after frame zero adds a neutral starting key. All
    /// coordinates are offsets from the bind, so refinements to the rest
    /// joints or image size carry across existing keys.
    pub fn key(&mut self, time: Time, target: Targets, ease: Ease) -> bool {
        if time < Time::ZERO
            || !self.linked()
            || solve(self.rest(), target, self.max_bend(), self.follow()).is_none()
        {
            return false;
        }
        let size = self.size().map(f64::from);
        let [start, _, end] = self.rest();
        let values = [
            (target.root[0] - start[0]) / size[0],
            (target.root[1] - start[1]) / size[1],
            (target.goal[0] - end[0]) / size[0],
            (target.goal[1] - end[1]) / size[1],
            if target.flip { 1. } else { 0. },
            target.twist,
        ];
        if !values[..4].iter().all(|v| (-8.0..=8.).contains(v)) || target.twist.abs() > 3600. {
            return false;
        }
        for (i, axis) in Arc::make_mut(&mut self.axes).iter_mut().enumerate() {
            let ease = if i == FLIP { Ease::Hold } else { ease };
            if time > Time::ZERO && axis.curve.keys().is_empty() {
                axis.put(Time::ZERO, 0., ease);
            }
            axis.put(time, values[i], ease);
            axis.smooth();
        }
        true
    }

    pub fn set_ease(&mut self, time: Time, ease: Ease) -> bool {
        let mut changed = false;
        for (i, axis) in Arc::make_mut(&mut self.axes).iter_mut().enumerate() {
            if let Some(mut key) = axis.curve.remove(time) {
                let ease = if i == FLIP { Ease::Hold } else { ease };
                changed |= axis.manual.remove(&time) || Ease::of(key.interpolation) != ease;
                key.interpolation = ease.interpolation();
                axis.curve.insert(key);
                axis.smooth();
            }
        }
        changed
    }

    /// Dragging a timing marker must never discard another pose.
    pub fn move_key(&mut self, from: Time, to: Time) -> bool {
        if from == to
            || to < Time::ZERO
            || self.axes.iter().any(|axis| {
                axis.curve
                    .keys()
                    .binary_search_by_key(&to, |k| k.time)
                    .is_ok()
            })
        {
            return false;
        }
        let mut changed = false;
        for axis in Arc::make_mut(&mut self.axes) {
            if axis.move_to(from, to, None) {
                axis.smooth();
                changed = true;
            }
        }
        changed
    }

    pub fn delete_key(&mut self, time: Time) -> bool {
        let mut changed = false;
        for axis in Arc::make_mut(&mut self.axes) {
            if axis.curve.remove(time).is_some() {
                axis.manual.remove(&time);
                axis.smooth();
                changed = true;
            }
        }
        changed
    }
}

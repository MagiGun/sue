//! What each layer of an endless canvas holds, small, for the Layer
//! palette. Painted on a worker thread, one at a time, once the lines have
//! rested for a moment: a line that is drawn waits for none of it.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::{EntityId, JobHandle};
use sue_picture::endless::view::thumbnail;

use super::tiles::{Shared, pool};

/// How long the lines of a layer rest before it is painted again.
const REST: Duration = Duration::from_millis(400);

/// How soon to look for a finished one.
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// Its pixels along each side.
const SIDE: u32 = 72;

/// A texture's version, its size and its pixels.
pub(crate) type Pixels<'a> = (u64, [u32; 2], &'a [u8]);

/// What a layer looks like.
#[derive(Debug, Default)]
struct Thumb {
    /// The state of the layer's lines it shows.
    seen: Option<u64>,
    /// The state they were in at the last look, and since when.
    now: Option<(u64, Instant)>,
    /// Its pixels and what tells them from others; none for an empty one.
    pixels: Option<(u64, Vec<u8>)>,
}

/// Those of one canvas.
#[derive(Debug, Default)]
pub(super) struct Thumbs {
    made: HashMap<EntityId, Thumb>,
    making: Option<(EntityId, u64, JobHandle<Painted>)>,
}

/// What a worker hands back.
#[derive(Debug)]
enum Painted {
    /// The pixels, none of a layer without a line.
    Done(Option<Vec<u8>>),
    /// Something else came first.
    Stopped,
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Thumbs {
    /// Leaves the threads to what is more urgent.
    pub fn stop(&mut self) {
        if let Some((_, _, job)) = self.making.take() {
            job.cancel();
        }
    }

    /// The pixels of `layer` ([`SIDE`] a side) with what tells them from
    /// others, as they were painted last; `None` when it has none. With
    /// `time` it sees to it that they are painted again when they are old.
    /// The other is how soon to come back, if there is more to do.
    pub fn of(
        &mut self,
        layer: EntityId,
        shared: &Arc<Shared>,
        time: bool,
    ) -> (Option<Pixels<'_>>, Option<Duration>) {
        self.take();
        let mut again = None;
        let stamp = shared
            .world
            .try_read()
            .ok()
            .and_then(|world| world.layer_stamp(layer));
        let made = self.made.entry(layer).or_default();
        if let Some(stamp) = stamp
            && made.seen != Some(stamp)
        {
            let since = match made.now {
                Some((was, since)) if was == stamp => since,
                _ => made.now.insert((stamp, Instant::now())).1,
            };
            // The first one is not waited for.
            let left = match made.seen {
                Some(_) => REST.saturating_sub(since.elapsed()),
                None => Duration::ZERO,
            };
            if left.is_zero() && time && self.making.is_none() {
                let shared = Arc::clone(shared);
                let job = pool().spawn("Endless canvas", move |job| {
                    // The interface may want to change the lines meanwhile.
                    let stop = || job.is_cancelled() || shared.wanted.load(Ordering::Relaxed);
                    let pixels = shared.look(|world| thumbnail(world, layer, SIDE, &|_| stop()));
                    if pixels.is_none() && stop() {
                        return Ok(Painted::Stopped);
                    }
                    Ok(Painted::Done(pixels))
                });
                self.making = Some((layer, stamp, job));
            }
            again = Some(left.max(LOOK_AGAIN));
        }
        let pixels = self.made.get(&layer).and_then(|made| made.pixels.as_ref());
        let pixels = pixels.map(|(version, pixels)| (*version, [SIDE; 2], pixels.as_slice()));
        (pixels, again)
    }

    fn take(&mut self) {
        let Some((layer, stamp, job)) = &mut self.making else {
            return;
        };
        let Some(result) = job.try_take() else {
            return;
        };
        let (layer, stamp) = (*layer, *stamp);
        self.making = None;
        let Ok(Painted::Done(pixels)) = result else {
            return;
        };
        let made = self.made.entry(layer).or_default();
        made.seen = Some(stamp);
        made.pixels = pixels.map(|pixels| {
            let mut version = std::collections::hash_map::DefaultHasher::new();
            pixels.hash(&mut version);
            (version.finish(), pixels)
        });
    }
}

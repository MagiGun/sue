//! Raster layers of an endless canvas.
//!
//! A stroke on one goes into the document as a line, as it does on any
//! layer, so it is there the moment the pen lifts. Then it melts
//! ([`sue_picture::endless::melt`]): workers paint the pixels of the cells
//! it is on, and those come into the document in the place of the line.
//! That is the one undo step there is of it. The next stroke does not wait
//! for it; whatever else changes the document finds it done.
//!
//! [`Late`] is what has lifted and is no undo step yet, be it that or a
//! tool that is still at work on lines ([`super::sweep`]). It is done one
//! after the other, so the steps come in the order things were done in.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use sue_core::clock::Instant;
use sue_core::txn::SetProperty;
use sue_core::{Arena, EntityId, JobHandle, ReversibleTransaction};
use sue_picture::endless::melt::{self, Job, Made, TooLarge};
use sue_picture::endless::pace::Bits;
use sue_picture::endless::store::{self, RASTER, is_raster};
use sue_wm::{AppletContext, ArenaEdit};

use super::Plane;
use super::sweep::Sweep;
use super::tiles::pool;
use crate::doc::{self, Edit};
use crate::studio::SuePaint;

/// What lifted and is not an undo step yet.
#[derive(Debug)]
pub(crate) enum Late {
    /// A tool at work on lines.
    Lines(Box<Sweep>),
    /// Lines that become pixels.
    Pixels(Box<Melting>),
    /// It is done, and comes after the ones before it.
    Step(Edit),
}

/// Lines of a raster layer on their way to pixels.
#[derive(Debug)]
pub(crate) struct Melting {
    layer: EntityId,
    label: String,
    /// What is part of the step beside the pixels: the brushes the picture
    /// did not have yet.
    edit: Edit,
    /// The lines and the entities they are in. That they went there is not
    /// part of the step.
    lines: Vec<(EntityId, i64)>,
    /// How many levels further in than their cell they were drawn at.
    finer: u32,
    painting: Option<Painting>,
    tries: u8,
}

/// The cells it is on, being painted.
#[derive(Debug, Default)]
struct Painting {
    left: VecDeque<Job>,
    making: Vec<JobHandle<Option<Made>>>,
    /// The one that is painted between the frames where there are no
    /// threads.
    here: Option<Bits<Option<Made>>>,
    made: Vec<Made>,
    /// One of them came to nothing.
    failed: bool,
}

impl Painting {
    fn of(jobs: Vec<Job>) -> Self {
        Self {
            left: jobs.into(),
            ..Self::default()
        }
    }

    /// Goes on with it `until` then, or until all is painted; `true` when
    /// it is.
    fn go_on(&mut self, until: Option<Instant>) -> bool {
        if pool().threads() == 0 {
            return self.go_on_here(until);
        }
        // Not all of the threads: the tiles in sight need them too.
        let most = match until {
            Some(_) => (pool().threads() / 2).max(1),
            None => usize::MAX,
        };
        let mut making = std::mem::take(&mut self.making);
        making.retain_mut(|job| match job.try_take() {
            Some(made) => {
                self.take(made.ok().flatten());
                false
            }
            None => true,
        });
        while making.len() < most
            && let Some(job) = self.left.pop_front()
        {
            making.push(pool().spawn("Endless canvas", move |cx| {
                Ok(job.run(&|| cx.is_cancelled()))
            }));
        }
        if until.is_none() {
            for job in making.drain(..) {
                self.take(job.wait().ok().flatten());
            }
        }
        self.making = making;
        self.making.is_empty() && self.left.is_empty()
    }

    fn go_on_here(&mut self, until: Option<Instant>) -> bool {
        loop {
            let Some(here) = &mut self.here else {
                let Some(job) = self.left.pop_front() else {
                    return true;
                };
                self.here = Some(Bits::new(async move { job.in_bits(&|| false).await }));
                continue;
            };
            let end = until.unwrap_or_else(|| Instant::now() + Duration::from_secs(1));
            if let Some(made) = here.go_on(end) {
                self.here = None;
                self.take(made);
            }
            if until.is_some_and(|until| Instant::now() >= until) {
                return self.here.is_none() && self.left.is_empty();
            }
        }
    }

    fn take(&mut self, made: Option<Made>) {
        match made {
            Some(made) => self.made.push(made),
            None => self.failed = true,
        }
    }
}

/// The lines by the entities they are in.
fn by_cell(lines: &[(EntityId, i64)]) -> HashMap<EntityId, HashSet<i64>> {
    let mut out: HashMap<EntityId, HashSet<i64>> = HashMap::new();
    for (cell, order) in lines {
        out.entry(*cell).or_default().insert(*order);
    }
    out
}

/// Takes `lines` out of the document again, by their numbers: others may
/// have come and gone beside them meanwhile. Hands back what undoes it.
pub(super) fn take_out(arena: &mut Arena, lines: &[(EntityId, i64)]) -> Option<Edit> {
    let mut gone = Edit::new(String::new());
    for (cell, orders) in by_cell(lines) {
        gone = store::remove(arena, gone, cell, &orders);
    }
    gone.apply(arena).ok()?;
    Some(gone)
}

impl Melting {
    pub(super) fn new(
        layer: EntityId,
        label: String,
        edit: Edit,
        lines: Vec<(EntityId, i64)>,
        finer: u32,
    ) -> Self {
        Self {
            layer,
            label,
            edit,
            lines,
            finer,
            painting: None,
            tries: 0,
        }
    }

    /// Goes on with it `until` then, or until it is done; `true` when it
    /// is.
    fn go_on(&mut self, plane: &mut Plane, arena: &mut Arena, until: Option<Instant>) -> bool {
        /// So often it is begun anew when it came to nothing. Then the
        /// lines stay what they are, which looks the same.
        const TRIES: u8 = 3;
        loop {
            let painting = match &mut self.painting {
                Some(painting) => painting,
                None => {
                    let Ok(world) = plane.shared.world.read() else {
                        return false;
                    };
                    // The lines are not known as they are now: in a while.
                    if !world.is_up_to_date(arena) {
                        return false;
                    }
                    let which = self.lines.iter().map(|(_, order)| *order).collect();
                    let jobs = world.melt(self.layer, Some(&which), self.finer);
                    drop(world);
                    self.painting.insert(Painting::of(jobs))
                }
            };
            if !painting.go_on(until) {
                return false;
            }
            let Some(painting) = self.painting.take() else {
                return true;
            };
            if !painting.failed && self.put(plane, arena, painting.made) {
                return true;
            }
            self.tries += 1;
            if self.tries >= TRIES {
                return true;
            }
        }
    }

    /// The pixels come in the place of the lines. `false` when that cannot
    /// be: then nothing is different.
    fn put(&mut self, plane: &mut Plane, arena: &mut Arena, made: Vec<Made>) -> bool {
        let before = arena.revision();
        let Some(mut gone) = take_out(arena, &self.lines) else {
            return false;
        };
        let Ok((edit, mut cells)) = melt::put(arena, self.layer, &self.label, made) else {
            let _ = gone.revert(arena);
            return false;
        };
        self.edit.push(Box::new(edit));
        cells.extend(by_cell(&self.lines).into_keys());
        let orders: Vec<i64> = self.lines.iter().map(|(_, order)| *order).collect();
        plane.tiles.melted(self.layer, &orders);
        plane.changed(arena, before, self.layer, &cells);
        true
    }
}

impl Late {
    /// Goes on with it `until` then, or until it is done; `true` when it
    /// is.
    pub(super) fn go_on(
        &mut self,
        plane: &mut Plane,
        arena: &mut Arena,
        until: Option<Instant>,
    ) -> bool {
        match self {
            Self::Lines(sweep) => {
                let late = || until.is_some_and(|until| Instant::now() >= until);
                sweep.go_on(plane, arena, &late)
            }
            Self::Pixels(melting) => melting.go_on(plane, arena, until),
            Self::Step(_) => true,
        }
    }

    /// It is done: what it did is a step.
    pub(super) fn keep(self, plane: &mut Plane, cx: &mut AppletContext<'_>) {
        let edit = match self {
            Self::Lines(mut sweep) => {
                sweep.settle(plane, &mut cx.world.arena);
                SuePaint::endless_swept(*sweep, cx);
                return;
            }
            Self::Pixels(melting) => melting.edit,
            Self::Step(edit) => edit,
        };
        if !edit.is_empty() {
            cx.record(ArenaEdit(edit));
        }
    }
}

impl Plane {
    /// `edit` is done and in the document: it is a step, after those that
    /// are not done yet.
    pub(super) fn step(&mut self, edit: Edit, cx: &mut AppletContext<'_>) {
        if edit.is_empty() {
            return;
        }
        if self.late.is_empty() {
            cx.record(ArenaEdit(edit));
        } else {
            self.late.push_back(Late::Step(edit));
        }
    }

    /// Lines that are in the document on a raster layer become pixels as
    /// fine as the view is now, next to what `edit` did one step.
    pub(super) fn melt(
        &mut self,
        layer: EntityId,
        label: &str,
        edit: Edit,
        lines: Vec<(EntityId, i64)>,
        level: i64,
    ) {
        let finer = u32::try_from(self.tiles.level() - level).unwrap_or(0);
        let melting = Melting::new(layer, label.to_owned(), edit, lines, finer);
        self.late.push_back(Late::Pixels(Box::new(melting)));
    }
}

impl SuePaint {
    /// Whether the layer in hand keeps pixels on an endless canvas.
    pub(crate) fn endless_raster(&self, arena: &Arena) -> bool {
        self.layer().is_some_and(|layer| is_raster(arena, layer)) && self.endless(arena)
    }

    /// A new layer over the one in hand, for pixels or for lines.
    pub(crate) fn endless_new_layer(&mut self, raster: bool, cx: &mut AppletContext<'_>) {
        let Some(picture) = self.picture() else {
            return;
        };
        let arena = &cx.world.arena;
        let name = doc::new_layer_name(arena, picture);
        match doc::add_raster_layer(arena, picture, self.layer(), name, None) {
            Ok((new, id)) => {
                let mut edit = Edit::new(tr!("new-layer")).then(new);
                if raster {
                    edit = edit.then(SetProperty::new(id, RASTER, true));
                }
                if Self::apply(cx, edit)
                    && let Some(doc) = self.doc_mut()
                {
                    doc.layer = Some(id);
                }
            }
            Err(error) => cx.fail(error),
        }
    }

    /// Every line of the layer in hand becomes pixels, as one step.
    pub(crate) fn endless_rasterize(&mut self, cx: &mut AppletContext<'_>) {
        let (Some(picture), Some(layer)) = (self.picture(), self.layer()) else {
            return;
        };
        if is_raster(&cx.world.arena, layer) || self.endless_target(cx).is_none() {
            return;
        }
        self.endless_unpick();
        let label = tr!("rasterize");
        // As much as all there is to undo may take.
        let room = sue_platform::undo_memory() as u64;
        self.later(cx, &label.clone(), true, move |arena, stop| {
            let edit = Edit::new(label.clone());
            match melt::rasterize(arena, picture, layer, edit, room, stop) {
                Ok(edit) => Ok(Box::new(move |_: &mut Self, cx: &mut AppletContext<'_>| {
                    if let Some(edit) = edit {
                        Self::apply(cx, edit);
                    }
                })),
                Err(TooLarge { bytes }) => {
                    let size = format!("{:.0}", bytes as f64 / f64::from(1 << 30));
                    Err(tr!("endless-rasterize-too-large", size = size))
                }
            }
        });
    }

    /// Takes away all that is on the raster layer in hand, as one step.
    pub(crate) fn endless_clear(&mut self, label: String, cx: &mut AppletContext<'_>) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        self.finish_sweeping(cx);
        let mut edit = Edit::new(label);
        for cell in store::cells(&cx.world.arena, layer) {
            edit = edit.then(sue_core::txn::DespawnEntity::new(cell));
        }
        if !edit.is_empty() {
            Self::apply(cx, edit);
        }
    }

    /// Whether something that lifted is not an undo step yet.
    pub(crate) fn is_sweeping(&self) -> bool {
        (self.docs.iter())
            .filter_map(|doc| doc.endless.as_ref())
            .any(|plane| !plane.late.is_empty())
    }

    /// Whether a tool that lifted is still at work on lines.
    pub(crate) fn is_at_lines(&self) -> bool {
        let plane = self.doc().and_then(|doc| doc.endless.as_ref());
        plane.is_some_and(|plane| plane.late.iter().any(|late| matches!(late, Late::Lines(_))))
    }

    /// Whatever changes the document next finds done what has lifted.
    pub(crate) fn finish_sweeping(&mut self, cx: &mut AppletContext<'_>) {
        /// How long what comes next waits for the lines to be known at
        /// most.
        const LONGEST: Duration = Duration::from_secs(5);
        for doc in &mut self.docs {
            let Some(plane) = doc.endless.as_mut() else {
                continue;
            };
            while let Some(mut late) = plane.late.pop_front() {
                let began = Instant::now();
                while !late.go_on(plane, &mut cx.world.arena, None) && began.elapsed() < LONGEST {
                    // A worker lets go of the lines as soon as it can.
                    plane.follow(&cx.world.arena, doc.picture);
                    std::thread::yield_now();
                }
                late.keep(plane, cx);
            }
        }
    }
}

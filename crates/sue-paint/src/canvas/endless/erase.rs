//! The erasers that take whole lines, or what lies between two crossings of
//! them, on an endless canvas.
//!
//! Whole lines go as the pen comes over them. For the other one, each line
//! under it is held against those around it, and where very many lie on
//! each other that takes more than a frame has. So a frame does as much of
//! it as there is time for, and what the pen went over waits its turn, also
//! once the pen has lifted. It comes out as if all of it had been done at
//! once, and whatever changes the document next finds it done.

use std::cell::Cell as Slot;
use std::collections::VecDeque;
use std::time::Duration;

use egui::{Pos2, Rect};
use sue_core::clock::Instant;
use sue_core::{Arena, EntityId, ReversibleTransaction};
use sue_picture::endless::cut::Cutting;
use sue_picture::endless::{Cell, store};
use sue_wm::{AppletContext, ArenaEdit};

use super::Plane;
use super::place::SIZE;
use crate::doc::Edit;
use crate::studio::later::hurried;
use crate::studio::{Gesture, SuePaint};
use crate::tools::SubTool;
use crate::vector::Erase;

/// What a frame may take for lines that are cut, and what it may take when
/// nothing is going on beside it.
const TIME: Duration = Duration::from_millis(3);
const ALONE: Duration = Duration::from_millis(8);

/// How long what comes next waits for the lines to be known at most.
const LONGEST: Duration = Duration::from_secs(5);

thread_local! {
    static TIME_OUT: Slot<Option<Duration>> = const { Slot::new(None) };
}

/// Has this thread's interface cut lines for no longer than `time` in a
/// frame from now on: a rehearsal of a full canvas on an almost empty one.
#[doc(hidden)]
pub fn cut_lines_for(time: Option<Duration>) {
    TIME_OUT.set(time);
}

/// A straight way the eraser went, with its width and a pixel of the
/// screen in units of `cell` there.
#[derive(Debug)]
struct Way {
    cell: Cell,
    from: [f64; 2],
    to: [f64; 2],
    radius: f64,
    pixel: f64,
    /// How many places on it are looked at, and were.
    places: u32,
    done: u32,
}

impl Way {
    fn new(cell: Cell, [from, to]: [[f64; 2]; 2], [radius, pixel]: [f64; 2]) -> Self {
        /// As many at most.
        const MOST: f64 = 200.0;
        let long = (to[0] - from[0]).hypot(to[1] - from[1]);
        Self {
            places: (long / (radius * 0.5)).ceil().clamp(1.0, MOST) as u32,
            done: 0,
            cell,
            from,
            to,
            radius,
            pixel,
        }
    }

    /// The next place on it.
    fn at(&self) -> [f64; 2] {
        let t = f64::from(self.done + 1) / f64::from(self.places);
        [0, 1].map(|axis| self.from[axis] + (self.to[axis] - self.from[axis]) * t)
    }
}

/// The eraser on its way over lines.
#[derive(Debug)]
pub(crate) struct Erased {
    layer: EntityId,
    /// Where it was last, in units of `cell`, and half its width there.
    cell: Cell,
    last: [f64; 2],
    radius: f64,
    label: String,
    /// It takes whole lines, or else what lies between two crossings.
    whole: bool,
    /// It came over a filled shape, which has no crossings.
    filled: bool,
    /// What it took away so far.
    edit: Edit,
    /// Where it went and nothing is cut yet, and how far the work is at the
    /// first place there, with the document it is of.
    ways: VecDeque<Way>,
    at: Option<(u64, Cutting)>,
}

impl Erased {
    /// Puts back what it took away.
    pub(in crate::canvas) fn put_back(mut self, arena: &mut Arena) {
        // The lines it took are its own to give back: nothing came
        // between.
        let _ = self.edit.revert(arena);
    }

    /// What `edit` did is part of it.
    fn took(&mut self, edit: Edit) {
        let whole = std::mem::replace(&mut self.edit, Edit::new(String::new()));
        self.edit = whole.then(edit);
    }

    /// Cuts the lines along the way it went until `late` says so, some of
    /// them at least; `true` when there is nothing left to do.
    fn go_on(&mut self, plane: &mut Plane, arena: &mut Arena, late: &dyn Fn() -> bool) -> bool {
        while let Some(way) = self.ways.front_mut() {
            let revision = arena.revision();
            let known = self.at.take().filter(|(of, _)| *of == revision);
            let cut = {
                let Ok(world) = plane.shared.world.read() else {
                    return false;
                };
                // The lines are not known as they are now: in a while.
                if !world.is_up_to_date(arena) {
                    return false;
                }
                let mut cutting = known.map_or_else(
                    || {
                        let sizes = [way.radius, way.pixel];
                        Cutting::new(&world, self.layer, &way.cell, way.at(), sizes)
                    },
                    |(_, cutting)| cutting,
                );
                if !cutting.go_on(&world, late) {
                    self.at = Some((revision, cutting));
                    return false;
                }
                let cut = cutting.done();
                self.filled |= cut.filled;
                (!cut.gone.is_empty()).then(|| {
                    let edit = Edit::new(self.label.clone());
                    world.exchange(arena, edit, self.layer, &cut.gone, &cut.left)
                })
            };
            way.done += 1;
            if way.done == way.places {
                self.ways.pop_front();
            }
            if let Some((mut edit, cells)) = cut
                && edit.apply(arena).is_ok()
            {
                self.took(edit);
                plane.changed(arena, revision, self.layer, &cells);
            }
            if late() {
                break;
            }
        }
        self.ways.is_empty()
    }
}

impl SuePaint {
    /// The eraser that takes whole lines, or them up to an intersection,
    /// pressed at `pos`.
    pub(in crate::canvas) fn endless_erase_press(
        &mut self,
        pos: Pos2,
        sub: &SubTool,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(layer) = self.endless_target(cx) else {
            return;
        };
        let Some(place) = self.endless_place() else {
            return;
        };
        let at = place.view.to_picture(viewport, SIZE, pos);
        let label = crate::localize(&sub.name);
        self.gesture = Some(Gesture::EndlessErase(Box::new(Erased {
            layer,
            last: [at.x, at.y].map(f64::from),
            radius: f64::from(sub.tip.size.max(1.0)) * 0.5 / f64::from(place.view.zoom),
            cell: place.cell,
            edit: Edit::new(label.clone()),
            label,
            whole: Erase::of(sub.kind) == Erase::Whole,
            filled: false,
            ways: VecDeque::new(),
            at: None,
        })));
        self.endless_erase_drag(pos, viewport, cx);
    }

    /// It went on to `pos`: every line it touched is gone, or what it
    /// touched of them soon.
    pub(in crate::canvas) fn endless_erase_drag(
        &mut self,
        pos: Pos2,
        viewport: Rect,
        cx: &mut AppletContext<'_>,
    ) {
        let Some(place) = self.endless_place() else {
            return;
        };
        let (Some(Gesture::EndlessErase(erased)), Some(plane)) = (
            self.gesture.as_mut(),
            self.docs
                .get_mut(self.active)
                .and_then(|doc| doc.endless.as_mut()),
        ) else {
            return;
        };
        // The view may have gone on to another cell.
        let mut last = erased.last;
        if let Some(map) = erased.cell.map(&place.cell) {
            last = map.at(last);
            erased.radius *= map.scale;
        }
        erased.cell = place.cell.clone();
        let to = place.view.to_picture(viewport, SIZE, pos);
        let to = [to.x, to.y].map(f64::from);
        if !erased.whole {
            erased.last = to;
            let sizes = [erased.radius, 1.0 / f64::from(place.view.zoom)];
            let way = Way::new(place.cell, [last, to], sizes);
            erased.ways.push_back(way);
            return;
        }
        let hit = plane.touched(
            &cx.world.arena,
            erased.layer,
            &place.cell,
            [last, to],
            erased.radius,
        );
        // Not looked at yet: the next step starts from the same place.
        let Some(hit) = hit else {
            erased.last = last;
            return;
        };
        erased.last = to;
        for (cell, orders) in hit {
            let mut edit = store::remove(
                &cx.world.arena,
                Edit::new(erased.label.clone()),
                cell,
                &orders,
            );
            let before = cx.world.arena.revision();
            if edit.apply(&mut cx.world.arena).is_err() {
                continue;
            }
            erased.took(edit);
            plane.changed(&cx.world.arena, before, erased.layer, &[cell]);
        }
    }

    /// It lifted: what it took away is one undo step, as soon as all of it
    /// is done.
    pub(in crate::canvas) fn endless_erase_release(
        &mut self,
        erased: Erased,
        cx: &mut AppletContext<'_>,
    ) {
        let plane = self.doc_mut().and_then(|doc| doc.endless.as_mut());
        match plane.filter(|_| !erased.whole) {
            Some(plane) => plane.erasing.push_back(erased),
            None => Self::endless_erased(erased, cx),
        }
    }

    fn endless_erased(erased: Erased, cx: &mut AppletContext<'_>) {
        if !erased.edit.is_empty() {
            cx.record(ArenaEdit(erased.edit));
        } else if erased.filled && !erased.whole {
            cx.notify(tr!("endless-erase-filled"));
        }
    }

    /// A frame's share of what erasers still have to cut; `true` when there
    /// is more.
    pub(super) fn endless_erase_frame(
        &mut self,
        picture: EntityId,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let Some(plane) = self
            .docs
            .get_mut(self.active)
            .and_then(|doc| doc.endless.as_mut())
        else {
            return false;
        };
        let alone = self.gesture.is_none();
        let held = match &mut self.gesture {
            Some(Gesture::EndlessErase(erased)) if !erased.ways.is_empty() => Some(erased),
            _ => None,
        };
        if plane.erasing.is_empty() && held.is_none() {
            return false;
        }
        if !plane.follow(&cx.world.arena, picture) {
            return true;
        }
        let began = Instant::now();
        let time = if alone { ALONE } else { TIME };
        let time = TIME_OUT.get().or_else(|| (!hurried()).then_some(time));
        let late = || time.is_some_and(|time| began.elapsed() >= time);
        // The ones that lifted first.
        while let Some(mut erased) = plane.erasing.pop_front() {
            if !erased.go_on(plane, &mut cx.world.arena, &late) {
                plane.erasing.push_front(erased);
                return true;
            }
            Self::endless_erased(erased, cx);
        }
        held.is_some_and(|erased| !erased.go_on(plane, &mut cx.world.arena, &late))
    }

    /// Whether an eraser that lifted is still at work.
    pub(crate) fn is_erasing(&self) -> bool {
        (self.docs.iter())
            .filter_map(|doc| doc.endless.as_ref())
            .any(|plane| !plane.erasing.is_empty())
    }

    /// Whatever changes the document next finds done what an eraser that
    /// lifted went over.
    pub(crate) fn finish_erasing(&mut self, cx: &mut AppletContext<'_>) {
        for doc in &mut self.docs {
            let Some(plane) = doc.endless.as_mut() else {
                continue;
            };
            while let Some(mut erased) = plane.erasing.pop_front() {
                let began = Instant::now();
                while !erased.go_on(plane, &mut cx.world.arena, &|| false)
                    && began.elapsed() < LONGEST
                {
                    // A worker lets go of the lines as soon as it can.
                    plane.follow(&cx.world.arena, doc.picture);
                    std::thread::yield_now();
                }
                Self::endless_erased(erased, cx);
            }
        }
    }
}

//! Picked lines of an endless canvas in other colors, of another width or
//! with another brush, as Tool Property asks. They show so on their own
//! while a control is dragged, made by a worker however many they are, and
//! become so as one step when it is let go.

use std::sync::Arc;

use sue_core::{Arena, EntityId, JobHandle};
use sue_picture::endless::pick::{Placed, replace, thinner};
use sue_picture::endless::restyle::{Restyle, Size, widest};
use sue_picture::endless::{Cell, Change, Line, World};
use sue_wm::AppletContext;

use super::pick::Picked;
use super::tiles::{let_go, pool};
use crate::doc::Edit;
use crate::studio::SuePaint;

/// How picked lines are to look while nothing is kept of it.
#[derive(Clone, Debug)]
enum Look {
    /// As Tool Property asks.
    Other(Restyle),
    /// So many times as thin, as they are while their box is scaled and
    /// they are to stay as thick as they are.
    Thinner(f64),
}

impl Look {
    fn of(&self, lines: &[Placed]) -> Vec<Placed> {
        let arcs = |(home, line): (Cell, Line)| (Arc::new(home), Arc::new(line));
        match self {
            Self::Other(restyle) => restyle.of(lines).into_iter().map(arcs).collect(),
            Self::Thinner(by) => lines
                .iter()
                .map(|(home, line)| (Arc::clone(home), Arc::new(thinner(line, *by))))
                .collect(),
        }
    }
}

/// Whether both ask for the same.
fn same(a: &Restyle, b: &Restyle) -> bool {
    let brush = match (&a.brush, &b.brush) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    };
    brush && a.main == b.main && a.sub == b.sub && a.opacity == b.opacity && a.size == b.size
}

/// What is asked of the picked lines and not done yet.
#[derive(Debug)]
pub(super) struct Restyling {
    /// All that was asked since they were read, for the rows that show it.
    asked: Option<Restyle>,
    /// What is to be shown next.
    next: Option<Look>,
    /// What is to be kept, once the lines are known as they are.
    keep: Option<Restyle>,
    making: Option<JobHandle<World>>,
    /// They show other than the document has them, and nothing is kept of
    /// that yet.
    pub shows: bool,
    /// The lines on their own were asked to look other than they are.
    other: bool,
    /// How many times as wide the lines are to be by what is being kept.
    grown: f64,
}

impl Default for Restyling {
    fn default() -> Self {
        Self {
            asked: None,
            next: None,
            keep: None,
            making: None,
            shows: false,
            other: false,
            grown: 1.0,
        }
    }
}

impl Restyling {
    /// Lines were read, `same` when they are the ones there were, as they
    /// are now: what was made of them as they were is of no use.
    pub fn read(&mut self, same: bool) {
        let (keep, grown) = (self.keep.take(), self.grown);
        self.stop();
        if let Some(mut keep) = keep.filter(|_| same) {
            // Asked while the last was being kept, of the lines before it.
            if let Some(Size::Times(times)) = &mut keep.size {
                *times /= grown;
            }
            self.asked = Some(keep.clone());
            self.next = Some(Look::Other(keep.clone()));
            self.keep = Some(keep);
            (self.shows, self.other) = (true, true);
        }
    }

    /// Nothing is picked any more.
    pub fn stop(&mut self) {
        if let Some(making) = self.making.take() {
            making.cancel();
        }
        *self = Self::default();
    }

    fn is_idle(&self) -> bool {
        self.next.is_none() && self.keep.is_none() && self.making.is_none() && !self.shows
    }
}

/// What the rows of Tool Property show of the picked lines: the first of
/// them, as it is or was asked to be.
pub(crate) struct PickedLook {
    pub count: usize,
    pub color: [f32; 3],
    /// The sub color, when its brush can lay one.
    pub sub: Option<[f32; 3]>,
    pub opacity: f32,
    /// How many pixels of the screen it is wide at its widest, in the
    /// view as it is.
    pub size: Option<f64>,
    /// The name of its brush, when that is more than an even round tip.
    pub brush: Option<String>,
}

impl Picked {
    /// Shows its lines as `look` says, as soon as they are made.
    fn show(&mut self, look: Look) {
        self.restyling.next = Some(look);
        self.restyling.shows = true;
        self.restyling.other = true;
    }

    /// Takes in what a worker made and hands it the next thing to do.
    fn style(&mut self) {
        let Some(pick) = self.pick.as_deref_mut() else {
            return;
        };
        let work = &mut self.restyling;
        if let Some(making) = &mut work.making
            && let Some(made) = making.try_take()
        {
            work.making = None;
            if let Ok(made) = made
                && let Ok(mut world) = pick.alone.world.write()
            {
                let gone = world.replaced(made);
                pick.look = world.stamp();
                drop(world);
                let_go(gone);
                let all = Change {
                    all: true,
                    ..Change::default()
                };
                pick.tiles.follow(&all, pick.look);
                pick.up |= work.shows;
            }
        }
        if work.making.is_none()
            && let Some(look) = work.next.take()
        {
            let (lines, style) = (Arc::clone(&pick.lines), pick.style);
            work.making = Some(pool().spawn("Endless canvas", move |_| {
                Ok(World::alone(&look.of(&lines), style))
            }));
        }
    }
}

impl SuePaint {
    fn endless_picked_mut(&mut self) -> Option<&mut Picked> {
        Some(&mut self.doc_mut()?.endless.as_mut()?.picked)
    }

    /// What Tool Property shows of the picked lines; `None` when none are.
    pub(crate) fn endless_picked_look(&self) -> Option<PickedLook> {
        if !self.endless_has_pick() {
            return None;
        }
        let place = self.endless_place()?;
        let picked = &self.doc()?.endless.as_ref()?.picked;
        let pick = picked.pick.as_deref()?;
        let inks = || pick.lines.iter().filter(|(_, line)| !line.kind.erases());
        let (_, first) = inks().next()?;
        let asked = picked.restyling.asked.clone().unwrap_or_default();
        // A filled shape has no width.
        let wide = inks().find(|(_, line)| !line.kind.is_filled());
        let size = wide.and_then(|(home, line)| {
            let pixels = home.map(&place.cell)?.scale * f64::from(place.view.zoom);
            Some(widest(line) * pixels)
        });
        let size = match &asked.size {
            None => size,
            Some(Size::Times(times)) => size.map(|size| size * times),
            Some(Size::Wide(cell, wide)) => cell
                .map(&place.cell)
                .map(|map| wide * map.scale * f64::from(place.view.zoom)),
        };
        let brushed = first.brushed.as_ref();
        let name = |brush: &crate::vector::LineBrush| brush.preset.name.clone();
        Some(PickedLook {
            count: pick.count,
            color: asked.main.unwrap_or(first.color),
            sub: brushed.map(|brushed| asked.sub.unwrap_or(brushed.sub)),
            opacity: asked.opacity.unwrap_or(first.opacity),
            size,
            brush: asked
                .brush
                .as_ref()
                .map(|brush| name(brush))
                .or_else(|| brushed.and_then(|brushed| Some(name(brushed.brush.brush()?)))),
        })
    }

    /// The width that makes the picked lines `size` pixels of the screen
    /// wide in the view as it is: each of them, or the first one and the
    /// others in proportion.
    pub(crate) fn endless_size(&self, size: f64, in_proportion: bool) -> Option<Size> {
        let place = self.endless_place()?;
        let zoom = f64::from(place.view.zoom);
        if !in_proportion {
            return Some(Size::Wide(place.cell, size / zoom));
        }
        let pick = self.doc()?.endless.as_ref()?.picked.pick.as_deref()?;
        let (home, line) =
            (pick.lines.iter()).find(|(_, line)| !line.kind.erases() && !line.kind.is_filled())?;
        let now = widest(line) * home.map(&place.cell)?.scale * zoom;
        (now > 0.0).then(|| Size::Times(size / now))
    }

    /// Tool Property asks the picked lines to look like `restyle`: they
    /// show so, and are so from then on when it is to be kept.
    pub(crate) fn endless_restyle(&mut self, restyle: Restyle, keep: bool) {
        let Some(picked) = self.endless_picked_mut() else {
            return;
        };
        let work = &mut picked.restyling;
        let was = work.asked.take().unwrap_or_default();
        let asked = was.clone().then(restyle.clone());
        // A slider that is held still says each frame that it changed, by
        // less than it shows. Made anew each time, the lines would never
        // be there.
        let shown = work.shows && same(&was, &asked);
        work.asked = Some(asked.clone());
        if keep {
            let before = work.keep.take().unwrap_or_default();
            work.keep = Some(before.then(restyle));
        }
        if !shown {
            picked.show(Look::Other(asked));
        }
    }

    /// The box of the picked lines is `scale` times as large as it was
    /// while they are to stay as thick as they are.
    pub(super) fn endless_show_thinner(&mut self, scale: f64) {
        if scale > 0.0
            && let Some(picked) = self.endless_picked_mut()
        {
            picked.show(Look::Thinner(scale));
        }
    }

    /// Nothing of what shows is to be kept, or it is being kept.
    pub(super) fn endless_shown_no_more(&mut self) {
        if let Some(picked) = self.endless_picked_mut() {
            picked.restyling.next = None;
            picked.restyling.shows = false;
        }
    }

    /// Every frame: what was asked of the picked lines is shown, and kept
    /// when it is to be and the lines are known as they are now (`whole`).
    /// `down` is whether a control may still be held. `true` when there is
    /// more to come.
    pub(super) fn endless_restyle_frame(
        &mut self,
        whole: bool,
        down: bool,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        let busy = self.has_later();
        let held = down || self.gesture.is_some();
        let Some(plane) = self.doc_mut().and_then(|doc| doc.endless.as_mut()) else {
            return false;
        };
        if plane.picked.pick.is_none() {
            plane.picked.restyling.stop();
            return false;
        }
        let work = &plane.picked.restyling;
        if work.is_idle() && work.asked.is_none() && !work.other {
            return false;
        }
        plane.picked.style();
        let fresh = whole && !busy && plane.picked.reading.is_none() && plane.pick_is_as_it_is();
        if let Some(restyle) = plane.picked.restyling.keep.clone()
            && fresh
        {
            plane.picked.restyling.keep = None;
            plane.picked.restyling.grown = match restyle.size {
                Some(Size::Times(times)) => times,
                _ => 1.0,
            };
            self.endless_keep_restyled(restyle, cx);
            self.endless_shown_no_more();
            return true;
        }
        let work = &mut plane.picked.restyling;
        if work.shows && !held && work.keep.is_none() {
            // Whatever held it is gone.
            work.shows = false;
            work.next = None;
        }
        if work.is_idle() && fresh && plane.picked.pick.as_deref().is_some_and(|pick| !pick.up) {
            // Nothing came of it. The next drag finds them as they are.
            work.asked = None;
            work.grown = 1.0;
            if std::mem::take(&mut work.other) {
                work.next = Some(Look::Other(Restyle::default()));
            }
        }
        true
    }

    /// The picked lines are like `restyle` from now on, as one step.
    fn endless_keep_restyled(&mut self, restyle: Restyle, cx: &mut AppletContext<'_>) {
        if self.endless_target(cx).is_none() {
            return;
        }
        let Some(pick) = self
            .doc()
            .and_then(|doc| doc.endless.as_ref())
            .and_then(|plane| plane.picked.pick.as_deref())
        else {
            return;
        };
        let (layer, numbers, lines): (EntityId, _, _) = (
            pick.layer,
            Arc::clone(&pick.numbers),
            Arc::clone(&pick.lines),
        );
        let label = tr!("line-style");
        self.later(cx, &label.clone(), true, move |arena: &Arena, _| {
            let made = restyle.of(&lines);
            if !made.iter().all(|(_, line)| line.is_whole()) {
                return Err(tr!("endless-too-large"));
            }
            let same = made.iter().zip(lines.iter()).all(|(a, b)| a.1 == *b.1);
            if same {
                // A control that came back to where it was.
                return Ok(Box::new(|_: &mut Self, _: &mut AppletContext<'_>| {}));
            }
            let edit = replace(arena, Edit::new(label.clone()), layer, &numbers, &made);
            Ok(Self::kept(Some(edit), label.clone()))
        });
    }
}

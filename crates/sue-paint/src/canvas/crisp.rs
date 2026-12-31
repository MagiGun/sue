//! Sharp vector lines: closer than 100 %, the lines of vector layers show
//! as fine as the screen, not as blocks of pixels, with everything else in
//! the picture over and under them (see [`crate::composite::Crisp`]).
//!
//! It never holds up a frame. Once the view and the picture have rested
//! for a moment, the tiles of the picture on screen are copied a few at a
//! time and painted on worker threads, and each shows when it is done. A
//! tile knows what the picture showed where it was made, and the graphics
//! card leaves out every pixel that shows something else by now, so what
//! is drawn, undone or previewed over a tile is seen at once, and the
//! lines around it stay as sharp as they are until the tile is made again.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use egui::{Rect, Shape, Ui};
use sue_core::clock::Instant;
use sue_core::{Arena, JobHandle, JobPool};
use sue_platform::{FinerPart, FinerView};
use sue_wm::AppletContext;

use super::view::on_screen;
use crate::composite::{Compositor, Crisp, CrispLayers};
use crate::studio::{Doc, SuePaint};
use crate::view::View;

/// The setting that shows vector lines as sharp as the screen (View,
/// Sharp Vector Lines).
pub(crate) const SHARP_LINES: &str = "sue_paint.sharp_vector_lines";

/// How long the view and the picture rest, in seconds, before tiles are
/// made.
const REST: f64 = 0.1;

/// What a frame may take to copy what tiles need.
const HOLDING: Duration = Duration::from_millis(2);

/// How soon to look for finished tiles while some are being made.
const LOOK_AGAIN: Duration = Duration::from_millis(25);

/// The memory the tiles of all open pictures may take. They keep only the
/// pixels with something finer, so a full screen takes a few megabytes.
const MEMORY: usize = 128 << 20;

/// The finest a tile is painted: 16 pixels for each of the picture.
const FINEST: f32 = 16.0;

/// The threads tiles are painted on: some of the cores, at least one of
/// them left to the interface and one to the brush. None in the browser.
fn pool() -> &'static JobPool {
    static POOL: OnceLock<JobPool> = OnceLock::new();
    POOL.get_or_init(|| JobPool::new((sue_core::cores().saturating_sub(1) / 2).clamp(1, 4)))
}

/// A tile of a picture: how many times as fine as its pixels, and its
/// column and row among the tiles of that size.
type Key = (u32, [u32; 2]);

/// The picture pixels tile `key` covers, `[x0, y0, x1, y1]`.
fn core((scale, [column, row]): Key, size: [u32; 2]) -> [u32; 4] {
    let side = CrispLayers::side(scale);
    [
        column * side,
        row * side,
        ((column + 1) * side).min(size[0]),
        ((row + 1) * side).min(size[1]),
    ]
}

/// A tile that was made.
#[derive(Debug)]
struct Tile {
    /// What the picture showed there (see [`CrispLayers::stamp`]).
    stamp: u64,
    /// `None` where nothing is finer than the picture.
    crisp: Option<Crisp>,
    /// Tells it from every other tile on the graphics card.
    id: u64,
    /// When it was last on screen, counted in drawings.
    used: u64,
}

impl Tile {
    /// The memory it takes.
    fn bytes(&self) -> usize {
        size_of::<(Key, Self)>() + self.crisp.as_ref().map_or(0, Crisp::bytes)
    }
}

/// A tile being made.
#[derive(Debug)]
struct Making {
    key: Key,
    stamp: u64,
    job: JobHandle<Crisp>,
}

/// What a view of a picture shows, to tell when it rests.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shown {
    view: View,
    viewport: Rect,
    size: [u32; 2],
    pixels_per_point: f32,
    /// What the picture is, by its versions.
    picture: [u64; 2],
}

/// The sharp tiles of one open picture.
#[derive(Debug, Default)]
pub(crate) struct Tiles {
    tiles: HashMap<Key, Tile>,
    making: Vec<Making>,
    /// What the last frame showed, and since when (in seconds) nothing
    /// about it changed.
    shown: Option<(Shown, f64)>,
    /// Every tile on screen is there or being made.
    asked: bool,
    /// The scale of the tiles shown until those of the view's own are
    /// there.
    before: Option<u32>,
    /// The scale of the view.
    scale: u32,
}

impl Drop for Tiles {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Counts the tiles made and the times some are drawn.
fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Tiles {
    /// Gives up what is being made.
    fn stop(&mut self) {
        for making in self.making.drain(..) {
            making.job.cancel();
        }
        self.asked = false;
    }

    /// Lets go of all of it.
    fn clear(&mut self) {
        if self.shown.is_some() {
            self.stop();
            *self = Self::default();
        }
    }

    /// The memory its tiles take.
    fn bytes(&self) -> usize {
        self.tiles.values().map(Tile::bytes).sum()
    }

    /// Takes what is done; `true` when there was any.
    fn take(&mut self) -> bool {
        let mut any = false;
        let tiles = &mut self.tiles;
        self.making.retain_mut(|making| {
            let Some(done) = making.job.try_take() else {
                return true;
            };
            // One that failed shows as the picture has it.
            let crisp = done.ok().filter(|crisp| !crisp.is_empty());
            any = true;
            tiles.insert(
                making.key,
                Tile {
                    stamp: making.stamp,
                    crisp,
                    id: next(),
                    used: next(),
                },
            );
            false
        });
        any
    }

    /// Copies what the tiles `wanted` need that are not there as the
    /// picture is now, and has them painted, as far as the time of a frame
    /// and the threads go.
    fn ask(&mut self, compositor: &mut Compositor, arena: &Arena, wanted: &[Key]) {
        let started = Instant::now();
        let Some(layers) = compositor.crisp(arena) else {
            // No vector layer shows: nothing is finer anywhere.
            self.stop();
            self.tiles.clear();
            self.asked = true;
            return;
        };
        let most = pool().threads() * 4;
        for key in wanted {
            let core = core(*key, layers.size());
            let stamp = layers.stamp(core);
            if self.tiles.get(key).is_some_and(|tile| tile.stamp == stamp)
                || self
                    .making
                    .iter()
                    .any(|making| making.key == *key && making.stamp == stamp)
            {
                continue;
            }
            if self.making.len() >= most || started.elapsed() > HOLDING {
                return;
            }
            let Some(part) = layers.hold(core, key.0) else {
                self.tiles.insert(
                    *key,
                    Tile {
                        stamp,
                        crisp: None,
                        id: next(),
                        used: next(),
                    },
                );
                continue;
            };
            self.making.push(Making {
                key: *key,
                stamp,
                job: pool().spawn("Sharp lines", move |job| {
                    part.render(&|| job.is_cancelled()).ok_or_else(String::new)
                }),
            });
        }
        self.asked = true;
    }
}

/// The tiles of `scale` that are on screen, the ones nearest its middle
/// first.
fn on_view(shown: &Shown, scale: u32) -> Vec<Key> {
    let [x0, y0, x1, y1] = on_screen(
        &shown.view,
        shown.viewport,
        shown.size,
        shown.pixels_per_point,
    )
    .0;
    if x0 >= x1 || y0 >= y1 {
        return Vec::new();
    }
    let side = CrispLayers::side(scale);
    let mut out = Vec::new();
    for row in y0 / side..=(y1 - 1) / side {
        for column in x0 / side..=(x1 - 1) / side {
            let key = (scale, [column, row]);
            let [x0, y0, x1, y1] = core(key, shown.size).map(|v| v as f32);
            let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
                .map(|at| shown.view.to_screen(shown.viewport, shown.size, at.into()));
            // A turned view shows less than the box around it.
            let around = Rect::from_points(&corners);
            if around.intersects(shown.viewport) {
                let far = around.center().distance_sq(shown.viewport.center());
                out.push((far, key));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, key)| key).collect()
}

/// How the current picture is on the screen.
pub(super) struct Drawn {
    /// Its texture.
    pub texture: egui::TextureId,
    /// Where in it the picture's first pixel is.
    pub origin: u32,
    /// It is shown in full detail, and nothing is being drawn on it.
    pub still: bool,
}

impl Drawn {
    /// All of the picture in `texture`.
    pub fn whole(texture: egui::TextureId) -> Self {
        Self {
            texture,
            origin: 0,
            still: true,
        }
    }
}

impl SuePaint {
    /// The sharp lines over the current picture, just added to the screen
    /// as `drawn`; makes the ones that are missing once the view rests.
    pub(super) fn sharp_lines(
        &mut self,
        ui: &Ui,
        viewport: Rect,
        size: [u32; 2],
        drawn: &Drawn,
        cx: &mut AppletContext<'_>,
    ) -> Option<Shape> {
        let still =
            drawn.still && self.gesture.is_none() && !ui.input(|input| input.pointer.any_down());
        let plain = !self.proof_on && self.cover >= 1.0;
        let on = cx.rice().get_bool(SHARP_LINES).unwrap_or(true)
            && cx.textures.draws_finer()
            && pool().threads() > 0;
        let pixels_per_point = ui.ctx().pixels_per_point();
        let doc = self.docs.get_mut(self.active)?;
        if !on {
            doc.sharp.clear();
            return None;
        }
        let closer = doc.view.zoom * pixels_per_point;
        if closer <= 1.0 || !plain || doc.playing.is_some() {
            doc.sharp.stop();
            return None;
        }
        let shown = Shown {
            view: doc.view,
            viewport,
            size,
            pixels_per_point,
            picture: [cx.world.arena.revision(), doc.compositor.display().2],
        };
        // A hair more than a whole number is that number.
        let scale = (closer - 1e-3).ceil().clamp(2.0, FINEST) as u32;
        let wanted = on_view(&shown, scale);
        let came = doc.follow(&cx.world.arena, shown, scale, &wanted, still, ui);
        let (shape, more) = doc.sharp.shape(&shown, scale, &wanted, drawn, cx);
        if more {
            ui.ctx().request_repaint();
        }
        if came {
            self.trim_sharp();
        }
        shape
    }

    /// Lets the tiles go that were on screen the longest ago while those
    /// of all pictures take more memory than they may.
    fn trim_sharp(&mut self) {
        let mut bytes: usize = self.docs.iter().map(|doc| doc.sharp.bytes()).sum();
        if bytes <= MEMORY {
            return;
        }
        let mut all: Vec<(u64, usize, Key, usize)> = Vec::new();
        for (index, doc) in self.docs.iter().enumerate() {
            let tiles = doc.sharp.tiles.iter();
            all.extend(tiles.map(|(key, tile)| (tile.used, index, *key, tile.bytes())));
        }
        all.sort_unstable();
        for (_, index, key, size) in all {
            if bytes <= MEMORY {
                break;
            }
            self.docs[index].sharp.tiles.remove(&key);
            bytes = bytes.saturating_sub(size);
        }
    }
}

impl Doc {
    /// Follows what the screen shows (`shown`, with the tiles `wanted` of
    /// `scale`): gives up what is not wanted any more, takes what is done
    /// and asks for what is missing once all has rested. `true` when a
    /// tile came in.
    fn follow(
        &mut self,
        arena: &Arena,
        shown: Shown,
        scale: u32,
        wanted: &[Key],
        still: bool,
        ui: &Ui,
    ) -> bool {
        let now = ui.input(|input| input.time);
        let sharp = &mut self.sharp;
        if sharp.scale != scale {
            // Those of the last zoom show until the new ones are there.
            let had = std::mem::replace(&mut sharp.scale, scale);
            let any = |(key, tile): (&Key, &Tile)| key.0 == had && tile.crisp.is_some();
            if sharp.tiles.iter().any(any) {
                sharp.before = Some(had);
            }
        }
        let rested = match &sharp.shown {
            Some((before, since)) if still && *before == shown => now - since,
            before => {
                // What is being made of another state of the picture is
                // not wanted, and neither is anything while the pen is
                // down: the cores are for the stroke.
                if !still || before.is_none_or(|(before, _)| before.picture != shown.picture) {
                    sharp.stop();
                }
                sharp.asked = false;
                sharp.shown = Some((shown, now));
                0.0
            }
        };
        sharp.making.retain(|making| {
            let keep = wanted.contains(&making.key);
            if !keep {
                making.job.cancel();
            }
            keep
        });
        let came = sharp.take();
        // A stroke that is still landing changes the picture when it has.
        let ready = still && !sharp.asked && self.compositor.live().is_none();
        if ready && rested >= REST {
            sharp.ask(&mut self.compositor, arena, wanted);
            if !sharp.asked && sharp.making.is_empty() {
                ui.ctx().request_repaint();
            }
        } else if ready && shows_lines(arena, self.picture) {
            let left = Duration::from_secs_f64((REST - rested).max(0.001));
            ui.ctx().request_repaint_after(left);
        }
        if !sharp.making.is_empty() {
            ui.ctx().request_repaint_after(LOOK_AGAIN);
        }
        if wanted.iter().all(|key| sharp.tiles.contains_key(key)) {
            sharp.before = None;
        }
        came
    }
}

/// Whether a vector layer of `picture` shows, folders aside.
fn shows_lines(arena: &Arena, picture: sue_core::EntityId) -> bool {
    crate::doc::layers(arena, picture)
        .iter()
        .any(|info| info.style.visible && crate::vector::is_vector(arena, info.id))
}

impl Tiles {
    /// The tiles that are there of the ones `wanted`, over those of the
    /// last zoom while some are missing; and whether some wait to be sent
    /// to the graphics card.
    fn shape(
        &mut self,
        shown: &Shown,
        scale: u32,
        wanted: &[Key],
        drawn: &Drawn,
        cx: &mut AppletContext<'_>,
    ) -> (Option<Shape>, bool) {
        let mut keys = self
            .before
            .map(|before| on_view(shown, before))
            .unwrap_or_default();
        keys.extend_from_slice(wanted);
        let now = next();
        for key in &keys {
            if let Some(tile) = self.tiles.get_mut(key) {
                tile.used = now;
            }
        }
        let parts: Vec<FinerPart<'_>> = keys
            .iter()
            .filter_map(|key| {
                let tile = self.tiles.get(key)?;
                let crisp = tile.crisp.as_ref()?;
                let (detail, detail_size) = crisp.detail();
                Some(FinerPart {
                    key: tile.id,
                    core: crisp.core(),
                    rect: crisp.rect(),
                    scale: crisp.scale(),
                    cells: crisp.cells(),
                    detail,
                    detail_size,
                })
            })
            .collect();
        // Asked with none while the first are made, the host gets ready.
        if parts.is_empty() && self.making.is_empty() {
            return (None, false);
        }
        let closer = shown.view.zoom * shown.pixels_per_point;
        let turned = shown.view.rotation.rem_euclid(90.0);
        cx.textures.finer(&FinerView {
            picture: drawn.texture,
            origin: drawn.origin,
            corners: shown.view.corners(shown.viewport, shown.size),
            size: shown.size,
            exact: self.before.is_none()
                && (closer - scale as f32).abs() < 1e-3
                && turned.min(90.0 - turned) < 1e-3,
            clip: shown.viewport,
            parts: &parts,
        })
    }
}

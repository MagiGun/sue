//! A filter's preview made beside the interface: while a filter's dialog
//! is open, its settings run on the layer's pixels from before on a
//! thread of its own, the part on screen first when the filter only looks
//! near each pixel, then the whole layer. The interface shows the last
//! finished preview meanwhile and never waits for one. What OK keeps is
//! still [`Filter::apply`] over the whole layer, run as before.

use std::sync::{Arc, Condvar, Mutex, PoisonError};

use sue_core::RasterTile2D;

use crate::filters::Filter;
use crate::pixel::palette::{Mixing, Reduce};
use crate::select::Selection;

/// A finished preview: `pixels` (straight RGBA, `rect` sized) are what
/// the filter gives inside `rect` of the layer.
#[derive(Clone, Debug)]
pub struct Finished {
    /// The settings it was made with.
    pub filter: Filter,
    /// `[x0, y0, x1, y1]` in the layer's pixels.
    pub rect: [u32; 4],
    /// The rectangle's pixels.
    pub pixels: Vec<u8>,
    /// It covers the whole layer.
    pub whole: bool,
}

/// What the interface asks for and what the worker has made.
#[derive(Default)]
struct State {
    wanted: Option<(Filter, Option<[u32; 4]>)>,
    /// Counts the wishes, so the worker drops one that was overtaken.
    asked: u64,
    working: bool,
    done: Option<Finished>,
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// The layer's pixels from before, filtered on a worker thread (or at
/// once, where no thread can start: the browser).
pub struct Previewer {
    shared: Arc<Shared>,
    /// The layer, kept here when there is no worker.
    inline: Option<Source>,
}

impl std::fmt::Debug for Previewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Previewer")
    }
}

/// The layer a preview is made of, as it was before, the selection that
/// limits the filter and where the layer sits.
#[derive(Clone)]
pub struct Source {
    /// The layer, shared with whoever holds it.
    pub before: RasterTile2D,
    /// The selection, in picture pixels.
    pub selection: Option<Arc<Selection>>,
    /// Where the layer's top left sits in the picture.
    pub offset: [i64; 2],
}

impl Source {
    fn size(&self) -> [u32; 2] {
        [self.before.width(), self.before.height()]
    }

    /// Its straight RGBA, 8 bits a channel.
    fn pixels(&self) -> &[u8] {
        self.before.bytes().unwrap_or_default()
    }
}

impl Previewer {
    /// A worker for `source`, waiting for its first wish. Where no
    /// thread can start (the browser) each wish is made at once instead,
    /// the whole layer, before [`Self::want`] returns.
    #[must_use]
    pub fn new(source: Source) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        let kept = source.clone();
        let started = std::thread::Builder::new()
            .name("sue-filter-preview".to_owned())
            .spawn(move || work(&worker, &source));
        Self {
            shared,
            inline: started.is_err().then_some(kept),
        }
    }

    /// Asks for `filter`'s preview, `visible` (in the layer's pixels)
    /// first when given; a wish not started yet is replaced.
    pub fn want(&self, filter: Filter, visible: Option<[u32; 4]>) {
        if let Some(source) = &self.inline {
            let [w, h] = source.size();
            let mut pixels = source.pixels().to_vec();
            filter.apply(
                &mut pixels,
                w,
                h,
                source.selection.as_deref(),
                source.offset,
            );
            let mut state = self.lock();
            state.asked += 1;
            state.done = Some(Finished {
                filter,
                rect: [0, 0, w, h],
                pixels,
                whole: true,
            });
            return;
        }
        let mut state = self.lock();
        state.wanted = Some((filter, visible));
        state.asked += 1;
        self.shared.wake.notify_all();
    }

    /// The newest preview finished since the last call.
    #[must_use]
    pub fn take(&self) -> Option<Finished> {
        self.lock().done.take()
    }

    /// Something is asked for or being made.
    #[must_use]
    pub fn busy(&self) -> bool {
        let state = self.lock();
        state.working || state.wanted.is_some()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Previewer {
    fn drop(&mut self) {
        self.lock().stop = true;
        self.shared.wake.notify_all();
    }
}

fn work(shared: &Shared, source: &Source) {
    let lock = || shared.state.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let (filter, visible, asked) = {
            let mut state = lock();
            loop {
                if state.stop {
                    return;
                }
                if let Some((filter, visible)) = state.wanted.take() {
                    state.working = true;
                    break (filter, visible, state.asked);
                }
                state = shared
                    .wake
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        let overtaken = || {
            let state = lock();
            state.stop || state.asked != asked
        };
        let [w, h] = source.size();
        let selection = source.selection.as_deref();
        // The part on screen first, when it is a good deal smaller than
        // the layer and the filter can make a part alone.
        if let Some(visible) = visible.and_then(|rect| clip(rect, [w, h]))
            && u64::from(visible[2] - visible[0]) * u64::from(visible[3] - visible[1]) * 2
                < u64::from(w) * u64::from(h)
            && let Some(pixels) = part(
                &filter,
                source.pixels(),
                [w, h],
                visible,
                selection,
                source.offset,
            )
        {
            if overtaken() {
                lock().working = false;
                continue;
            }
            lock().done = Some(Finished {
                filter,
                rect: visible,
                pixels,
                whole: false,
            });
        }
        if overtaken() {
            lock().working = false;
            continue;
        }
        let mut pixels = source.pixels().to_vec();
        filter.apply(&mut pixels, w, h, selection, source.offset);
        let mut state = lock();
        state.working = false;
        if state.asked == asked {
            state.done = Some(Finished {
                filter,
                rect: [0, 0, w, h],
                pixels,
                whole: true,
            });
        }
    }
}

fn clip(rect: [u32; 4], [w, h]: [u32; 2]) -> Option<[u32; 4]> {
    let rect = [
        rect[0].min(w),
        rect[1].min(h),
        rect[2].min(w),
        rect[3].min(h),
    ];
    (rect[0] < rect[2] && rect[1] < rect[3]).then_some(rect)
}

/// The part of the layer `filter` must read to make `rect` exactly as
/// over the whole layer, or `None` when it reads far (distortions round
/// the layer's middle, shadows and glows), by place (grain) or between
/// pixels (Motion Blur samples between them, a part a hair apart).
#[must_use]
pub fn reads(filter: &Filter, rect: [u32; 4], [w, h]: [u32; 2]) -> Option<[u32; 4]> {
    let grow = |reach: u32| {
        [
            rect[0].saturating_sub(reach),
            rect[1].saturating_sub(reach),
            (rect[2] + reach).min(w),
            (rect[3] + reach).min(h),
        ]
    };
    match *filter {
        Filter::GaussianBlur { radius } => Some(grow(blur_reach(radius))),
        Filter::Outline(_) => Some(grow(1)),
        Filter::Smooth => Some(grow(blur_reach(0.7))),
        Filter::Sharpen { .. } => Some(grow(blur_reach(1.0))),
        Filter::Unsharp { radius, .. } => Some(grow(blur_reach(radius.max(0.5)))),
        Filter::Mosaic { size } => {
            let size = size.max(1);
            Some([
                rect[0] / size * size,
                rect[1] / size * size,
                rect[2].div_ceil(size).saturating_mul(size).min(w),
                rect[3].div_ceil(size).saturating_mul(size).min(h),
            ])
        }
        Filter::Invert
        | Filter::BrightnessContrast { .. }
        | Filter::HueSaturation { .. }
        | Filter::Posterize { .. }
        | Filter::Binarize { .. }
        | Filter::Recolor { .. }
        | Filter::ReplaceColor { .. }
        | Filter::Reduce(Reduce {
            mixing: Mixing::None,
            ..
        })
        | Filter::ToneCurve { .. }
        | Filter::Levels { .. }
        | Filter::ChannelLevels { .. }
        | Filter::ColorBalance { .. }
        | Filter::GradientMap { .. }
        | Filter::Gradient { .. }
        | Filter::BrightnessToOpacity { .. } => Some(rect),
        _ => None,
    }
}

/// How much of a filter shows at each pixel of a layer of `size` whose
/// top left sits at `offset` in the picture, limited to `selection`: a
/// byte a pixel, rows from the top, the selection's own bytes (what the
/// GPU's preview mixes by, as [`Filter::apply`] does).
#[must_use]
pub fn cover(selection: &Selection, [w, h]: [u32; 2], offset: [i64; 2]) -> Vec<u8> {
    let mut out = vec![0; w as usize * h as usize];
    let across = w.max(1) as usize;
    sue_core::pixels::in_bands(&mut out, across * 256, |band, rows| {
        let top = offset[1] + band as i64 * 256;
        let bottom = top + (rows.len() / across) as i64;
        let part = selection.part([offset[0], top, offset[0] + i64::from(w), bottom]);
        rows.copy_from_slice(&part);
    });
    out
}

/// How far the three box passes of a blur of `radius` reach.
fn blur_reach(radius: f32) -> u32 {
    let box_radius = ((radius * radius * 4.0 / 3.0 + 1.0).sqrt() / 2.0)
        .round()
        .max(1.0) as u32;
    box_radius * 3 + 1
}

/// `filter` over `rect` of the layer alone, from the part of `before` it
/// reads; `None` when it cannot be made alone ([`reads`]).
#[must_use]
pub fn part(
    filter: &Filter,
    before: &[u8],
    size: [u32; 2],
    rect: [u32; 4],
    selection: Option<&Selection>,
    offset: [i64; 2],
) -> Option<Vec<u8>> {
    let read = reads(filter, rect, size)?;
    let (rw, rh) = ((read[2] - read[0]) as usize, (read[3] - read[1]) as usize);
    let width = size[0] as usize;
    let mut pixels = Vec::with_capacity(rw * rh * 4);
    for y in read[1] as usize..read[3] as usize {
        let at = (y * width + read[0] as usize) * 4;
        pixels.extend_from_slice(&before[at..at + rw * 4]);
    }
    filter.apply(
        &mut pixels,
        rw as u32,
        rh as u32,
        selection,
        [
            offset[0] + i64::from(read[0]),
            offset[1] + i64::from(read[1]),
        ],
    );
    let (ow, oh) = ((rect[2] - rect[0]) as usize, (rect[3] - rect[1]) as usize);
    let (dx, dy) = ((rect[0] - read[0]) as usize, (rect[1] - read[1]) as usize);
    let mut out = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        let at = ((y + dy) * rw + dx) * 4;
        out.extend_from_slice(&pixels[at..at + ow * 4]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_a_thread_the_preview_is_made_at_once() {
        let size = [64, 48];
        let source = Source {
            before: raster(size),
            selection: None,
            offset: [0, 0],
        };
        let previewer = Previewer {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                wake: Condvar::new(),
            }),
            inline: Some(source.clone()),
        };
        let filter = Filter::GaussianBlur { radius: 3.0 };
        previewer.want(filter, Some([0, 0, 8, 8]));
        assert!(!previewer.busy());
        let done = previewer.take().expect("made at once");
        let mut expected = source.pixels().to_vec();
        filter.apply(&mut expected, size[0], size[1], None, [0, 0]);
        assert!(done.whole && done.rect == [0, 0, 64, 48] && done.pixels == expected);
    }

    /// A layer with something for every filter: colors changing from
    /// pixel to pixel, clear and half clear bands, dark specks.
    fn layer([w, h]: [u32; 2]) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let hash = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B);
                let hash = hash ^ (hash >> 13);
                let mut rgba = [
                    (x * 255 / w) as u8,
                    (y % 256) as u8,
                    (hash & 0xFF) as u8,
                    255,
                ];
                if x < w / 8 {
                    rgba[3] = 0;
                } else if x < w / 4 {
                    rgba[3] = 128;
                }
                if y % 37 == 5 {
                    rgba = [10, 10, 10, 255];
                }
                out.extend_from_slice(&rgba);
            }
        }
        out
    }

    fn raster([w, h]: [u32; 2]) -> RasterTile2D {
        RasterTile2D::from_bytes(w, h, sue_core::PixelFormat::Rgba8, layer([w, h])).unwrap()
    }

    #[test]
    fn the_cover_is_the_selection_where_the_layer_lies() {
        let mut selection = Selection::new(700, 600);
        selection.ellipse([20.5, 10.5, 520.0, 590.0], crate::select::Op::Replace);
        for (size, offset) in [
            ([300, 280], [5, 3]),
            ([640, 700], [-30, -20]),
            ([9, 9], [800, 0]),
        ] {
            let cover = cover(&selection, size, offset);
            for (at, value) in cover.iter().enumerate() {
                let (x, y) = (at as u32 % size[0], at as u32 / size[0]);
                let place = [i64::from(x) + offset[0], i64::from(y) + offset[1]];
                let inside = |v: i64, most: u32| u32::try_from(v).ok().filter(|v| *v < most);
                let wanted = match (inside(place[0], 700), inside(place[1], 600)) {
                    (Some(x), Some(y)) => selection.value(x, y),
                    _ => 0,
                };
                assert_eq!(*value, wanted, "{size:?} at {offset:?}, {x} {y}");
            }
        }
    }

    fn local_filters() -> Vec<Filter> {
        vec![
            Filter::GaussianBlur { radius: 3.0 },
            Filter::GaussianBlur { radius: 12.0 },
            Filter::Smooth,
            Filter::Sharpen { amount: 1.5 },
            Filter::Unsharp {
                radius: 4.0,
                amount: 1.0,
                threshold: 0.02,
            },
            Filter::Mosaic { size: 7 },
            Filter::HueSaturation {
                hue: 40.0,
                saturation: 0.3,
                luminosity: -0.1,
            },
            Filter::BrightnessContrast {
                brightness: 0.2,
                contrast: 0.3,
            },
            Filter::Levels {
                black: 0.1,
                white: 0.9,
                gamma: 1.3,
                out_black: 0.0,
                out_white: 1.0,
            },
            Filter::Invert,
        ]
    }

    #[test]
    fn a_part_is_made_exactly_as_over_the_whole_layer() {
        let size = [181, 133];
        let before = layer(size);
        let mut selection = Selection::new(200, 160);
        selection.rect([20, 10, 120, 90], crate::select::Op::Replace);
        for filter in local_filters() {
            for selection in [None, Some(&selection)] {
                let mut whole = before.clone();
                filter.apply(&mut whole, size[0], size[1], selection, [5, 3]);
                for rect in [[40, 30, 120, 90], [0, 0, 50, 40], [150, 100, 181, 133]] {
                    let made =
                        part(&filter, &before, size, rect, selection, [5, 3]).expect("a part");
                    for y in rect[1]..rect[3] {
                        let from = ((y * size[0] + rect[0]) * 4) as usize;
                        let row = (rect[2] - rect[0]) as usize * 4;
                        let at = (y - rect[1]) as usize * row;
                        assert_eq!(
                            &made[at..at + row],
                            &whole[from..from + row],
                            "{filter:?} in {rect:?}, row {y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_worker_answers_the_newest_wish_and_the_whole_layer_last() {
        let size = [300, 200];
        let before = raster(size);
        let previewer = Previewer::new(Source {
            before: before.clone(),
            selection: None,
            offset: [0, 0],
        });
        let filter = Filter::GaussianBlur { radius: 5.0 };
        previewer.want(Filter::GaussianBlur { radius: 2.0 }, None);
        previewer.want(filter, Some([10, 10, 60, 50]));
        let mut whole = None;
        for _ in 0..2000 {
            if let Some(done) = previewer.take()
                && done.filter == filter
                && done.whole
            {
                whole = Some(done);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let whole = whole.expect("the whole layer filtered");
        let mut expected = before.bytes().unwrap().to_vec();
        filter.apply(&mut expected, size[0], size[1], None, [0, 0]);
        assert_eq!(whole.pixels, expected);
        assert!(!previewer.busy());
    }
}

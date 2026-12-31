//! Session-only thumbnails from frames the artist actually saw. A
//! NodeId is local to one undo tree. The canvas tab's never-reused key
//! and its history owner (the story for a page) identify that tree here.
//! Clear History and project replacement also discard the cache before
//! node numbers can be reused. Only one tab is kept, even with many tabs.

use std::collections::VecDeque;

use egui::{Color32, ColorImage, TextureHandle, TextureOptions, Ui};
use sue_core::{EntityId, NodeId, UndoStack};
use sue_wm::AppletContext;

use crate::studio::SuePaint;

const LIMIT: usize = 12;
const WIDTH: usize = 40;
const HEIGHT: usize = 32;

struct Thumbnail {
    node: NodeId,
    pixels: Option<ColorImage>,
    texture: Option<TextureHandle>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    node: NodeId,
    version: u64,
}

/// At most 60 KiB of RGBA8 samples. Move each into an egui texture
/// only if the artist brings that branch into view. Dropping its handle
/// releases the texture. No document pixels or textures are persisted.
#[derive(Default)]
pub(crate) struct Tips {
    owner: Option<(u64, EntityId)>,
    recent: VecDeque<Thumbnail>,
    waiting: Option<(Stamp, u64)>,
    captured: Option<Stamp>,
}

impl Tips {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn bind(&mut self, owner: (u64, EntityId)) {
        if self.owner != Some(owner) {
            self.clear();
            self.owner = Some(owner);
        }
    }

    fn observe<T>(
        &mut self,
        history: &UndoStack<T>,
        frame: u64,
        version: u64,
        pixels: &[u8],
        size: [u32; 2],
    ) {
        let stamp = Stamp {
            node: history.cursor(),
            version,
        };
        if self.captured == Some(stamp) {
            self.waiting = None;
            return;
        }
        // The palette can draw before the canvas, or twice in one
        // frame. Never ask the app to render or wake up for a thumbnail.
        let previous = self.waiting.replace((stamp, frame));
        if !previous.is_some_and(|(seen, then)| seen == stamp && then.checked_add(1) == Some(frame))
        {
            return;
        }
        self.captured = Some(stamp);
        self.waiting = None;
        let Some(image) = small(pixels, size) else {
            return;
        };
        // A hundred more strokes on one branch should not evict the
        // alternatives. Its previous tip now has a child.
        self.recent
            .retain(|tip| tip.node != stamp.node && history.children(tip.node).is_empty());
        if self.recent.len() == LIMIT {
            self.recent.pop_front();
        }
        self.recent.push_back(Thumbnail {
            node: stamp.node,
            pixels: Some(image),
            texture: None,
        });
    }

    pub(super) fn visible(&mut self, ui: &Ui, node: NodeId) -> Option<&TextureHandle> {
        let tip = self.recent.iter_mut().find(|tip| tip.node == node)?;
        if let Some(image) = tip.pixels.take() {
            tip.texture = Some(ui.ctx().load_texture(
                "sue-paint-history-tip",
                image,
                TextureOptions::LINEAR,
            ));
        }
        tip.texture.as_ref()
    }
}

impl SuePaint {
    /// Called exclusively from the visible History palette. Never read
    /// a GPU surface back, render a hidden frame or preview a live edit.
    pub(super) fn remember_history_tip(&mut self, ui: &Ui, cx: &AppletContext<'_>) {
        let Some(doc) = self.docs.get(self.active) else {
            self.history_tips.clear();
            return;
        };
        let tips = &mut self.history_tips;
        let image = &doc.compositor;
        if cx.history.children(cx.history.first()).is_empty()
            || image.view().is_some()
            || doc.playing.is_some()
            || crate::anim::timeline(&cx.world.arena, doc.picture).is_some()
        {
            tips.clear();
            return;
        }
        let owner = crate::story::story_of(&cx.world.arena, doc.picture).unwrap_or(doc.picture);
        tips.bind((doc.gpu_key, owner));
        if cx.history.can_redo()
            || self.gesture.is_some()
            || self.transform.is_some()
            || self.warp.is_some()
            || self.dialog.is_some()
            || self.live.is_some()
            || self.typing.is_some()
            || cx.typing.is_open()
            || self.pending_lines.is_some()
            || self.line_preview.is_some()
            || self.gpu_preview.is_some()
            || image.live().is_some()
            || image.is_parked()
            || image.settling()
            || image.refining()
        {
            tips.waiting = None;
            return;
        }
        let (pixels, size, version) = image.display();
        let whole;
        let (pixels, size) = if image.keeps_window() {
            // Of a large picture the small image, once it shows this state.
            let stamp = Stamp {
                node: cx.history.cursor(),
                version,
            };
            match (tips.captured != Some(stamp)).then(|| image.overview_pixels()) {
                Some(Some(small)) => whole = small,
                _ => {
                    tips.waiting = None;
                    return;
                }
            }
            (whole.0.as_slice(), whole.1)
        } else {
            (pixels, size)
        };
        tips.observe(
            cx.history,
            ui.ctx().cumulative_frame_nr(),
            version,
            pixels,
            size,
        );
    }
}

/// Four samples per output pixel, independent of the canvas area.
/// Compositor::display already includes the transparency checkerboard.
fn small(source: &[u8], [w, h]: [u32; 2]) -> Option<ColorImage> {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || w.checked_mul(h)?.checked_mul(4)? != source.len() {
        return None;
    }
    let scale = (WIDTH as f64 / w as f64)
        .min(HEIGHT as f64 / h as f64)
        .min(1.);
    let width = ((w as f64 * scale).round() as usize).clamp(1, WIDTH);
    let height = ((h as f64 * scale).round() as usize).clamp(1, HEIGHT);
    let sample = |n: usize, src: usize, dst: usize| {
        [1, 3].map(|offset| (((4 * n + offset) as u64 * src as u64) / (4 * dst as u64)) as usize)
    };
    let mut colors = Vec::with_capacity(width * height);
    for y in 0..height {
        let rows = sample(y, h, height);
        for x in 0..width {
            let cols = sample(x, w, width);
            let mut sum = [0_u16; 3];
            for row in rows {
                for col in cols {
                    let index = 4 * (row * w + col);
                    for (i, channel) in sum.iter_mut().enumerate() {
                        *channel += u16::from(source[index + i]);
                    }
                }
            }
            let [r, g, b] = sum.map(|value| ((value + 2) / 4) as u8);
            colors.push(Color32::from_rgb(r, g, b));
        }
    }
    Some(ColorImage::new([width, height], colors))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::txn::Batch;

    #[test]
    fn history_graph_samples_are_bounded_and_keep_the_canvas_shape() {
        let source = [10, 40, 90, 255].repeat(160 * 80);
        let image = small(&source, [160, 80]).unwrap();
        assert_eq!(image.size, [40, 20]);
        assert!(
            image
                .pixels
                .iter()
                .all(|p| *p == Color32::from_rgb(10, 40, 90))
        );
        assert_eq!(small(&source, [80, 160]).unwrap().size, [16, 32]);
        assert_eq!(small(&source, [1, 12_800]).unwrap().size, [1, 32]);
        assert!(small(&source[..4], [160, 80]).is_none());
        assert!(small(&[], [0, 1]).is_none());
        assert!(small(&[], [u32::MAX, u32::MAX]).is_none());
    }

    #[test]
    fn history_graph_previews_require_two_frames_and_never_outlive_the_owner() {
        let mut tree = UndoStack::<()>::new();
        let mut tips = Tips::default();
        tips.bind((1, EntityId::NIL));
        let node = tree.record(Batch::new("Ink"));
        let pixels = [8, 16, 32, 255];
        tips.observe(&tree, 1, 1, &pixels, [1, 1]);
        tips.observe(&tree, 1, 1, &pixels, [1, 1]);
        tips.observe(&tree, 2, 2, &pixels, [1, 1]);
        tips.observe(&tree, 5, 2, &pixels, [1, 1]);
        assert!(tips.recent.is_empty());
        tips.observe(&tree, 6, 2, &pixels, [1, 1]);
        assert_eq!(tips.recent.len(), 1);
        assert!(tips.recent[0].texture.is_none());
        for version in 0..LIMIT as u64 {
            tree.undo(&mut ()).unwrap();
            tree.record(Batch::new("Ink"));
            tips.observe(&tree, version * 2 + 7, version, &pixels, [1, 1]);
            tips.observe(&tree, version * 2 + 8, version, &pixels, [1, 1]);
        }
        assert_eq!(tips.recent.len(), LIMIT);
        assert!(tips.recent.iter().all(|tip| tip.node != node));
        let tip = tree.cursor();
        let oldest = tips.recent[0].node;
        tree.record(Batch::new("Ink"));
        tips.observe(&tree, 38, 40, &pixels, [1, 1]);
        tips.observe(&tree, 39, 40, &pixels, [1, 1]);
        assert_eq!(tips.recent[0].node, oldest);
        assert!(tips.recent.iter().all(|entry| entry.node != tip));
        tips.bind((2, EntityId::NIL));
        assert!(tips.recent.is_empty());
        tips.observe(&tree, 47, 2, &pixels, [1, 1]);
        tips.clear();
        tips.observe(&tree, 48, 2, &pixels, [1, 1]);
        assert!(tips.recent.is_empty());
    }
}

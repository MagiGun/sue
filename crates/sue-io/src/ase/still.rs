//! One frame as a layered still picture, and a still picture as a file of
//! one frame: what the [`FormatRegistry`](sue_core::FormatRegistry) needs.

use sue_model::BlendMode;

use super::{Ase, Cel, Frame, Layer, Mode, Note, has_blend};
use crate::psd::{Psd, PsdKind, PsdLayer, blend_key};

impl Ase {
    /// What `frame` shows, its groups and layers kept. Reference layers
    /// are left out.
    #[must_use]
    pub fn still(&self, frame: usize) -> Psd {
        let mut out = Psd {
            width: self.width,
            height: self.height,
            ..Psd::default()
        };
        // Photoshop documents name a group after what is in it.
        let mut open: Vec<&Layer> = Vec::new();
        let close = |layers: &mut Vec<PsdLayer>, open: &mut Vec<&Layer>, depth: usize| {
            while open.len() > depth {
                if let Some(group) = open.pop() {
                    let mut folder =
                        PsdLayer::folder(&group.name, PsdKind::FolderOpen { open: group.open });
                    folder.visible = group.visible;
                    folder.opacity = group.opacity;
                    folder.blend = key(group.blend);
                    layers.push(folder);
                }
            }
        };
        for (at, layer) in self.layers.iter().enumerate() {
            close(&mut out.layers, &mut open, usize::from(layer.depth));
            if layer.group {
                out.layers
                    .push(PsdLayer::folder("</Layer group>", PsdKind::FolderEnd));
                open.push(layer);
                continue;
            }
            if layer.reference {
                continue;
            }
            let cel = self
                .frames
                .get(frame)
                .and_then(|frame| frame.cels.iter().find(|cel| cel.layer == at));
            let mut made = match cel.and_then(|cel| Some((cel, self.drawings.get(cel.drawing)?))) {
                Some((cel, drawing)) => PsdLayer::pixels(
                    &layer.name,
                    cel.at[0],
                    cel.at[1],
                    drawing.width,
                    drawing.height,
                    drawing.rgba.to_vec(),
                ),
                None => PsdLayer::pixels(&layer.name, 0, 0, 0, 0, Vec::new()),
            };
            let cel_opacity = cel.map_or(255, |cel| u16::from(cel.opacity));
            made.opacity = (u16::from(layer.opacity) * cel_opacity / 255) as u8;
            made.visible = layer.visible;
            made.locked = !layer.editable;
            made.blend = key(layer.blend);
            out.layers.push(made);
        }
        close(&mut out.layers, &mut open, 0);
        out
    }

    /// Whether the layer at `at` shows: it and every group around it.
    #[must_use]
    pub fn shows(&self, at: usize) -> bool {
        let Some(layer) = self.layers.get(at) else {
            return false;
        };
        let mut depth = layer.depth;
        layer.visible
            && !layer.reference
            && self.layers[..at].iter().rev().all(|above| {
                if !above.group || above.depth >= depth {
                    return true;
                }
                depth = above.depth;
                above.visible
            })
    }

    /// What the layer at `layer` shows in `frame`, by itself on the whole
    /// picture, with its opacity: straight RGBA.
    #[must_use]
    pub fn cel_over(&self, layer: usize, frame: usize) -> Option<Vec<u8>> {
        let own = u32::from(self.layers.get(layer)?.opacity);
        let (width, height) = (self.width as usize, self.height as usize);
        let mut out = vec![0; width.checked_mul(height)?.checked_mul(4)?];
        let cels = &self.frames.get(frame)?.cels;
        let Some(cel) = cels.iter().find(|cel| cel.layer == layer) else {
            return Some(out);
        };
        let drawing = self.drawings.get(cel.drawing)?;
        let rows = drawing.rgba.chunks_exact(drawing.width.max(1) as usize * 4);
        for (y, row) in rows.enumerate() {
            let inside = |at: i32, step: usize, most: usize| {
                let at = i64::from(at) + step as i64;
                usize::try_from(at).ok().filter(|at| *at < most)
            };
            let Some(y) = inside(cel.at[1], y, height) else {
                continue;
            };
            for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                let Some(x) = inside(cel.at[0], x, width) else {
                    continue;
                };
                let all = u32::from(pixel[3]) * own * u32::from(cel.opacity);
                let alpha = ((all + 255 * 255 / 2) / (255 * 255)) as u8;
                if alpha > 0 {
                    let [r, g, b, _] = *pixel;
                    out[(y * width + x) * 4..][..4].copy_from_slice(&[r, g, b, alpha]);
                }
            }
        }
        Some(out)
    }

    /// A file of one frame with the layers of `psd`, which has no folders
    /// and no masks.
    #[must_use]
    pub(crate) fn of_still(psd: &Psd) -> Self {
        let mut out = Self {
            width: psd.width,
            height: psd.height,
            mode: Mode::Rgba,
            frames: vec![Frame {
                ms: super::PLAIN_MS,
                cels: Vec::new(),
            }],
            ..Self::default()
        };
        for layer in &psd.layers {
            let blend = BlendMode::ALL
                .into_iter()
                .find(|mode| has_blend(*mode) && key(*mode) == layer.blend)
                .unwrap_or_default();
            out.layers.push(Layer {
                name: layer.name.clone(),
                visible: layer.visible,
                editable: !layer.locked,
                blend,
                opacity: layer.opacity,
                ..Layer::default()
            });
            if layer.width > 0 && layer.height > 0 {
                let drawing = out.add(layer.width, layer.height, layer.pixels.clone());
                out.frames[0].cels.push(Cel {
                    layer: out.layers.len() - 1,
                    drawing,
                    at: [layer.left, layer.top],
                    opacity: 255,
                    note: Note::default(),
                });
            }
        }
        out
    }
}

/// A mode's key in a Photoshop document.
fn key(mode: BlendMode) -> [u8; 4] {
    if mode == BlendMode::Through {
        return *b"pass";
    }
    blend_key(&crate::layered::camel(mode.name()))
}

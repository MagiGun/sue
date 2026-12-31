//! Sub Tool and Tool Property render with the same brush as the canvas.
//! Compare inputs on a hit. Formatting a complete brush, cloning its rows
//! and hashing the text for every visible example used to happen each frame.

use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Weak};

use super::{AppletContext, SubTool, SuePaint};
use crate::brush::{TipShape, shape};

const MAX_SAMPLES: usize = 96;
const MAX_BYTES: usize = 4 * 1024 * 1024;

/// List samples stay recognizable when the active swatches change.
/// Tool Property follows the colors on the canvas, including their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Preview {
    List,
    Ink([[u8; 3]; 2]),
    Transparent,
}

impl Preview {
    fn uses_swatch(sub: &SubTool) -> bool {
        if sub.tip.eraser || sub.tool == crate::tools::Tool::Blend {
            return false;
        }
        let vivid = sub
            .behaviours
            .as_ref()
            .is_some_and(|b| b.watercolor.is_some() && b.vivid.is_some());
        let split = sub.tip.mix > 0.0
            && sub
                .brush_rows
                .preset
                .as_ref()
                .is_some_and(|r| r.split_load.is_some() && r.amount > 0.0);
        vivid || split
    }

    fn for_tool(self, sub: &SubTool) -> Self {
        // Theme-tinted ink samples do not depend on the color picker.
        match self {
            Self::Ink(_) if !Self::uses_swatch(sub) => Self::Ink([[255; 3]; 2]),
            other => other,
        }
    }
}

#[derive(Default)]
pub(crate) struct StrokeSamples {
    items: VecDeque<Sample>,
    bytes: usize,
}

struct Sample {
    sub: Box<SubTool>,
    size: [u32; 2],
    scale: f32,
    preview: Preview,
    // A same-named replacement keeps its number, but changes the Arc.
    // Don't make this cache keep the old full-size pictures alive.
    tips: Vec<(u32, Option<Weak<TipShape>>)>,
    colored: bool,
    key: u64,
    pixels: Vec<u8>,
}

impl Sample {
    fn matches(&self, sub: &SubTool, size: [u32; 2], scale: f32, preview: Preview) -> bool {
        self.size == size
            && self.scale == scale
            && self.preview == preview
            && self.sub.as_ref() == sub
            && self.tips.iter().all(|(id, old)| match (old, shape(*id)) {
                (None, None) => true,
                (Some(old), Some(now)) => old.ptr_eq(&Arc::downgrade(&now)),
                _ => false,
            })
    }

    fn render(sub: &SubTool, size: [u32; 2], scale: f32, preview: Preview) -> Option<Self> {
        let mut has_color = false;
        let tips = crate::brush_rows::tips_of(sub)
            .into_iter()
            .map(|id| {
                let image = shape(id);
                if let Some(tip) = &image {
                    has_color |= tip.colors.is_some() || tip.opaque_rgba.is_some();
                }
                (id, image.as_ref().map(Arc::downgrade))
            })
            .collect();
        let across = preview != Preview::List;
        let erasing = sub.tip.eraser || preview == Preview::Transparent;
        let inks = if erasing {
            None
        } else if has_color && sub.tip.keep_colors {
            Some([[255; 3]; 2])
        } else if Preview::uses_swatch(sub) {
            match preview {
                Preview::List => Some([[33, 133, 211], [248, 137, 45]]),
                Preview::Ink(pair) => Some(pair),
                Preview::Transparent => None,
            }
        } else {
            None
        };
        let colored = inks.is_some();
        let fine = crate::decoration::fine(sub.tip.shape);
        let mut draw = if across || colored || fine {
            let mut draw = sub.clone();
            // Give the picture enough height to read the individual
            // stamps, and the lines of a wall all there is.
            let cap = size[1] as f32
                * if colored {
                    0.83
                } else if fine {
                    0.9
                } else {
                    0.4
                };
            draw.tip.size = (sub.tip.size * scale).clamp(scale.min(cap), cap);
            draw.tip.eraser = false;
            draw
        } else {
            SuePaint::list_sample(sub, size, scale)
        };
        // The stroke has to fit inside the preview row. Keep the grain
        // at the artist's selected size even after the tip hits that cap.
        if across && sub.tip.size != draw.tip.size && sub.tip.grain > 0.0 {
            let mut b = crate::canvas::engine::behaviours_of(sub);
            if let Some(t) = &mut b.texture
                && t.settings.follow_size
                // For wet media the sheet stays registered. Let the pigment
                // and the rim scale with the preview's narrower tip.
                && !(b.dry_medium.is_none()
                    && matches!(&t.paper, sue_brush::paint::PaperChoice::Builtin(name)
                        if t.settings.wet_paper(name)))
            {
                t.settings.scale = t.settings.scale_at(sub.tip.size);
                t.settings.follow_size = false;
                draw.behaviours = Some(b);
            }
        }
        if erasing {
            draw.tip.keep_colors = false;
            draw.tip.mix = 0.0;
        }
        let mut pixels = SuePaint::render_stroke(&draw, size, across, inks)?;
        if fine && !colored {
            // Pen lines this small are a haze: more ink, so they read.
            for value in &mut pixels {
                *value = (f32::from(*value) * 255.0).sqrt().round() as u8;
            }
        }
        let mut hasher = DefaultHasher::new();
        size.hash(&mut hasher);
        pixels.hash(&mut hasher);
        Some(Self {
            sub: Box::new(sub.clone()),
            size,
            scale,
            preview,
            tips,
            colored,
            key: 0x5355_4253_5452_4b45 ^ hasher.finish(),
            pixels,
        })
    }
}

impl StrokeSamples {
    fn get(
        &mut self,
        sub: &SubTool,
        size: [u32; 2],
        scale: f32,
        preview: Preview,
    ) -> Option<&Sample> {
        let preview = preview.for_tool(sub);
        if let Some(at) = self
            .items
            .iter()
            .position(|s| s.matches(sub, size, scale, preview))
        {
            if at != 0 {
                let hit = self.items.remove(at)?;
                self.items.push_front(hit);
            }
        } else {
            let count = (size[0] as usize).checked_mul(size[1] as usize)?;
            if count == 0 || count > MAX_BYTES / 4 {
                return None;
            }
            let new = Sample::render(sub, size, scale, preview)?;
            while self.items.len() >= MAX_SAMPLES || self.bytes + new.pixels.len() > MAX_BYTES {
                self.bytes -= self.items.pop_back()?.pixels.len();
            }
            self.bytes += new.pixels.len();
            self.items.push_front(new);
        }
        self.items.front()
    }

    pub(super) fn texture(
        &mut self,
        cx: &mut AppletContext<'_>,
        sub: &SubTool,
        size: [u32; 2],
        scale: f32,
        preview: Preview,
    ) -> Option<(egui::TextureId, bool)> {
        let sample = self.get(sub, size, scale, preview)?;
        let texture = cx
            .textures
            .texture(sample.key, 1, size, 4, &sample.pixels, false)?;
        Some((texture, sample.colored))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brush::register_shape;
    use crate::tools::{Tool, Toolbox};

    #[test]
    fn grain_in_tool_property_tracks_the_brush_beyond_the_sample_height() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut pencil = SubTool::builtin(Tool::Pencil, "Pencil").unwrap();
        let mut cache = StrokeSamples::default();
        let preview = Preview::Ink([[0; 3], [255; 3]]);
        let mut sample = |size: f32| {
            pencil.tip.size = size;
            cache.get(&pencil, [200, 40], 1.0, preview).unwrap().key
        };
        let medium = sample(24.0);
        let broad = sample(125.0);
        assert_ne!(medium, broad);
        assert_eq!(sample(24.0), medium);
    }

    #[test]
    fn stamp_previews_retain_color_and_follow_replaced_images_and_ink_mode() {
        let stamp = |pixel: [u8; 4]| {
            register_shape(
                TipShape::from_rgba("Sub Tool example rose", &pixel.repeat(64), 8, 8).unwrap(),
            )
        };
        let mut sub = Toolbox::default().subs(Tool::Pen)[0].clone();
        sub.tip.shape = stamp([227, 14, 43, 188]);
        sub.tip.size = 72.;
        sub.tip.keep_colors = true;
        let mut cache = StrokeSamples::default();
        let size = [128, 24];
        let first = cache.get(&sub, size, 1., Preview::List).unwrap();
        assert!(first.colored);
        assert!(
            first
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 140 && p[1] < 30)
        );
        assert!(
            first
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[3] != 0 || p[..3] == [0; 3])
        );
        let key = first.key;
        assert_eq!(key, cache.get(&sub, size, 1., Preview::List).unwrap().key);
        assert_eq!(cache.items.len(), 1);
        assert_eq!(stamp([24, 9, 243, 255]), sub.tip.shape);
        let blue = cache.get(&sub, size, 1., Preview::List).unwrap();
        assert_ne!(blue.key, key);
        assert!(
            blue.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[2] > 180 && p[0] < 55)
        );
        sub.tip.keep_colors = false;
        let ink = cache.get(&sub, size, 1., Preview::List).unwrap();
        assert!(!ink.colored);
        assert!(
            ink.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [p[3]; 3])
        );
    }

    #[test]
    fn split_load_preview_tracks_active_swatches_and_keeps_list_samples_stable() {
        let tip = crate::brush::Tip {
            size: 36.0,
            mix: 0.6,
            ..Default::default()
        };
        let mut sub = SubTool::new(Tool::Brush, "Preview two paints", 0, tip);
        let mut cache = StrokeSamples::default();
        let size = [176, 44];
        let red_blue = Preview::Ink([[255, 0, 0], [0, 0, 255]]);
        let blue_red = Preview::Ink([[0, 0, 255], [255, 0, 0]]);
        let ordinary = cache.get(&sub, size, 1., red_blue).unwrap().key;
        assert_eq!(ordinary, cache.get(&sub, size, 1., blue_red).unwrap().key);
        assert_eq!(cache.items.len(), 1);
        sub.brush_rows.preset.get_or_insert_default().split_load = Some(Default::default());
        let sample = cache.get(&sub, size, 1., red_blue).unwrap();
        assert!(sample.colored);
        assert!(
            sample
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 160 && p[2] < 24)
        );
        assert!(
            sample
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[2] > 160 && p[0] < 24)
        );
        let key = sample.key;
        let list = cache.get(&sub, size, 1., Preview::List).unwrap().key;
        assert_ne!(list, key);
        assert_ne!(cache.get(&sub, size, 1., blue_red).unwrap().key, key);
        assert_eq!(cache.get(&sub, size, 1., Preview::List).unwrap().key, list);
        let erased = cache.get(&sub, size, 1., Preview::Transparent).unwrap();
        assert!(!erased.colored);
        assert!(
            erased
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3] == [p[3]; 3])
        );
        assert_eq!(cache.items.len(), 5);
    }

    #[test]
    fn vivid_preview_shows_the_chosen_color_and_the_effect_at_the_rim() {
        let tip = crate::brush::Tip {
            size: 35.0,
            ..Default::default()
        };
        let mut sub = SubTool::new(Tool::Brush, "Preview wash", 0, tip);
        sub.behaviours = Some(sue_brush::paint::Behaviours {
            watercolor: Some(Default::default()),
            vivid: Some(Default::default()),
            ..Default::default()
        });
        let mut cache = StrokeSamples::default();
        let size = [160, 48];
        let blue = Preview::Ink([[50, 110, 200], [0; 3]]);
        let sample = cache.get(&sub, size, 1., blue).unwrap();
        assert!(sample.colored);
        let key = sample.key;
        assert!(
            sample
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[2] > 100 && p[0] < 60)
        );
        let red = Preview::Ink([[192, 50, 70], [0; 3]]);
        assert_ne!(key, cache.get(&sub, size, 1., red).unwrap().key);
        sub.behaviours
            .as_mut()
            .unwrap()
            .vivid
            .as_mut()
            .unwrap()
            .vividness = 0.1;
        assert_ne!(key, cache.get(&sub, size, 1., blue).unwrap().key);
    }

    #[test]
    fn velocity_preview_runs_from_slow_to_fast() {
        let mut tip = crate::brush::Tip {
            size: 18.0,
            size_by: crate::brush::Dynamics::NONE,
            ..Default::default()
        };
        tip.opacity_by.velocity = true;
        let sub = SubTool::new(Tool::Pen, "Preview velocity", 0, tip);
        let mut cache = StrokeSamples::default();
        let sample = cache
            .get(&sub, [240, 48], 1., Preview::Ink([[0; 3]; 2]))
            .unwrap();
        let opacity = |x: usize| {
            (0..48)
                .map(|y| sample.pixels[4 * (y * 240 + x) + 3])
                .max()
                .unwrap()
        };
        assert!(opacity(190) > opacity(48).saturating_add(60));
    }

    #[test]
    fn changing_the_nib_invalidates_a_preview_and_large_samples_stay_bounded() {
        let mut sub = Toolbox::default().subs(Tool::Pen)[0].clone();
        sub.tip.size = 30.;
        let mut cache = StrokeSamples::default();
        let size = [250, 54];
        let live = Preview::Ink([[0; 3]; 2]);
        let round = cache.get(&sub, size, 1., live).unwrap().key;
        sub.brush_rows.preset.get_or_insert_default().thickness = 0.22;
        assert_ne!(round, cache.get(&sub, size, 1., live).unwrap().key);
        assert!(cache.get(&sub, [4096, 4096], 1., live).is_none());
        assert_eq!(cache.items.len(), 2);
        assert_eq!(cache.bytes, 2 * 250 * 54 * 4);
    }
}

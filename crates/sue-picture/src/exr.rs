//! A picture, or one frame of it, as an OpenEXR file for Nuke, After
//! Effects, Blender or Fusion: the finished picture, and next to it, when
//! asked for, its layers and what its World Space cameras see one thing
//! at a time (`three::world::render::passes`).
//!
//! Colors are linear light multiplied by their alpha, 16-bit float.
//! Depth, ids and motion are 32-bit float.

use std::collections::HashSet;

use sue_core::{Arena, EntityId, Rate, Time};
use sue_io::openexr::{self, Channel, File, Part, REC709, Samples, Window};
use sue_model::picture::{self, LayerKind};

use crate::anim;
use crate::composite::{FrameView, RenderOptions, flatten_view};
use crate::doc;
use crate::nodes;
use crate::three::world::{self, render::passes};
use passes::{FAR, Stage, Surfaces, crypto};

#[cfg(test)]
mod tests;

/// What an OpenEXR file is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Export {
    /// The frame of the timeline, counted from 0. Without one the picture
    /// is a still.
    pub frame: Option<u32>,
    /// The frame rate the file names, when it is not the timeline's.
    pub rate: Option<Rate>,
    /// Seen through its 2D cameras.
    pub cameras: bool,
    /// With the Paper layer.
    pub paper: bool,
    /// The part of the canvas (left, top, width, height). All of it when
    /// there is none.
    pub area: Option<[i64; 4]>,
    /// The size, in percent.
    pub scale: u32,
    /// Every layer and folder of its own too.
    pub layers: bool,
    /// The passes of its World Space cameras too.
    pub world: bool,
}

impl Default for Export {
    fn default() -> Self {
        Self {
            frame: None,
            rate: None,
            cameras: false,
            paper: true,
            area: None,
            scale: 100,
            layers: false,
            world: false,
        }
    }
}

/// The parts of a World Space picture that add up to it.
const LIGHTS: [&str; 4] = ["color", "light", "shadow", "ink"];
const MOTION: &str = "motion";
const MATTES: &str = "CryptoObject";

/// `picture` as an OpenEXR file. Every frame of one timeline has the same
/// channels, also where a layer is empty.
///
/// # Errors
/// A picture without a size, more layers than a file can hold, or a
/// timeline without that frame.
pub fn encode(arena: &Arena, picture: EntityId, export: &Export) -> Result<Vec<u8>, String> {
    let canvas = arena.get_by_id(picture).ok().and_then(picture::size);
    let canvas = canvas.ok_or("the picture has no size")?;
    let cameras = if export.world {
        cameras(arena, picture)
    } else {
        Vec::new()
    };
    let layers = if export.layers {
        layers(arena, picture, export.paper)
    } else {
        Vec::new()
    };
    let place = Place::new(canvas, export);
    let window = Window::of(place.size[0], place.size[1]);
    // Four halves for each color, then depth, two of motion and the ids.
    let data = 3 + 2 * crypto::RANKS;
    let halves = 4 * (1 + layers.len() + LIGHTS.len() * cameras.len());
    openexr::room(
        window,
        halves + data * cameras.len(),
        halves * 2 + data * cameras.len() * 4,
    )?;

    // Without their clips, which only make sense above their base.
    let mut alone = arena.clone();
    for (layer, _) in &layers {
        let mut unclip = sue_core::txn::SetProperty::new(*layer, picture::CLIP, false);
        sue_core::ReversibleTransaction::apply(&mut unclip, &mut alone)
            .map_err(|error| error.to_string())?;
    }
    let view = |frame| anim::frame_view(arena, picture, frame, None, Some(export.cameras));
    let mut now = match export.frame {
        Some(frame) => Some(view(frame).ok_or("the picture has no timeline")?),
        None => None,
    };
    if nodes::active(arena, picture) {
        let time = anim::timeline(arena, picture).map(|timeline| {
            Time::from_frames(export.frame.unwrap_or_default().into(), timeline.rate)
        });
        nodes::finish(arena, picture, time, now.get_or_insert_default());
    }
    let shot = Shot {
        arena,
        alone,
        picture,
        paper: export.paper,
        view: now.as_ref(),
        place,
    };

    let mut file = File {
        window,
        colors: Some(REC709),
        ..File::default()
    };
    let mut next = None;
    if let (Some(frame), Some(timeline)) = (export.frame, anim::timeline(arena, picture)) {
        let rate = export.rate.unwrap_or(timeline.rate);
        file.rate = Some([rate.numerator(), rate.denominator()]);
        // As the timeline counts them.
        file.frame = i32::try_from(frame + 1).ok();
        next = (frame + 1 < anim::length(arena, picture))
            .then(|| view(frame + 1))
            .flatten();
    }
    let mut channels = openexr::color("", &shot.place.color(shot.pixels(None, Stage::Ink)?));

    let mut names = Names::default();
    let several = cameras.len() > 1;
    let cameras: Vec<(EntityId, String)> = cameras
        .into_iter()
        .map(|camera| {
            let name = match several {
                true => names.take(name(arena, camera)) + ".",
                false => String::new(),
            };
            (camera, name)
        })
        .collect();
    for pass in LIGHTS.into_iter().chain([MOTION, MATTES]) {
        names.take(pass);
    }
    let mut order = Vec::new();
    let mut base = None;
    for (layer, clip) in layers {
        let mut pixels = shot.pixels(Some(layer), Stage::Ink)?;
        match (clip, &base) {
            (false, _) => base = Some(pixels.iter().map(|pixel| pixel[3]).collect::<Vec<_>>()),
            (true, Some(base)) => {
                for (pixel, cover) in pixels.iter_mut().zip(base) {
                    *pixel = pixel.map(|value| value * cover);
                }
            }
            (true, None) => {}
        }
        let name = names.take(name(arena, layer));
        channels.extend(openexr::color(&name, &shot.place.color(pixels)));
        order.push(name);
    }
    if !order.is_empty() {
        file.texts
            .push((openexr::ORDER.to_owned(), order.join("\n")));
    }
    for (camera, prefix) in cameras {
        shot.lights(camera, &prefix, &mut channels)?;
        shot.surfaces(camera, &prefix, next.as_ref(), &mut channels);
        let ids = crypto::names(arena, picture, camera);
        file.texts
            .extend(crypto::attributes(&format!("{prefix}{MATTES}"), &ids));
    }
    file.parts.push(Part {
        window,
        channels,
        ..Part::default()
    });
    openexr::write(&file)
}

/// Whether `picture` has a World Space camera that shows.
#[must_use]
pub fn has_world(arena: &Arena, picture: EntityId) -> bool {
    !cameras(arena, picture).is_empty()
}

fn cameras(arena: &Arena, picture: EntityId) -> Vec<EntityId> {
    let on = |id: EntityId| {
        let around = doc::folders_around(arena, id);
        around.into_iter().chain([id]).all(|id| shown(arena, id))
    };
    picture::layers(arena, picture)
        .into_iter()
        .filter(|id| world::is_world(arena, *id) && on(*id))
        .collect()
}

fn shown(arena: &Arena, id: EntityId) -> bool {
    arena.get_by_id(id).is_ok_and(|entity| {
        let style = picture::LayerStyle::of(entity);
        style.visible && !style.draft
    })
}

/// The top layers and folders that can show something, the lowest first,
/// and whether each is clipped to the one below it.
fn layers(arena: &Arena, picture: EntityId, paper: bool) -> Vec<(EntityId, bool)> {
    let all = doc::layers(arena, picture);
    // What a World Space camera shows is part of its layer.
    let own = |id: EntityId| {
        !doc::is_folder(arena, id)
            && world::owner(arena, id).is_none()
            && arena
                .get_by_id(id)
                .is_ok_and(|entity| entity.class() != doc::CORRECTION)
    };
    all.iter()
        .filter(|layer| doc::folder_of(arena, layer.id).is_none() && shown(arena, layer.id))
        .filter(|layer| paper || layer.kind != LayerKind::Paper)
        .filter(|layer| {
            own(layer.id)
                || all.iter().any(|inner| {
                    own(inner.id) && doc::folders_around(arena, inner.id).contains(&layer.id)
                })
        })
        .map(|layer| (layer.id, layer.style.clip))
        .collect()
}

fn name(arena: &Arena, id: EntityId) -> &str {
    arena.get_by_id(id).map_or("", |entity| entity.name())
}

/// The names given out. A dot would end the name of an OpenEXR layer.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn take(&mut self, name: &str) -> String {
        let clean = |letter: char| match letter {
            '.' => '_',
            letter if letter.is_control() => '_',
            letter => letter,
        };
        let own: String = name.trim().chars().map(clean).collect();
        let own = if own.is_empty() {
            "Layer".to_owned()
        } else {
            own
        };
        let mut name = own.clone();
        let mut count = 1;
        while !self.0.insert(name.clone()) {
            count += 1;
            name = format!("{own} {count}");
        }
        name
    }
}

/// One picture at one moment.
struct Shot<'a> {
    arena: &'a Arena,
    /// The same with no layer clipped, for layers by themselves.
    alone: Arena,
    picture: EntityId,
    paper: bool,
    view: Option<&'a FrameView>,
    place: Place,
}

impl Shot<'_> {
    /// Linear pixels, multiplied by their alpha, of the whole canvas, or of
    /// `only` one layer or folder by itself. Everything the file shows is
    /// read here.
    fn pixels(&self, only: Option<EntityId>, stage: Stage) -> Result<Vec<[f32; 4]>, String> {
        let options = RenderOptions {
            paper: self.paper,
            drafts: false,
        };
        let tile = match only {
            None => match self.view.filter(|view| view.graph.is_some()) {
                Some(view) => nodes::Renderer::new(self.arena, self.picture, options).float(view),
                None => flatten_view(self.arena, self.picture, options, self.view),
            },
            Some(only) => {
                let mut view = self.view.cloned().unwrap_or_default();
                view.graph = None;
                view.world_stage = stage;
                let others = picture::layers(self.arena, self.picture)
                    .into_iter()
                    .filter(|&id| {
                        id != only
                            && !doc::is_folder(self.arena, id)
                            && !doc::folders_around(self.arena, id).contains(&only)
                            // A World Space camera still has to see them.
                            && world::owner(self.arena, id).is_none()
                    });
                view.hidden.extend(others);
                flatten_view(&self.alone, self.picture, options, Some(&view))
            }
        };
        openexr::pixels(&tile.ok_or("the picture cannot be drawn")?)
    }

    /// What a camera's layer shows, taken apart. Added up it is the layer.
    fn lights(
        &self,
        camera: EntityId,
        prefix: &str,
        channels: &mut Vec<Channel>,
    ) -> Result<(), String> {
        let mut before =
            vec![[0.0; 4]; self.place.canvas.map(|side| side as usize).iter().product()];
        for (stage, name) in Stage::ALL.into_iter().zip(LIGHTS) {
            let after = self.pixels(Some(camera), stage)?;
            for (before, after) in before.iter_mut().zip(&after) {
                *before = std::array::from_fn(|index| after[index] - before[index]);
            }
            let added = std::mem::replace(&mut before, after);
            channels.extend(openexr::color(
                &format!("{prefix}{name}"),
                &self.place.color(added),
            ));
        }
        Ok(())
    }

    /// Depth, ids and motion.
    fn surfaces(
        &self,
        camera: EntityId,
        prefix: &str,
        next: Option<&FrameView>,
        channels: &mut Vec<Channel>,
    ) {
        let size = self.place.canvas;
        let Surfaces { depth, ids, motion } =
            passes::surfaces(self.arena, self.picture, camera, size, self.view, next)
                .unwrap_or_else(|| Surfaces::blank(size));
        let mut add = |name: String, samples: Vec<f32>| {
            channels.push(Channel {
                name: format!("{prefix}{name}"),
                samples: Samples::Float(samples),
            });
        };
        let depth = depth.into_iter().map(|value| [value]).collect();
        let depth = self.place.fit(depth, [FAR], false);
        add("Z".to_owned(), depth.into_iter().flatten().collect());
        // OpenEXR counts up, and in the pixels of the file.
        let scale = self.place.scale();
        let motion = self.place.fit(motion, [0.0; 2], false);
        for (axis, scale) in [("X", scale[0]), ("Y", -scale[1])] {
            let index = usize::from(axis == "Y");
            let values = motion.iter().map(|value| value[index] * scale + 0.0);
            add(format!("{MOTION}.{axis}"), values.collect());
        }
        let ids = self.place.fit(ids, [0.0; _], false);
        for index in 0..2 * crypto::RANKS {
            let name = format!(
                "{MATTES}{:02}.{}",
                index / 4,
                ["R", "G", "B", "A"][index % 4]
            );
            add(name, ids.iter().map(|ranks| ranks[index]).collect());
        }
    }
}

/// Where the pixels of the file lie on the canvas.
struct Place {
    canvas: [u32; 2],
    /// Left, top, width and height.
    area: [i64; 4],
    size: [u32; 2],
}

impl Place {
    fn new(canvas: [u32; 2], export: &Export) -> Self {
        let whole = [0, 0, i64::from(canvas[0]), i64::from(canvas[1])];
        let area = export.area.filter(|area| area[2] > 0 && area[3] > 0);
        let area = area.unwrap_or(whole);
        let scale = |side: i64| (side * i64::from(export.scale) / 100).clamp(1, u32::MAX.into());
        Self {
            canvas,
            area,
            size: [scale(area[2]) as u32, scale(area[3]) as u32],
        }
    }

    /// Pixels of the file for each of the canvas, across and down.
    fn scale(&self) -> [f32; 2] {
        [0, 1].map(|axis| (f64::from(self.size[axis]) / self.area[axis + 2] as f64) as f32)
    }

    fn color(&self, pixels: Vec<[f32; 4]>) -> Vec<[f32; 4]> {
        self.fit(pixels, [0.0; 4], true)
    }

    /// The canvas's `values` as the file has them, `outside` where it goes
    /// past the canvas: mixed for colors, else the one in the middle.
    fn fit<const N: usize>(
        &self,
        values: Vec<[f32; N]>,
        outside: [f32; N],
        mix: bool,
    ) -> Vec<[f32; N]> {
        let [left, top, width, height] = self.area;
        let [across, down] = self.canvas.map(i64::from);
        if [left, top, width, height] == [0, 0, across, down] && self.canvas == self.size {
            return values;
        }
        // The canvas pixels under each of the file's, and how much of each.
        let under = |start: i64, length: i64, count: u32| -> Vec<Vec<(i64, f32)>> {
            let step = length as f64 / f64::from(count);
            (0..count)
                .map(|index| {
                    let from = start as f64 + f64::from(index) * step;
                    let to = from + step;
                    if !mix {
                        return vec![((from + step / 2.0).floor() as i64, 1.0)];
                    }
                    (from.floor() as i64..to.ceil() as i64)
                        .map(|at| (at, to.min((at + 1) as f64) - from.max(at as f64)))
                        .filter(|(_, part)| *part > 1e-6)
                        .map(|(at, part)| (at, (part / step) as f32))
                        .collect()
                })
                .collect()
        };
        let columns = under(left, width, self.size[0]);
        let rows = under(top, height, self.size[1]);
        let mut out = Vec::with_capacity(columns.len() * rows.len());
        for row in &rows {
            for column in &columns {
                let mut sum = [0.0; N];
                for &(y, down_part) in row {
                    for &(x, part) in column {
                        let inside = (0..across).contains(&x) && (0..down).contains(&y);
                        let value = match inside {
                            true => values[(y * across + x) as usize],
                            false => outside,
                        };
                        for (sum, value) in sum.iter_mut().zip(value) {
                            *sum += value * part * down_part;
                        }
                    }
                }
                out.push(sum);
            }
        }
        out
    }
}

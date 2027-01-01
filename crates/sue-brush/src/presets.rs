//! Sue's built-in brushes, written by hand as [`BrushPreset`]s.
//!
//! Every brush sub tool Sue ships (the Pen, Sketch, Brush, Airbrush,
//! Decoration and Eraser tools) is one preset here, in the order the Sub
//! Tool palette lists it. Each has an id that never changes
//! (`sue.<tool>.<name>`, [`tool_of`] reads the tool back), an English
//! name shown through the language database, and the group it is listed
//! under in its tool. They are Sue's own: tuned by drawing, never made by
//! running another program's brushes through an importer.
//!
//! Until the new engine paints on the canvas, the 0.0.75 engine paints
//! with them through [`legacy_text`], the text that engine reads.

use std::sync::LazyLock;

use crate::paint::{Flip, TipOrder, field as paint_field, key as paint_key};
use crate::pixel::dither::DitherMix;
use crate::pixel::{PixelShape, PixelTip};
use crate::texture::{DryMedium, TextureMode};
use sue_model::BrushPreset;
use sue_model::brush::{
    AntiAlias, Binding, BrushRegistry, EngineKind, Mixing, Pick, PictureRef, Spacing, TaperMode,
    Texture, TextureMode as ModelTextureMode, TextureSource, TipSource, input, param,
};

/// The material name shared with the picture engine's generated point.
/// Qualify it so a downloaded brush called Graphite stays independent.
pub const GRAPHITE: &str = "Sue graphite point";

/// Registered drawing tips. These names are part of a saved brush,
/// independent of which preset or display name is active.
pub fn contacts() -> impl Iterator<Item = &'static str> {
    CATALOG.iter().filter_map(contact)
}

/// Get the native tip for a built-in drawing tool so the artist can
/// restore just that nib after trying a custom material.
#[must_use]
pub fn original_nib(tool: &str, name: &str) -> Option<&'static str> {
    CATALOG
        .iter()
        .find(|p| tool_of(p) == Some(tool) && p.name == name)
        .and_then(contact)
}

fn contact(preset: &BrushPreset) -> Option<&str> {
    if let TipSource::Images { pictures, .. } = &preset.tip
        && let [PictureRef::Named(name)] = pictures.as_slice()
        && name.starts_with("Sue ")
    {
        Some(name.as_str())
    } else {
        None
    }
}

/// The tools whose sub tools are brushes, by the key their presets' ids
/// carry, in the tool palette's order. The Blend tool's blenders are
/// brushes of the engine too (they paint nothing of their own).
pub const TOOLS: [&str; 7] = [
    "pen",
    "pencil",
    "brush",
    "airbrush",
    "decoration",
    "eraser",
    "blend",
];

/// Fields this module stores on a preset, beside the brush model's own
/// and the paint behaviours' (`docs/brush-files.md` lists them).
pub mod field {
    /// How an eraser takes vector lines away: `touched` (only where it
    /// touches), `intersection` (up to the lines it crosses) or `whole`
    /// (every line it touches). Absent: `touched`.
    pub const VECTOR_ERASE: &str = "erase.vector";
}

/// The ways an eraser takes vector lines away, by stored name, in the
/// order the Tool Property palette lists them.
pub const VECTOR_ERASE: [&str; 3] = ["touched", "intersection", "whole"];

/// Which of [`VECTOR_ERASE`] `preset` uses, as its index (0 when it says
/// none or names one this build does not know).
#[must_use]
pub fn vector_erase(preset: &BrushPreset) -> u8 {
    preset
        .extra(field::VECTOR_ERASE)
        .and_then(|bytes| {
            VECTOR_ERASE
                .iter()
                .position(|name| name.as_bytes() == bytes)
        })
        .map_or(0, |index| index as u8)
}

/// The tool key of a built-in preset's id (`sue.pen.g_pen` is `pen`).
#[must_use]
pub fn tool_of(preset: &BrushPreset) -> Option<&str> {
    let rest = preset.id.strip_prefix("sue.")?;
    let (tool, _) = rest.split_once('.')?;
    TOOLS.contains(&tool).then_some(tool)
}

/// Library lookups happen at pen-down. Keep the shipped definitions
/// immutable and clone only the brushes the caller can edit.
static CATALOG: LazyLock<Vec<BrushPreset>> = LazyLock::new(make_builtin);
static STANDARD: LazyLock<BrushRegistry> = LazyLock::new(BrushRegistry::standard);

/// The built-in preset with id `id`.
#[must_use]
pub fn find(id: &str) -> Option<BrushPreset> {
    CATALOG.iter().find(|preset| preset.id == id).cloned()
}

/// The built-in presets of tool `tool` ([`TOOLS`]), in palette order.
#[must_use]
pub fn of_tool(tool: &str) -> Vec<BrushPreset> {
    CATALOG
        .iter()
        .filter(|preset| tool_of(preset) == Some(tool))
        .cloned()
        .collect()
}

/// A preset being written: the brush model plus the 0.0.75 settings that
/// the model keeps as bindings, a texture and a mixing, gathered until
/// [`Self::done`] lays them out the way [`BrushPreset::from_legacy_text`]
/// does.
struct Make {
    preset: BrushPreset,
    grain: f32,
    mix: f32,
    shape: Option<&'static str>,
    /// More pictures, one of them all taken at random for each dab.
    more: &'static [&'static str],
    ribbon: bool,
    follow: bool,
    size_jitter: f32,
    turn_jitter: f32,
    // Size and opacity: pressure (on, minimum).
    size_pressure: (bool, f32),
    opacity_pressure: bool,
    /// Which of Sue's papers the grain is, how it meets the stroke, and
    /// how large it is laid (`None`: the plain grain, multiplied, at 1).
    paper: Option<(&'static str, TextureMode, f32)>,
    paper_angle: f32,
    /// What the mixing carries of its own paint, how far it drags what
    /// it picked up, how much it softens (`None`: fully loaded, no drag,
    /// no softening, as 0.0.75 mixed).
    wet: Option<(f32, f32, f32)>,
    /// The density of paint follows pressure down to this.
    density_pressure: Option<f32>,
    worn: bool,
    /// The watercolor edge: range, inside opacity, rim darkness, blur.
    watercolor: Option<(f32, f32, f32, f32)>,
    /// Opacity follows pressure down to this (with `opacity_pressure`).
    opacity_min: f32,
    /// A blend tool: the blender it is (`paint::wet::BLENDERS`).
    blender: Option<&'static str>,
}

impl Make {
    /// A brush named `name` with id `id` in group `group`, `size` pixels
    /// wide, as a 0.0.75 tip starts: weak anti-aliasing, size following
    /// pressure down to 0.15, stabilization 5 that loosens with speed.
    fn new(id: &str, name: &str, group: &str, size: f32) -> Self {
        let mut preset = BrushPreset::new(name);
        preset.id = id.to_owned();
        preset.group = group.to_owned();
        preset.set(param::SIZE, size);
        preset.spacing = Spacing::Ratio;
        preset.input.stabilization = 5;
        preset.input.by_speed = true;
        preset.input.smart_shape = true;
        Self {
            preset,
            grain: 0.0,
            mix: 0.0,
            shape: None,
            more: &[],
            ribbon: false,
            follow: false,
            size_jitter: 0.0,
            turn_jitter: 0.0,
            size_pressure: (true, 0.15),
            opacity_pressure: false,
            paper: None,
            paper_angle: 0.0,
            wet: None,
            density_pressure: None,
            worn: false,
            watercolor: None,
            opacity_min: 0.0,
            blender: None,
        }
    }

    /// As Clip Studio Paint's defaults start: medium anti-aliasing.
    fn csp(id: &str, name: &str, group: &str, size: f32) -> Self {
        Self::new(id, name, group, size).aa(AntiAlias::Medium)
    }

    /// A decoration: the picture `shape` every `spacing` of the size,
    /// its size not following pressure.
    fn deco(
        id: &str,
        name: &str,
        group: &str,
        shape: &'static str,
        size: f32,
        spacing: f32,
    ) -> Self {
        let mut make = Self::new(id, name, group, size).no_size_pressure();
        make.shape = Some(shape);
        make.spacing(spacing)
    }

    fn set(mut self, key: &str, value: f32) -> Self {
        self.preset.set(key, value);
        self
    }

    fn aa(mut self, aa: AntiAlias) -> Self {
        self.preset.antialias = aa;
        self
    }

    fn opacity(self, value: f32) -> Self {
        self.set(param::OPACITY, value)
    }

    fn hardness(self, value: f32) -> Self {
        self.set(param::HARDNESS, value)
    }

    fn flow(self, value: f32) -> Self {
        self.set(param::FLOW, value)
    }

    fn spacing(self, value: f32) -> Self {
        self.set(param::SPACING, value)
    }

    fn scatter(self, value: f32) -> Self {
        self.set(param::SCATTER, value)
    }

    fn grain(mut self, value: f32) -> Self {
        self.grain = value;
        self
    }

    /// Keep the paper fixed to the canvas but turn its fibres away from the axes.
    fn paper_angle(mut self, degrees: f32) -> Self {
        self.paper_angle = degrees;
        self
    }

    /// The grain is Sue's paper `name`, meeting the stroke by `mode`,
    /// laid `scale` times as large.
    fn paper(mut self, name: &'static str, mode: TextureMode, scale: f32) -> Self {
        self.paper = Some((name, mode, scale));
        self
    }

    /// The mixing carries `load` of its own paint, drags what it picked
    /// up by `pull` and softens by `blur`.
    fn wet(mut self, load: f32, pull: f32, blur: f32) -> Self {
        self.wet = Some((load, pull, blur));
        self
    }

    /// The density of paint follows pressure down to `min`: a light
    /// touch lays thin paint, a firm one covers.
    fn density_pressure(mut self, min: f32) -> Self {
        self.density_pressure = Some(min);
        self
    }

    /// The watercolor edge: the paint pools at the rim `range` pixels
    /// in, the inside keeps `opacity`, the rim darkens by `darkness`,
    /// softened over `blur` pixels.
    fn watercolor(mut self, range: f32, opacity: f32, darkness: f32, blur: f32) -> Self {
        self.watercolor = Some((range, opacity, darkness, blur));
        self
    }

    /// Each dab is a puff of `density` drops `size` of the brush's size,
    /// gathered toward the middle by `deviation` (0 to 1).
    fn spray(mut self, size: f32, density: f32, deviation: f32) -> Self {
        extra(&mut self.preset, paint_field::SPRAY, &[1]);
        extra(&mut self.preset, paint_field::SPRAY_LINKED, &[1]);
        self.set(paint_key::PARTICLE_SIZE, size)
            .set(paint_key::PARTICLE_DENSITY, density)
            .set(paint_key::SPRAY_DEVIATION, deviation)
    }

    /// Opacity follows pressure down to `min`.
    fn opacity_pressure_min(mut self, min: f32) -> Self {
        self.opacity_pressure = true;
        self.opacity_min = min;
        self
    }

    /// The tip is `aspect` times as thin as it is wide, turned `angle`
    /// degrees: a flat nib or a flat brush.
    fn flat(self, aspect: f32, angle: f32) -> Self {
        self.set(param::ASPECT, aspect).set(param::ANGLE, angle)
    }

    /// Starting and ending of `start` and `end` pixels, by speed.
    fn tapers(mut self, start: f32, end: f32) -> Self {
        self.preset.taper.start = start;
        self.preset.taper.end = end;
        self.preset.taper.by_speed = true;
        self
    }

    fn mix(mut self, value: f32) -> Self {
        self.mix = value;
        self
    }

    fn build_up(mut self) -> Self {
        self.preset.build_up = true;
        self
    }

    fn eraser(mut self) -> Self {
        self.preset.erase = true;
        self
    }

    fn at_least_one(mut self) -> Self {
        self.preset.min_width = 1.0;
        self
    }

    /// Size follows pressure down to `min`.
    fn pressure_min(mut self, min: f32) -> Self {
        self.size_pressure.1 = min;
        self
    }

    /// Size does not follow pressure.
    fn no_size_pressure(mut self) -> Self {
        self.size_pressure.0 = false;
        self
    }

    /// Opacity follows pressure.
    fn opacity_pressure(mut self) -> Self {
        self.opacity_pressure = true;
        self
    }

    fn size_jitter(mut self, value: f32) -> Self {
        self.size_jitter = value;
        self
    }

    fn turn_jitter(mut self, value: f32) -> Self {
        self.turn_jitter = value;
        self
    }

    // Irregularly arriving flakes should not comb the edge of a
    // wide pass into teeth at the exact spacing of the stamps.
    fn worn_edge(mut self) -> Self {
        self.worn = true;
        self
    }

    fn follow(mut self) -> Self {
        self.follow = true;
        self
    }

    fn ribbon(mut self) -> Self {
        self.ribbon = true;
        self
    }

    fn shape(mut self, shape: &'static str) -> Self {
        self.shape = Some(shape);
        self
    }

    /// Clip Studio Paint's Starting and ending: 20 pixels each way, by
    /// speed, so only a quick stroke thins at its ends.
    fn tapered(mut self) -> Self {
        self.preset.taper.start = 20.0;
        self.preset.taper.end = 20.0;
        self.preset.taper.by_speed = true;
        self
    }

    fn stabilization(mut self, level: u32) -> Self {
        self.preset.input.stabilization = level;
        self
    }

    /// Respond directly on short cleanup strokes. The pressure curve
    /// and speed taper are independent of correction and flick extension.
    fn direct(mut self) -> Self {
        self.preset.input.stabilization = 0;
        self.preset.input.by_speed = false;
        self.preset.input.flick = false;
        self.preset.input.smart_shape = false;
        self
    }

    fn flick(mut self) -> Self {
        self.preset.input.flick = true;
        self
    }

    /// A blend tool: paints nothing of its own and works the paint under
    /// it as blender `name` does.
    fn blender(mut self, name: &'static str) -> Self {
        self.blender = Some(name);
        self
    }

    /// Takes its picture or one of `more` for each dab, as it is or
    /// flipped across, all by chance.
    fn varied(mut self, more: &'static [&'static str]) -> Self {
        self.more = more;
        let random = TipOrder::Random.name().as_bytes();
        extra(&mut self.preset, paint_field::TIP_ORDER, random);
        let random = Flip::Random.name().as_bytes();
        extra(&mut self.preset, paint_field::FLIP_X, random);
        self
    }

    /// The tip covers whole pixels only, as pixel art is drawn.
    fn pixel(mut self, shape: PixelShape, perfect: bool) -> Self {
        let tip = PixelTip {
            shape,
            perfect,
            ..PixelTip::default()
        };
        PixelTip::write_to(Some(tip), &mut self.preset);
        self
    }

    /// The pixel tip shades what is there.
    fn shading(mut self) -> Self {
        let tip = PixelTip::of(&self.preset).map(|tip| PixelTip { shade: true, ..tip });
        PixelTip::write_to(tip, &mut self.preset);
        self
    }

    /// The pixel tip lays a pattern.
    fn dithered(mut self) -> Self {
        let tip = PixelTip::of(&self.preset).map(|tip| PixelTip {
            dither: Some(DitherMix::default()),
            ..tip
        });
        PixelTip::write_to(tip, &mut self.preset);
        self
    }

    /// Sets the paint behaviours' flag `key`.
    fn flag(mut self, key: &str) -> Self {
        extra(&mut self.preset, key, &[1]);
        self
    }

    fn medium(mut self, medium: DryMedium) -> Self {
        extra(
            &mut self.preset,
            paint_field::DRY_MEDIUM,
            medium.name().as_bytes(),
        );
        self.variable_paper()
    }

    fn wet_paper(self) -> Self {
        self.variable_paper().flag(paint_field::WET_DEPOSIT)
    }

    fn pigment(mut self) -> Self {
        crate::paint::wet::MixingSpace::Pigment.write(&mut self.preset);
        self
    }

    fn variable_paper(self) -> Self {
        self.flag(paint_field::TEXTURE_FOLLOW_SIZE)
            .flag(paint_field::TEXTURE_VARY)
    }

    fn vector_erase(mut self, index: usize) -> Self {
        self.preset.extra.push((
            field::VECTOR_ERASE.to_owned(),
            VECTOR_ERASE[index].as_bytes().to_vec(),
        ));
        self
    }

    /// The preset, laid out as [`BrushPreset::from_legacy_text`] lays out
    /// the same settings: every parameter of 0.0.75 written, the bindings
    /// in its order, the engine its rule picks.
    fn done(self) -> BrushPreset {
        let mut preset = self.preset;
        for key in [
            param::OPACITY,
            param::HARDNESS,
            param::SPACING,
            param::FLOW,
            param::ANGLE,
            param::SCATTER,
        ] {
            if preset.value(key).is_none()
                && let Some(value) = STANDARD.value(&preset, key)
            {
                preset.set(key, value);
            }
        }
        if self.grain > 0.0 {
            let mut texture = Texture::new(TextureSource::Grain);
            if let Some((name, mode, scale)) = self.paper {
                texture.scale = scale;
                texture.rotation = self.paper_angle;
                texture.mode = match mode {
                    TextureMode::Subtract | TextureMode::Height => ModelTextureMode::Subtract,
                    _ => ModelTextureMode::Multiply,
                };
                extra(&mut preset, paint_field::TEXTURE_PAPER, name.as_bytes());
                extra(
                    &mut preset,
                    paint_field::TEXTURE_MODE,
                    mode.name().as_bytes(),
                );
            }
            preset.texture = Some(texture);
            preset.set(param::TEXTURE_STRENGTH, self.grain);
        }
        if self.mix > 0.0 {
            let mut mixing = Mixing::new(self.mix);
            if let Some((load, pull, blur)) = self.wet {
                mixing.load = load;
                mixing.pull = pull;
                mixing.blur = blur;
            }
            preset.mix = Some(mixing);
        }
        if let Some((range, opacity, darkness, blur)) = self.watercolor {
            extra(&mut preset, paint_field::WATERCOLOR, &[1]);
            preset.set(paint_key::WATERCOLOR_RANGE, range);
            preset.set(paint_key::WATERCOLOR_OPACITY, opacity);
            preset.set(paint_key::WATERCOLOR_DARKNESS, darkness);
            preset.set(paint_key::WATERCOLOR_BLUR, blur);
        }
        let (on, min) = self.size_pressure;
        if on || min != 0.0 {
            preset.dynamics.push(
                Binding::new(param::SIZE, input::PRESSURE)
                    .range(min, 1.0)
                    .switched(on),
            );
        }
        if self.opacity_pressure {
            preset
                .dynamics
                .push(Binding::new(param::OPACITY, input::PRESSURE).range(self.opacity_min, 1.0));
        }
        if self.size_jitter > 0.0 {
            preset.dynamics.push(
                Binding::new(param::SIZE, input::RANDOM)
                    .range(1.0, 1.0 - self.size_jitter.min(1.0)),
            );
        }
        if self.follow {
            preset.dynamics.push(
                Binding::new(param::ANGLE, input::DIRECTION)
                    .range(0.0, 360.0)
                    .added(),
            );
        }
        if self.turn_jitter > 0.0 {
            let reach = self.turn_jitter.min(1.0) * 180.0;
            preset.dynamics.push(
                Binding::new(param::ANGLE, input::RANDOM)
                    .range(-reach, reach)
                    .added(),
            );
        }
        // Last, the bindings the 0.0.75 text has no word for, so a tip
        // read back from that text and given them again ([`keep_unsaid`])
        // holds them in the same order.
        if let Some(min) = self.density_pressure {
            preset.set(paint_key::PAINT_DENSITY, 1.0);
            preset
                .dynamics
                .push(Binding::new(paint_key::PAINT_DENSITY, input::PRESSURE).range(min, 1.0));
        }
        if self.worn {
            preset
                .dynamics
                .push(Binding::new(param::SPACING, input::RANDOM).range(0.53, 1.36));
        }
        preset.tip = match self.shape {
            Some(name) => TipSource::Images {
                pictures: std::iter::once(&name)
                    .chain(self.more)
                    .map(|name| PictureRef::Named((*name).to_owned()))
                    .collect(),
                pick: Pick::Random,
                keep_colors: false,
            },
            None => TipSource::Round,
        };
        preset.engine = match (&preset.tip, self.ribbon) {
            (TipSource::Images { .. }, true) => EngineKind::Ribbon,
            (TipSource::Images { .. }, false) => EngineKind::Dab,
            (TipSource::Round, _) if preset.build_up || self.mix > 0.0 => EngineKind::Dab,
            (TipSource::Round, _) => EngineKind::Stroke,
        };
        if let Some(name) = self.blender {
            preset.engine = EngineKind::Blend(name.to_owned());
        }
        preset
    }
}

/// Sets the field `key` of `preset` to `bytes`.
fn extra(preset: &mut BrushPreset, key: &str, bytes: &[u8]) {
    if let Some(slot) = preset.extra.iter_mut().find(|(k, _)| k == key) {
        slot.1 = bytes.to_vec();
    } else {
        preset.extra.push((key.to_owned(), bytes.to_vec()));
    }
}

/// Every built-in brush, tool by tool in [`TOOLS`] order, each tool's in
/// the order its Sub Tool palette lists them.
#[must_use]
pub fn builtin() -> Vec<BrushPreset> {
    CATALOG.to_vec()
}

/// Build the immutable catalog once, without consulting the library.
#[expect(
    clippy::too_many_lines,
    reason = "one pass from top to bottom; split up, its steps would be read out of order"
)]
fn make_builtin() -> Vec<BrushPreset> {
    use AntiAlias::{None as Hard, Strong, Weak};
    use TextureMode::{Height, Multiply, Subtract};
    let pen = |id: &str, name: &str, size: f32| Make::csp(id, name, "Pen", size);
    let marker = |id: &str, name: &str, size: f32| Make::csp(id, name, "Marker", size);
    let pencil = |id: &str, name: &str, size: f32| Make::csp(id, name, "Pencil", size);
    let pastel = |id: &str, name: &str, size: f32| Make::csp(id, name, "Pastel", size);
    let watercolor = |id: &str, name: &str, size: f32| Make::csp(id, name, "Watercolor", size);
    let thick = |id: &str, name: &str, size: f32| Make::csp(id, name, "Thick paint", size);
    let ink = |id: &str, name: &str, size: f32| Make::csp(id, name, "Ink", size);
    let airbrush = |id: &str, name: &str, size: f32| Make::csp(id, name, "Airbrush", size);
    let eraser = |id: &str, name: &str, size: f32| Make::csp(id, name, "Eraser", size).eraser();
    // The Blend tool's blenders: no paint of their own, the size the pen
    // does not change, a soft round tip.
    let blend = |id: &str, name: &str, blender: &'static str| {
        Make::csp(id, name, "Blend", 60.0)
            .blender(blender)
            .hardness(0.5)
            .no_size_pressure()
            .stabilization(2)
    };
    let effect = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Effect", shape, size, spacing)
    };
    let flower = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Flower", shape, size, spacing)
    };
    let hatching = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Hatching", shape, size, spacing)
    };
    let nature = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Nature", shape, size, spacing)
    };
    let building =
        |id: &str, name: &'static str, size: f32| Make::deco(id, name, "Building", name, size, 1.0);
    let texture = |id: &str, name: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Texture", name, size, spacing)
    };
    let clothing = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Clothing", shape, size, spacing)
    };
    let lines = |id: &str, name: &str, shape: &'static str, size: f32, spacing: f32| {
        Make::deco(id, name, "Lines", shape, size, spacing)
    };
    // Shapes scattered about the stroke, each turned and sized its own way.
    let scattered = |make: Make| make.scatter(1.0).size_jitter(0.55).turn_jitter(1.0);

    vec![
        // The Pen tool in Clip Studio Paint's order. Only the G-pen
        // starts without correction, for small cleanup marks.
        pen("sue.pen.g_pen", "G-pen", 10.0).tapered().direct(),
        pen("sue.pen.grainy_g_pen", "Grainy G-pen", 10.0)
            .shape("Sue grainy nib")
            .spacing(0.065)
            .follow()
            .pressure_min(0.05)
            .grain(0.21)
            .paper("grain", Subtract, 0.52)
            .stabilization(10),
        pen("sue.pen.mapping_pen", "Mapping pen", 10.0)
            .tapered()
            .pressure_min(0.05)
            .stabilization(10)
            .flick(),
        pen("sue.pen.turnip_pen", "Turnip pen", 8.0)
            .tapered()
            .pressure_min(0.3)
            .stabilization(10)
            .flick(),
        pen("sue.pen.textured_pen", "Textured pen", 12.0)
            .shape("Sue etched nib")
            .spacing(0.069)
            .follow()
            .hardness(0.6)
            .aa(Weak)
            .pressure_min(0.2)
            .grain(0.35)
            // The same ink at full coverage, with paper showing
            // through the soft rim where the tip just grazes it.
            .paper("grain", Subtract, 1.0)
            .stabilization(10),
        // 1.2 mm in Clip Studio, at 350 dpi.
        pen("sue.pen.rough_pen", "Rough pen", 17.0)
            .shape("Sue ragged nib")
            .worn_edge()
            .spacing(0.071)
            .follow()
            .aa(Weak)
            .pressure_min(0.2)
            .grain(0.27)
            .paper("grain", Subtract, 0.69)
            .stabilization(10),
        pen("sue.pen.calligraphy", "Calligraphy", 30.0)
            .tapered()
            .aa(Weak)
            .flat(0.2, 40.0)
            .pressure_min(0.4)
            .stabilization(10),
        marker("sue.pen.fineliner", "Fineliner", 10.0)
            .tapered()
            .no_size_pressure()
            .stabilization(10),
        marker("sue.pen.felt_pen", "Felt pen", 20.0)
            .shape("Sue felt wedge")
            .spacing(0.069)
            .opacity(0.9)
            .aa(Weak)
            .no_size_pressure()
            .stabilization(10),
        marker("sue.pen.dot_pen", "Dot pen", 1.0)
            .no_size_pressure()
            .aa(Hard)
            .at_least_one(),
        marker("sue.pen.flat_marker", "Flat marker", 40.0)
            .shape("Sue chisel")
            .spacing(0.026)
            .opacity(0.7)
            .flat(0.3, 60.0)
            .aa(Weak)
            .no_size_pressure()
            .stabilization(10),
        // Pixel art: whole pixels, straight from the pen.
        Make::csp("sue.pen.pixel", "Pixel pen", "Pixel", 1.0)
            .no_size_pressure()
            .aa(Hard)
            .at_least_one()
            .direct()
            .pixel(PixelShape::Square, true),
        Make::csp("sue.pen.dither", "Dither pen", "Pixel", 8.0)
            .no_size_pressure()
            .aa(Hard)
            .at_least_one()
            .direct()
            .pixel(PixelShape::Round, false)
            .dithered(),
        Make::csp("sue.pen.shade", "Shade pen", "Pixel", 4.0)
            .no_size_pressure()
            .aa(Hard)
            .at_least_one()
            .direct()
            .pixel(PixelShape::Round, false)
            .shading(),
        // Each pass leaves a fresh deposit over some shared paper tooth.
        // Take maximum coverage within a stroke, then apply the tooth
        // once. A little turn breaks up parallel rows of identical dabs.
        // Leave more valleys open even at full pressure. The remaining
        // 15% of plain coverage keeps a fine, filtered tip legible.
        pencil("sue.pencil.pencil", "Pencil", 10.0)
            .medium(DryMedium::Graphite)
            .flag(paint_field::STATIONARY_TOOTH)
            .shape(GRAPHITE)
            .worn_edge()
            .spacing(0.057)
            .turn_jitter(0.052)
            .aa(Weak)
            .grain(0.85)
            .paper("grain", Height, 0.48)
            .paper_angle(23.0)
            .set(paint_key::TEXTURE_BRIGHTNESS, -0.16)
            .set(paint_key::TEXTURE_CONTRAST, 0.33)
            .pressure_min(0.5)
            .opacity_pressure_min(0.2)
            .stabilization(10),
        pencil("sue.pencil.mechanical_pencil", "Mechanical pencil", 5.0)
            .shape("Sue fine lead")
            .worn_edge()
            .spacing(0.063)
            .turn_jitter(0.018)
            .medium(DryMedium::Mechanical)
            .tapered()
            .aa(Weak)
            .grain(0.7)
            .paper("grain", Subtract, 1.0)
            .set(paint_key::TEXTURE_CONTRAST, 0.20)
            .pressure_min(0.6)
            .opacity_pressure_min(0.25)
            .stabilization(10),
        pencil("sue.pencil.charcoal", "Charcoal", 20.0)
            .shape("Sue charcoal edge")
            .worn_edge()
            .spacing(0.084)
            .medium(DryMedium::Charcoal)
            .flat(0.72, 34.0)
            .turn_jitter(0.038)
            .aa(Weak)
            .hardness(0.6)
            .grain(0.67)
            .paper("grain", Subtract, 0.78)
            .pressure_min(0.5)
            .opacity_pressure_min(0.4)
            .stabilization(10),
        // Wax and chalk sit on the paper's tooth and skip its valleys:
        // crisp specks of paper show through even a firm stroke.
        pastel("sue.pencil.crayon", "Crayon", 24.0)
            .shape("Sue worn wax")
            .worn_edge()
            .spacing(0.085)
            .medium(DryMedium::Crayon)
            .flat(0.82, 22.0)
            .turn_jitter(0.064)
            .tapered()
            .aa(Weak)
            .hardness(0.8)
            .grain(0.73)
            .paper("grain", Subtract, 0.83)
            .set(paint_key::TEXTURE_CONTRAST, 0.18)
            .pressure_min(0.6)
            .opacity_pressure_min(0.5)
            .stabilization(10),
        pastel("sue.pencil.pastel", "Pastel", 40.0)
            .shape("Sue pastel side")
            .worn_edge()
            .spacing(0.071)
            .medium(DryMedium::Pastel)
            .tapered()
            .hardness(0.5)
            .aa(Hard)
            .grain(0.65)
            .paper("grain", Subtract, 0.82)
            .mix(0.5)
            .wet(0.85, 0.3, 0.2)
            .pressure_min(0.6)
            .opacity_pressure_min(0.3)
            .stabilization(10),
        pastel("sue.pencil.chalk", "Chalk", 30.0)
            .shape("Sue chalk block")
            .worn_edge()
            .spacing(0.075)
            .medium(DryMedium::Chalk)
            .flat(0.78, 15.0)
            .turn_jitter(0.037)
            .hardness(0.85)
            .aa(Weak)
            .grain(0.68)
            .paper("grain", Height, 0.72)
            // Leave some chalk dust visible at full pressure too.
            .set(paint_key::TEXTURE_BRIGHTNESS, -0.135)
            .pressure_min(0.7)
            .opacity_pressure_min(0.5)
            .stabilization(10),
        // The Brush tool: watercolor, thick paint and ink brushes.
        watercolor("sue.brush.round_watercolor", "Round watercolor brush", 60.0)
            .shape("Sue round tuft")
            .spacing(0.065)
            .follow()
            .hardness(0.75)
            .opacity(0.8)
            .aa(Weak)
            .grain(0.3)
            .paper("cold-press", Subtract, 1.5)
            .wet_paper()
            .flag(paint_field::WATERCOLOR_FOLLOW_SIZE)
            .watercolor(10.0, 0.6, 0.5, 1.5)
            .pressure_min(0.35)
            .opacity_pressure_min(0.6)
            .tapers(10.0, 30.0)
            .stabilization(2),
        watercolor("sue.brush.flat_watercolor", "Flat watercolor brush", 70.0)
            .shape("Sue flat wash")
            .hardness(0.8)
            .opacity(0.8)
            .flat(0.35, 70.0)
            // Place dabs by the narrow dimension to keep a tilted brush's
            // outside curve smooth at real drawing sizes.
            .spacing(0.03)
            .aa(Weak)
            .grain(0.3)
            .paper("cold-press", Subtract, 1.5)
            .wet_paper()
            .flag(paint_field::WATERCOLOR_FOLLOW_SIZE)
            .watercolor(8.0, 0.6, 0.5, 1.0)
            .pressure_min(0.5)
            .opacity_pressure_min(0.6)
            .stabilization(10),
        thick("sue.brush.gouache", "Gouache", 60.0)
            .shape("Sue gouache filbert")
            .set(paint_key::BRISTLES, 0.56)
            .spacing(0.05)
            .follow()
            .hardness(0.9)
            .mix(0.6)
            .wet(0.96, 0.25, 0.0)
            .density_pressure(0.25)
            .aa(Weak)
            .pressure_min(0.60)
            .tapers(10.0, 25.0)
            .stabilization(2),
        thick("sue.brush.oil_paint", "Oil paint", 60.0)
            .shape("Sue oil bristle")
            .set(paint_key::BRISTLES, 0.84)
            .spacing(0.05)
            .follow()
            .hardness(0.85)
            .mix(0.6)
            .wet(0.8, 0.5, 0.05)
            .density_pressure(0.4)
            .aa(Weak)
            .grain(0.12)
            .paper("canvas", Subtract, 1.0)
            .wet_paper()
            .pressure_min(0.16)
            .stabilization(2),
        thick("sue.brush.thick_oil_paint", "Thick oil paint", 60.0)
            .shape("Sue loaded hog")
            .set(paint_key::BRISTLES, 0.53)
            .spacing(0.05)
            .follow()
            .hardness(0.9)
            .mix(0.8)
            .wet(0.75, 0.65, 0.0)
            .density_pressure(0.6)
            .aa(Weak)
            .grain(0.2)
            .paper("canvas", Subtract, 1.5)
            .wet_paper()
            .pressure_min(0.36)
            .stabilization(2),
        watercolor("sue.brush.wet_wash", "Wet wash", 40.0)
            // Carry color through the soft mop. Settle a translucent
            // stain on cold press once, after pickup, including at turns.
            .shape("Sue wash mop")
            .spacing(0.075)
            .follow()
            .hardness(0.3)
            .build_up()
            .flow(0.5)
            .mix(0.7)
            .wet(0.45, 0.4, 0.6)
            .pigment()
            .grain(0.28)
            .paper("cold-press", Subtract, 1.5)
            .wet_paper()
            .flag(paint_field::WATERCOLOR_FOLLOW_SIZE)
            .watercolor(10.5, 0.49, 0.4, 1.35)
            .set(paint_key::WATERCOLOR_POOLING, 0.82)
            .density_pressure(0.2)
            .aa(Hard)
            .stabilization(10),
        ink("sue.brush.brush_pen", "Brush pen", 40.0)
            .shape("Sue sumi point")
            .spacing(0.05)
            .follow()
            .tapers(60.0, 100.0)
            .pressure_min(0.05)
            .stabilization(10)
            .flick(),
        ink("sue.brush.dry_ink", "Dry ink", 40.0)
            .shape("Sue dry ink")
            .set(paint_key::BRISTLES, 0.98)
            .spacing(0.05)
            .follow()
            .aa(Strong)
            .grain(0.23)
            .paper("grain", Height, 0.83)
            .tapers(40.0, 80.0)
            .pressure_min(0.1)
            .stabilization(10),
        ink("sue.brush.watery_ink", "Watery ink", 50.0)
            .shape("Sue wet bamboo")
            .spacing(0.05)
            .follow()
            .hardness(0.7)
            .aa(Strong)
            .watercolor(6.0, 0.6, 0.35, 1.0)
            .pressure_min(0.4)
            .opacity_pressure_min(0.3)
            .stabilization(10),
        // Many small dots scattered over a band, each its own size, larger
        // as the pen presses harder.
        thick("sue.brush.pointillism", "Pointillism", 16.0)
            .mix(0.5)
            .aa(Weak)
            .spacing(0.45)
            .scatter(2.0)
            .size_jitter(0.5)
            .shape("Dot")
            .pressure_min(0.5)
            .stabilization(6),
        // The Airbrush tool, with Clip Studio Paint's defaults; its spray
        // particles are scattered dots.
        airbrush("sue.airbrush.soft", "Soft", 150.0)
            .hardness(0.0)
            .build_up()
            .flow(0.06)
            .no_size_pressure()
            .opacity_pressure(),
        // A spray can: each dab a puff of fine drops gathered toward its
        // middle, so a tap is a puff too.
        airbrush("sue.airbrush.spray", "Spray", 100.0)
            .build_up()
            .spacing(0.12)
            .spray(0.035, 24.0, 0.35)
            .no_size_pressure()
            .opacity_pressure(),
        airbrush("sue.airbrush.droplet", "Droplet", 30.0)
            .spacing(2.0)
            .scatter(3.0)
            .size_jitter(0.85)
            .shape("Dot")
            .no_size_pressure(),
        // Scrapes a screen tone: a soft spray that takes the paint away
        // in a halftone of dots, more of them the harder it presses (full
        // guide 00:27:43).
        airbrush("sue.airbrush.tone_scraping", "Tone scraping", 120.0)
            .eraser()
            .hardness(0.0)
            .build_up()
            .flow(0.12)
            .flag(paint_field::TONE)
            .set(paint_key::TONE_CELL, 6.0)
            .set(paint_key::TONE_ANGLE, 45.0)
            .no_size_pressure()
            .opacity_pressure(),
        // The Decoration tool: shapes scattered about the stroke, or
        // running along it and turning with it, in groups as Clip Studio
        // Paint lists its own (effect, flower, clothing, lines).
        scattered(effect("sue.decoration.stars", "Stars", "Star", 36.0, 1.4)),
        scattered(effect(
            "sue.decoration.hearts",
            "Hearts",
            "Heart",
            34.0,
            1.4,
        )),
        effect("sue.decoration.sparkles", "Sparkles", "Sparkle", 40.0, 1.3)
            .scatter(1.2)
            .size_jitter(0.7),
        effect("sue.decoration.snow", "Snow", "Snowflake", 30.0, 1.6)
            .scatter(1.6)
            .size_jitter(0.65)
            .turn_jitter(1.0),
        flower("sue.decoration.flowers", "Flowers", "Flower", 40.0, 1.15)
            .scatter(0.7)
            .size_jitter(0.4)
            .turn_jitter(1.0),
        flower("sue.decoration.leaves", "Leaves", "Leaf", 34.0, 0.8)
            .follow()
            .scatter(0.35)
            .size_jitter(0.35)
            .turn_jitter(0.2),
        effect("sue.decoration.bubbles", "Bubbles", "Bubble", 36.0, 1.3)
            .scatter(1.4)
            .size_jitter(0.75),
        // Ink thrown at the page.
        effect("sue.decoration.splatter", "Splatter", "Splatter", 70.0, 1.0)
            .scatter(0.9)
            .size_jitter(0.7)
            .turn_jitter(1.0),
        // Hatching by hand: patches of pen lines, each turned its own way,
        // darker where the pen goes over them again.
        hatching(
            "sue.decoration.cross_hatching",
            "Cross hatching",
            "Hatching",
            70.0,
            0.38,
        )
        .scatter(0.3)
        .size_jitter(0.15)
        .turn_jitter(1.0),
        hatching("sue.decoration.gauze", "Gauze", "Gauze", 70.0, 0.5)
            .scatter(0.25)
            .size_jitter(0.15)
            .turn_jitter(1.0),
        hatching(
            "sue.decoration.rope_hatching",
            "Rope hatching",
            "Rope hatching",
            44.0,
            1.0,
        )
        .ribbon(),
        // Plants and weather for backgrounds.
        nature("sue.decoration.grass", "Grass", "Grass", 70.0, 0.32)
            .scatter(0.12)
            .size_jitter(0.5)
            .turn_jitter(0.05),
        nature("sue.decoration.foliage", "Foliage", "Foliage", 90.0, 0.32)
            .scatter(0.6)
            .size_jitter(0.5)
            .turn_jitter(1.0),
        nature("sue.decoration.vine", "Vine", "Vine", 46.0, 1.0).ribbon(),
        nature("sue.decoration.clouds", "Clouds", "Cloud", 180.0, 0.14)
            .scatter(0.4)
            .size_jitter(0.6)
            .turn_jitter(1.0)
            .build_up()
            .flow(0.3)
            .opacity_pressure(),
        nature("sue.decoration.rain", "Rain", "Rain", 120.0, 0.3)
            .scatter(1.5)
            .size_jitter(0.6),
        clothing("sue.decoration.chain", "Chain", "Chain link", 26.0, 0.72).follow(),
        clothing("sue.decoration.lace", "Lace", "Scallop", 30.0, 0.9).follow(),
        clothing("sue.decoration.stitches", "Stitches", "Stitch", 16.0, 1.5).follow(),
        lines("sue.decoration.dotted_line", "Dotted line", "Dot", 8.0, 2.0),
        lines(
            "sue.decoration.dashed_line",
            "Dashed line",
            "Stitch",
            22.0,
            1.25,
        )
        .follow(),
        // Ribbons: one band bent along the whole stroke.
        clothing("sue.decoration.rope", "Rope", "Rope", 24.0, 1.0).ribbon(),
        clothing("sue.decoration.braid", "Braid", "Braid", 40.0, 1.0).ribbon(),
        clothing("sue.decoration.zipper", "Zipper", "Zipper", 24.0, 1.0).ribbon(),
        clothing("sue.decoration.rickrack", "Rickrack", "Rickrack", 24.0, 1.0).ribbon(),
        lines(
            "sue.decoration.film_strip",
            "Film strip",
            "Film strip",
            40.0,
            0.8,
        )
        .ribbon(),
        lines(
            "sue.decoration.checkered_band",
            "Checkered band",
            "Checkered band",
            20.0,
            1.0,
        )
        .ribbon(),
        clothing(
            "sue.decoration.stitched_ribbon",
            "Stitched ribbon",
            "Stitched ribbon",
            26.0,
            1.0,
        )
        .ribbon(),
        clothing(
            "sue.decoration.lace_ribbon",
            "Lace ribbon",
            "Scallop",
            26.0,
            1.0,
        )
        .ribbon(),
        // Buildings and streets for backgrounds: bands drawn in pen
        // lines, and a skyline that takes other houses for every dab.
        building("sue.decoration.brick_wall", "Brick wall", 160.0).ribbon(),
        building("sue.decoration.cobbles", "Cobbles", 160.0).ribbon(),
        building("sue.decoration.roof_tiles", "Roof tiles", 160.0).ribbon(),
        building("sue.decoration.windows", "Windows", 180.0).ribbon(),
        building("sue.decoration.wooden_fence", "Wooden fence", 120.0).ribbon(),
        building("sue.decoration.chain_link_fence", "Chain-link fence", 140.0).ribbon(),
        building("sue.decoration.railing", "Railing", 120.0).ribbon(),
        building("sue.decoration.power_lines", "Power lines", 240.0).ribbon(),
        building("sue.decoration.distant_city", "Distant city", 200.0)
            .spacing(0.94)
            .varied(&[
                "Distant city 2",
                "Distant city 3",
                "Distant city 4",
                "Distant city 5",
            ]),
        // Surfaces: concrete and rust in dabs that turn by chance, bark
        // along a trunk and cloth in bands.
        texture("sue.decoration.concrete", "Concrete", 220.0, 0.45)
            .turn_jitter(1.0)
            .varied(&["Concrete 2", "Concrete 3"]),
        texture("sue.decoration.rust", "Rust", 160.0, 0.45)
            .size_jitter(0.7)
            .turn_jitter(1.0)
            .varied(&["Rust 2", "Rust 3"]),
        texture("sue.decoration.bark", "Bark", 200.0, 1.0).ribbon(),
        texture("sue.decoration.cloth", "Cloth", 160.0, 1.0).ribbon(),
        // The Eraser tool, with Clip Studio Paint's defaults.
        eraser("sue.eraser.hard", "Hard", 30.0)
            .no_size_pressure()
            .stabilization(10),
        eraser("sue.eraser.soft", "Soft", 50.0)
            .hardness(0.01)
            .build_up()
            .flow(0.3)
            .no_size_pressure()
            .stabilization(10),
        eraser("sue.eraser.rough", "Rough", 100.0)
            .grain(0.6)
            .stabilization(10),
        // Clip Studio Paint's Vector eraser: up to intersection.
        eraser("sue.eraser.vector", "Vector", 3.0)
            .aa(Hard)
            .no_size_pressure()
            .vector_erase(1)
            .stabilization(10),
        eraser("sue.eraser.kneaded", "Kneaded eraser", 50.0)
            .opacity(0.9)
            .flow(0.75)
            .build_up()
            .grain(0.5)
            .aa(Weak)
            .opacity_pressure()
            .stabilization(2),
        // Erases every visible layer it can at once, not only the
        // current one (crash course tip 23).
        eraser("sue.eraser.multiple_layers", "Multiple layers", 30.0)
            .flag(paint_field::ALL_LAYERS)
            .no_size_pressure()
            .stabilization(10),
        // On a vector layer it takes a line away up to where it crosses
        // another, so the overhang of crossing lines goes in one touch
        // (crash course, V-9).
        eraser("sue.eraser.snap", "Snap eraser", 10.0)
            .aa(Hard)
            .no_size_pressure()
            .vector_erase(1)
            .stabilization(10),
        // The eraser of pixel art.
        Make::csp("sue.eraser.pixel", "Pixel eraser", "Pixel", 1.0)
            .eraser()
            .no_size_pressure()
            .aa(Hard)
            .at_least_one()
            .direct()
            .pixel(PixelShape::Square, false),
        // The Blend tool's blenders, beside Sue Paint's own Blur, Finger
        // Tip and Copy stamp (crash course CC-5, full guide 00:28:00).
        // Clip Studio's tools of the same names were watched for what
        // they do; the numbers are Sue's own (`paint::wet::BLENDERS`).
        blend("sue.blend.blend", "Blend", "blend"),
        blend("sue.blend.painterly", "Painterly blender", "painterly").hardness(0.8),
        blend("sue.blend.wet_bleed", "Wet bleed blender", "wet-bleed").hardness(0.3),
        // Works the paint as far as the paper's tooth lets it, dab by
        // dab: the grain shows in the blend, never a pixel left untouched.
        blend("sue.blend.textured", "Textured blender", "textured")
            .hardness(0.7)
            .grain(1.0)
            .paper("rough", Multiply, 1.0)
            .set(paint_key::TEXTURE_CONTRAST, 0.5)
            .flag(paint_field::TEXTURE_PER_DAB),
        blend(
            "sue.blend.soothing_watercolor",
            "Soothing watercolor",
            "soothing-watercolor",
        )
        .hardness(0.0),
    ]
    .into_iter()
    .map(Make::done)
    .collect()
}

/// `true` when the 0.0.75 text has a word for `binding` (size and
/// opacity following pressure, speed, tilt or chance; the turn following
/// the direction, the pen's lean or chance).
#[must_use]
pub fn legacy_says(binding: &Binding) -> bool {
    let multiplied = binding.combine != sue_model::brush::Combine::Add;
    match binding.param.as_str() {
        param::SIZE | param::OPACITY => {
            multiplied
                && [input::PRESSURE, input::SPEED, input::TILT, input::RANDOM]
                    .contains(&binding.input.as_str())
        }
        param::ANGLE => {
            !multiplied
                && [input::DIRECTION, input::TILT_DIRECTION, input::RANDOM]
                    .contains(&binding.input.as_str())
        }
        _ => false,
    }
}

/// `read`, a tip read from its 0.0.75 text ([`BrushPreset::from_legacy_text`]),
/// given back what `base` (the preset it was made from) holds and that
/// text has no word for: the paint behaviours and their numbers, the
/// paper's choice, size, turn and mode, how the mixing carries, drags
/// and softens, and the bindings of other parameters. What the text
/// does say is the text's. So a person who changes a built-in brush's
/// size keeps its paper, its watercolor edge and how it mixes.
#[must_use]
pub fn keep_unsaid(base: &BrushPreset, mut read: BrushPreset) -> BrushPreset {
    for (key, bytes) in &base.extra {
        if read.extra(key).is_none() && !key.starts_with(BrushPreset::LEGACY) {
            read.extra.push((key.clone(), bytes.clone()));
        }
    }
    for (key, value) in &base.params {
        read.params.entry(key.clone()).or_insert(*value);
    }
    if let (Some(texture), Some(kept)) = (&mut read.texture, &base.texture)
        && texture.source == kept.source
    {
        texture.scale = kept.scale;
        texture.rotation = kept.rotation;
        texture.mode = kept.mode;
    }
    if let (Some(mixing), Some(kept)) = (&mut read.mix, &base.mix) {
        mixing.load = kept.load;
        mixing.pull = kept.pull;
        mixing.blur = kept.blur;
    }
    // The old text names the first picture and counts the others.
    if let (TipSource::Images { pictures, .. }, TipSource::Images { pictures: kept, .. }) =
        (&mut read.tip, &base.tip)
        && kept.len() > 1
        && pictures.first() == kept.first()
    {
        let count = format!("{}shape_count", BrushPreset::LEGACY);
        let said = kept.len().to_string();
        if let Some(at) = read
            .extra
            .iter()
            .position(|(key, bytes)| *key == count && *bytes == said.as_bytes())
        {
            read.extra.remove(at);
            pictures.clone_from(kept);
        }
    }
    // The old text has no word for a blender: it stays one.
    if matches!(base.engine, EngineKind::Blend(_)) {
        read.engine = base.engine.clone();
    }
    for binding in &base.dynamics {
        let has = read
            .dynamics
            .iter()
            .any(|b| b.param == binding.param && b.input == binding.input);
        if !legacy_says(binding) && !has {
            read.dynamics.push(binding.clone());
        }
    }
    read
}

/// `preset` as the text the 0.0.75 engine reads (`Tip::to_text` of
/// `sue-picture`, `key=value` pairs joined by semicolons), every key in
/// the order that engine writes them. [`BrushPreset::from_legacy_text`]
/// reads it back. What the old engine has no word for is left out.
#[must_use]
pub fn legacy_text(preset: &BrushPreset) -> String {
    let value = |key: &str| STANDARD.value(preset, key).unwrap_or(0.0);
    let flag = |on: bool| if on { "1" } else { "0" }.to_owned();
    let legacy = |key: &str| {
        preset
            .extra(&format!("{}{key}", BrushPreset::LEGACY))
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
    };
    // A size binding to random that runs from 1 down is a jitter, not a
    // dynamic of 0.0.75's own.
    let jitter = |binding: &Binding| {
        binding.param == param::SIZE
            && binding.input == input::RANDOM
            && binding.min == 1.0
            && binding.max < 1.0
    };
    let find = |param: &str, input: &str| {
        preset
            .dynamics
            .iter()
            .find(|binding| binding.param == param && binding.input == input && !jitter(binding))
    };
    let added = |input: &str| {
        preset.dynamics.iter().find(|binding| {
            binding.param == param::ANGLE
                && binding.input == input
                && binding.combine == sue_model::brush::Combine::Add
                && binding.on
        })
    };
    let (shape, keep_colors, count) = match &preset.tip {
        TipSource::Images {
            pictures,
            keep_colors,
            ..
        } => (
            pictures.first().and_then(|picture| match picture {
                PictureRef::Named(name) => Some(name.as_str()),
                PictureRef::Hash(_) => None,
            }),
            *keep_colors,
            pictures.len().max(1),
        ),
        TipSource::Round => (None, legacy("keep_colors") == Some("1"), 1),
    };
    let count = legacy("shape_count")
        .and_then(|text| text.parse::<usize>().ok())
        .unwrap_or(count);
    let ribbon = preset.engine == EngineKind::Ribbon || legacy("ribbon") == Some("1");
    let taper = &preset.taper;
    let color = &preset.color;
    let mut out: Vec<(String, String)> = vec![
        ("size".into(), value(param::SIZE).to_string()),
        ("opacity".into(), value(param::OPACITY).to_string()),
        ("hardness".into(), value(param::HARDNESS).to_string()),
        (
            "aa".into(),
            match preset.antialias {
                AntiAlias::None => "0",
                AntiAlias::Weak => "1",
                AntiAlias::Medium => "2",
                AntiAlias::Strong => "3",
            }
            .into(),
        ),
        ("spacing".into(), value(param::SPACING).to_string()),
        ("build_up".into(), flag(preset.build_up)),
        ("flow".into(), value(param::FLOW).to_string()),
        (
            "grain".into(),
            if preset.texture.is_some() {
                value(param::TEXTURE_STRENGTH)
            } else {
                0.0
            }
            .to_string(),
        ),
        ("screen_size".into(), flag(preset.size_on_screen)),
        ("at_least_one".into(), flag(preset.min_width >= 1.0)),
        ("eraser".into(), flag(preset.erase)),
        ("taper_start".into(), taper.start.to_string()),
        ("taper_end".into(), taper.end.to_string()),
        (
            "taper_mode".into(),
            match taper.mode {
                TaperMode::Length => "0",
                TaperMode::Percent => "1",
                TaperMode::Fade => "2",
            }
            .into(),
        ),
        ("taper_size".into(), flag(taper.size)),
        ("taper_opacity".into(), flag(taper.opacity)),
        ("taper_by_speed".into(), flag(taper.by_speed)),
        (
            "mix".into(),
            preset.mix.map_or(0.0, |mix| mix.amount).to_string(),
        ),
        ("follow".into(), flag(added(input::DIRECTION).is_some())),
        (
            "follow_tilt".into(),
            flag(added(input::TILT_DIRECTION).is_some()),
        ),
        ("angle".into(), value(param::ANGLE).to_string()),
        ("scatter".into(), value(param::SCATTER).to_string()),
        (
            "size_jitter".into(),
            preset
                .dynamics
                .iter()
                .find(|binding| jitter(binding))
                .map_or(0.0, |binding| {
                    shortest(
                        1.0 - binding.max,
                        |jitter| 1.0 - jitter.min(1.0),
                        binding.max,
                    )
                })
                .to_string(),
        ),
        (
            "turn_jitter".into(),
            added(input::RANDOM)
                .map_or(0.0, |binding| {
                    shortest(
                        binding.max / 180.0,
                        |jitter| jitter.min(1.0) * 180.0,
                        binding.max,
                    )
                })
                .to_string(),
        ),
        ("ribbon".into(), flag(ribbon)),
        ("keep_colors".into(), flag(keep_colors)),
        ("shape_count".into(), count.to_string()),
        ("jitter.tip".into(), flag(color.tip)),
        ("jitter.hue".into(), color.hue.to_string()),
        ("jitter.saturation".into(), color.saturation.to_string()),
        ("jitter.value".into(), color.luminosity.to_string()),
        ("jitter.sub".into(), color.sub.to_string()),
        ("jitter.stroke".into(), flag(color.stroke)),
        ("jitter.stroke_hue".into(), color.stroke_hue.to_string()),
        (
            "jitter.stroke_saturation".into(),
            color.stroke_saturation.to_string(),
        ),
        (
            "jitter.stroke_value".into(),
            color.stroke_luminosity.to_string(),
        ),
    ];
    for (name, param) in [("size_by", param::SIZE), ("opacity_by", param::OPACITY)] {
        for (legacy, input) in [
            ("pressure", input::PRESSURE),
            ("velocity", input::SPEED),
            ("tilt", input::TILT),
            ("random", input::RANDOM),
        ] {
            let binding = find(param, input)
                .filter(|binding| binding.combine != sue_model::brush::Combine::Add);
            out.push((
                format!("{name}.{legacy}"),
                flag(binding.is_some_and(|binding| binding.on)),
            ));
            out.push((
                format!("{name}.{legacy}_min"),
                binding.map_or(0.0, |binding| binding.min).to_string(),
            ));
            if legacy != "random" {
                out.push((
                    format!("{name}.{legacy}_curve"),
                    binding
                        .map_or(sue_model::Response::LINEAR, |binding| binding.curve)
                        .to_string(),
                ));
            }
        }
    }
    if let Some(name) = shape {
        out.push(("shape".into(), name.replace([';', '='], " ")));
    }
    out.iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(";")
}

/// The number with the fewest decimals near `guess` that `rule` turns
/// into exactly `target`, so a setting the old text held as `0.4` and
/// the model as `1 - 0.4` reads `0.4` again; `guess` when none does.
fn shortest(guess: f32, rule: impl Fn(f32) -> f32, target: f32) -> f32 {
    (1..=9)
        .map(|digits| {
            // Tens multiplied, not the system's powi: the replay scan
            // keeps system math out of sue-brush.
            let scale = (0..digits).fold(1.0_f64, |scale, _| scale * 10.0);
            ((f64::from(guess) * scale).round() / scale) as f32
        })
        .find(|candidate| rule(*candidate) == target)
        .unwrap_or(guess)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_legacy_text_reads_back_to_the_same_preset() {
        for preset in builtin() {
            let read = BrushPreset::from_legacy_text(&legacy_text(&preset));
            let mut back = keep_unsaid(&preset, read);
            back.id.clone_from(&preset.id);
            back.name.clone_from(&preset.name);
            back.group.clone_from(&preset.group);
            back.input = preset.input;
            assert_eq!(back, preset, "{}", preset.id);
        }
    }

    #[test]
    fn a_changed_tip_keeps_what_its_text_has_no_word_for() {
        let base = find("sue.brush.gouache").unwrap();
        let mut read = BrushPreset::from_legacy_text(&legacy_text(&base));
        read.set(param::SIZE, 120.0);
        let back = keep_unsaid(&base, read);
        assert_eq!(back.value(param::SIZE), Some(120.0), "the text's own");
        assert_eq!(back.mix, base.mix, "how it mixes");
        assert!(
            back.dynamics
                .iter()
                .any(|b| b.param == paint_key::PAINT_DENSITY && b.input == input::PRESSURE),
            "the density of paint still follows pressure"
        );
        let crayon = find("sue.pencil.crayon").unwrap();
        let back = keep_unsaid(
            &crayon,
            BrushPreset::from_legacy_text(&legacy_text(&crayon)),
        );
        assert_eq!(back.texture, crayon.texture, "its paper's size and mode");
        assert_eq!(
            back.extra(paint_field::TEXTURE_PAPER),
            Some(b"grain".as_slice())
        );
    }

    #[test]
    fn every_brush_has_the_character_its_name_promises() {
        let b = |id: &str| find(id).unwrap_or_else(|| panic!("{id}"));
        let behaviours = |id: &str| crate::paint::Behaviours::from_preset(&b(id));
        // Grain from a paper for the pencils, crayons, pastels, chalk.
        for id in [
            "sue.pencil.pencil",
            "sue.pencil.mechanical_pencil",
            "sue.pencil.charcoal",
            "sue.pencil.crayon",
            "sue.pencil.pastel",
            "sue.pencil.chalk",
        ] {
            let s = behaviours(id).texture.expect("paper grain").settings;
            assert!(s.follow_size && s.vary_stroke, "{id}");
        }
        // Fixed paper stays registered across presses. Only the pigment wanders.
        for id in [
            "sue.brush.round_watercolor",
            "sue.brush.flat_watercolor",
            "sue.brush.oil_paint",
            "sue.brush.thick_oil_paint",
        ] {
            let settings = behaviours(id);
            assert!(settings.dry_medium.is_none(), "{id}");
            let texture = settings.texture.unwrap().settings;
            assert!(
                texture.follow_size && texture.vary_stroke && texture.wet_deposit,
                "{id}"
            );
            assert_eq!(settings.edge_follows_size, id.ends_with("watercolor"));
        }
        // Watercolor pools at its edge and is transparent.
        for id in ["sue.brush.round_watercolor", "sue.brush.flat_watercolor"] {
            assert!(behaviours(id).watercolor.is_some(), "{id}: an edge");
            assert!(b(id).mix.is_none(), "{id}: the edge needs a whole stroke");
        }
        // Gouache covers as fully as the pen presses, and mixes.
        let gouache = b("sue.brush.gouache");
        assert!(gouache.mix.is_some_and(|m| m.load < 1.0 && m.amount > 0.0));
        assert!(
            gouache
                .dynamics
                .iter()
                .any(|d| d.on && d.param == paint_key::PAINT_DENSITY && d.input == input::PRESSURE)
        );
        // A brush pen tapers in and out, by speed (a mouse's too).
        let pen = b("sue.brush.brush_pen");
        assert!(pen.taper.start > 0.0 && pen.taper.end > pen.taper.start);
        assert!(pen.taper.by_speed);
        // Markers lay even ink that is not quite opaque, and a flat one
        // is a chisel.
        for id in ["sue.pen.felt_pen", "sue.pen.flat_marker"] {
            let opacity = b(id).value(param::OPACITY).unwrap_or(1.0);
            assert!(opacity < 1.0 && !b(id).build_up, "{id}");
        }
        assert!(b("sue.pen.flat_marker").value(param::ASPECT).unwrap_or(1.0) < 0.5);
        assert!(b("sue.pen.calligraphy").value(param::ASPECT).unwrap_or(1.0) < 0.5);
    }

    #[test]
    fn ids_are_unique_stable_and_name_their_tool() {
        let presets = builtin();
        let mut ids: Vec<&str> = presets.iter().map(|preset| preset.id.as_str()).collect();
        assert_eq!(ids.len(), 89);
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), presets.len(), "no id twice");
        for preset in &presets {
            assert!(tool_of(preset).is_some(), "{}", preset.id);
            assert!(!preset.group.is_empty(), "{}", preset.id);
            assert!(
                preset.id[4..]
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == '_' || c == '.'),
                "{}",
                preset.id
            );
        }
        // Tools in palette order, never interleaved.
        let tools: Vec<&str> = presets.iter().filter_map(tool_of).collect();
        let mut seen: Vec<&str> = tools.clone();
        seen.dedup();
        assert_eq!(seen, TOOLS);
        assert_eq!(
            find("sue.pen.g_pen").map(|preset| preset.name),
            Some("G-pen".into())
        );
        assert_eq!(of_tool("airbrush").len(), 4);
        assert_eq!(of_tool("blend").len(), 5);
    }

    #[test]
    fn preset_lookups_are_isolated_and_keep_the_original_bytes_in_order() {
        let fresh = make_builtin();
        for original in fresh.iter().rev() {
            let mut copy = find(&original.id).expect("a shipped brush");
            assert_eq!(copy.to_bytes(), original.to_bytes());
            copy.set(param::SIZE, 999.0);
            copy.extra.clear();
            assert_eq!(find(&original.id).unwrap().to_bytes(), original.to_bytes());
        }
        let mut pens = of_tool("pen");
        pens[0].name.clear();
        let from_tools: Vec<_> = TOOLS.iter().flat_map(|tool| of_tool(tool)).collect();
        assert_eq!(from_tools, fresh);
        assert_eq!(builtin(), fresh);
        assert!(find("unknown").is_none());
        assert!(of_tool("unknown").is_empty());
    }

    #[test]
    fn every_built_in_brush_round_trips_its_bytes() {
        for preset in builtin() {
            assert_eq!(
                BrushPreset::from_bytes(&preset.to_bytes()).as_ref(),
                Ok(&preset),
                "{}",
                preset.id
            );
        }
    }

    #[test]
    fn the_vector_eraser_says_how_it_erases() {
        assert_eq!(vector_erase(&find("sue.eraser.vector").unwrap()), 1);
        assert_eq!(vector_erase(&find("sue.eraser.hard").unwrap()), 0);
    }
}

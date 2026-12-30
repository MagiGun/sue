//! Separate the edges and lighting of a 3D layer into editable layers.
//! The preview and final export use the same edge and tone calculations.

use sue_core::txn::{SetProperty, SpawnEntity};
use sue_core::{Arena, CHILD, Entity, EntityId, PixelFormat, RasterTile2D, Relation};
use sue_model::{class, picture};

use super::{Buffers, View3D};
use crate::doc::{self, Edit, LinesAndTones};
use crate::{effects, vector};

/// The 3D-specific parts of Convert to Lines and Tones. The regular
/// [`LinesAndTones`] settings choose the output layers and dot screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink3D {
    /// Outline width, in pixels at full resolution.
    pub width: f32,
    /// Minimum angle between faces for a fold line, in degrees.
    pub crease: f32,
    /// Straight sRGB line color.
    pub color: [u8; 3],
    /// Line opacity from zero to one.
    pub opacity: f32,
    /// Trace the contours as editable strokes.
    pub vector: bool,
    /// Include a surface's own colors and texture in the tone values.
    pub materials: bool,
    /// Include the shadow on the floor when the light casts one.
    pub floor: bool,
    /// Multiply tone density by this much.
    pub density: f32,
}

impl Ink3D {
    /// Start with the current outline and lighting.
    #[must_use]
    pub fn of(view: &View3D) -> Self {
        Self {
            width: view.line_width.clamp(1.0, 32.0),
            crease: view.crease,
            color: view.line_color,
            opacity: view.line_opacity,
            vector: false,
            materials: true,
            floor: view.floor,
            density: 1.0,
        }
    }

    /// The opacity channel of the tone layer controls the area of the
    /// dots. A dimly lit dark surface needs more ink than white clay.
    #[must_use]
    pub fn tone_at(&self, buffers: &Buffers, at: usize) -> f32 {
        let darkness = if buffers.covered(at) {
            let mut lit = buffers.light[at];
            if self.materials
                && let Some([r, g, b]) = buffers.color.get(at)
            {
                lit *= 0.2126 * r + 0.7152 * g + 0.0722 * b;
            }
            let fog = buffers.fog.get(at).copied().unwrap_or_default();
            let cover = buffers.cover.get(at).copied().unwrap_or(1.0);
            (1.0 - lit) * (1.0 - fog) * cover
        } else if self.floor {
            buffers.floor.get(at).copied().unwrap_or_default() * 0.38
        } else {
            0.0
        };
        (darkness * self.density).clamp(0.0, 1.0)
    }

    fn opacity_at(&self, fog: &[f32], at: usize) -> f32 {
        self.opacity * (1.0 - fog.get(at).copied().unwrap_or_default())
    }

    /// The separable geometry mask in the layer's line color. Trace
    /// before fading the mask so even a faint pencil line is editable.
    #[must_use]
    pub fn line_pixels(&self, buffers: &Buffers, trace: bool) -> Vec<u8> {
        let lines = super::lines(buffers, self.width.clamp(1.0, 32.0), self.crease);
        let [r, g, b] = self.color;
        let mut out = Vec::with_capacity(lines.len() * 4);
        for (at, amount) in lines.into_iter().enumerate() {
            let opacity = if trace {
                1.0
            } else {
                self.opacity_at(&buffers.fog, at)
            };
            out.extend_from_slice(&[r, g, b, (amount * opacity * 255.0).round() as u8]);
        }
        out
    }

    /// Convert once at full size, placing the new layers directly over
    /// the model in its folder. The original stays editable and hidden.
    ///
    /// # Errors
    /// Returns a message if no output was requested, the model is no
    /// longer available, or the selected lines could not be traced.
    pub fn convert(
        &self,
        arena: &Arena,
        picture_id: EntityId,
        layer: EntityId,
        settings: &LinesAndTones,
    ) -> Result<(Edit, EntityId), String> {
        self.convert_at(arena, picture_id, layer, settings, None)
    }

    /// Extract the visible pose and lens for this frame. The generated
    /// line and tone layers are still artwork.
    ///
    /// # Errors
    /// As for [Self::convert], including invalid layers and settings.
    pub fn convert_at(
        &self,
        arena: &Arena,
        picture_id: EntityId,
        layer: EntityId,
        settings: &LinesAndTones,
        time: Option<sue_core::Time>,
    ) -> Result<(Edit, EntityId), String> {
        if !settings.lines && !settings.tones {
            return Err(tr!("lt-3d-empty"));
        }
        let entity = arena.get_by_id(layer).map_err(|_| tr!("pick-a-3d-layer"))?;
        let tile = doc::raster(arena, layer).ok_or_else(|| tr!("pick-a-3d-layer"))?;
        let size = [tile.width(), tile.height()];
        if entity.class() != super::CLASS
            || !doc::layers(arena, picture_id)
                .iter()
                .any(|info| info.id == layer)
            || arena.get_by_id(picture_id).ok().and_then(picture::size) != Some(size)
        {
            return Err(tr!("move-layer-back-into-place-merge"));
        }
        let mut view = time
            .and_then(|time| crate::anim::motion::light::view_at(arena, layer, time))
            .unwrap_or_else(|| View3D::of(entity));
        let actor =
            time.and_then(|time| crate::anim::motion::figure::displayed(arena, layer, time));
        // A line pass needs only geometry, normals and fog. Skip both
        // shadow passes when the artist only wants outlines.
        view.shadows &= settings.tones;
        view.floor &= settings.tones && self.floor;
        let mut buffers = super::buffers_at(arena, layer, &view, size, actor.as_ref())
            .ok_or_else(|| tr!("n-3d-layer-has-no-model"))?;
        // Release the full-size 3D channels as each pass finishes.
        // The trace and vector rasterizer must not keep them alive.
        buffers.guide = Vec::new();
        if !settings.lines {
            buffers.normal = Vec::new();
        }
        let mut made = Vec::with_capacity(2);
        let raster = |pixels| {
            RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels)
                .map_err(|error| error.to_string())
        };
        if settings.tones {
            let mut pixels = Vec::with_capacity(buffers.depth.len() * 4);
            for at in 0..buffers.depth.len() {
                let ink = (self.tone_at(&buffers, at) * 255.0).round() as u8;
                pixels.extend_from_slice(&[0, 0, 0, ink]);
            }
            let tones = Entity::new(tr!("tones"), raster(pixels)?)
                .with_class(class::LAYER)
                .with_property(effects::TONE, true)
                .with_property(effects::TONE_SOURCE, 1_i64)
                .with_property(effects::TONE_LINES, f64::from(settings.frequency))
                .with_property(effects::TONE_ANGLE, f64::from(settings.angle))
                .with_property(effects::TONE_SHAPE, i64::from(settings.shape))
                .with_property(effects::TONE_LEVELS, i64::from(settings.levels));
            made.push(tones);
        }
        if settings.lines {
            buffers.light = Vec::new();
            buffers.cover = Vec::new();
            buffers.color = Vec::new();
            buffers.floor = Vec::new();
            let pixels = self.line_pixels(&buffers, self.vector);
            let fog = std::mem::take(&mut buffers.fog);
            drop(buffers);
            let lines = if self.vector {
                let [w, h] = size;
                let mut lines = vector::trace(&pixels, w, h);
                drop(pixels);
                if lines.is_empty() {
                    return Err(tr!("there-nothing-layer-trace"));
                }
                for line in &mut lines {
                    for sample in &mut line.samples {
                        let index = sample.at[1] as usize * w as usize + sample.at[0] as usize;
                        sample.alpha *= self.opacity_at(&fog, index);
                    }
                }
                drop(fog);
                let drawn =
                    vector::render(&lines, w, h).ok_or_else(|| tr!("the-lines-cannot-be-drawn"))?;
                Entity::new(tr!("lines"), drawn)
                    .with_class(vector::CLASS)
                    .with_ext(vector::to_geometry(&lines))
            } else {
                Entity::new(tr!("lines"), raster(pixels)?).with_class(class::LAYER)
            };
            made.push(lines);
        }
        let active = made.last().ok_or_else(|| tr!("lt-3d-empty"))?.id();
        let offset = picture::LayerStyle::of(entity).offset;
        let (orders, folder) = doc::landing(arena, picture_id, Some(layer), made.len());
        let mut edit = Edit::new(tr!("convert-to-lines-and-tones"));
        for (mut output, order) in made.into_iter().zip(orders) {
            if offset != [0; 2] {
                output = output
                    .with_property(picture::X, offset[0])
                    .with_property(picture::Y, offset[1]);
            }
            let id = output.id();
            let mut spawn = SpawnEntity::new(output)
                .with_relation(Relation::new(picture_id, CHILD, id).ordered(order));
            if let Some(folder) = folder {
                spawn = spawn.with_relation(Relation::new(folder, doc::MEMBER, id));
            }
            edit = edit.then(spawn);
        }
        Ok((
            edit.then(SetProperty::new(layer, picture::VISIBLE, false)),
            active,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::{new_layer, render_buffers, shape};
    use sue_core::ReversibleTransaction;

    fn example() -> (Arena, EntityId, EntityId, EntityId) {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 104,
            height: 84,
            ..doc::NewPicture::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let model = Entity::empty("Cube", class::MODEL).with_ext(shape(0));
        let (mut add, layer) = new_layer(&arena, picture, None, "Cube", model).unwrap();
        add.apply(&mut arena).unwrap();
        let (mut insert, folder) = doc::new_folder(&arena, picture, Some(layer), true);
        insert.apply(&mut arena).unwrap();
        doc::set(layer, picture::X, 7_i64)
            .apply(&mut arena)
            .unwrap();
        (arena, picture, layer, folder)
    }

    #[test]
    fn tones_reflect_material_fog_coverage_and_a_floor_shadow() {
        let view = View3D {
            floor: true,
            ..View3D::default()
        };
        let mut ink = Ink3D::of(&view);
        let mut buffers = Buffers {
            size: [2, 1],
            depth: vec![1., f32::INFINITY],
            normal: vec![[0., 0., 1.]; 2],
            light: vec![0.8, 0.0],
            color: vec![[0.25; 3]; 2],
            fog: vec![0.5, 0.0],
            floor: vec![0., 0.75],
            cover: vec![0.5, 0.0],
            faint: Vec::new(),
            guide: Vec::new(),
            region: [0, 0, 2, 1],
        };
        assert!((ink.tone_at(&buffers, 0) - 0.2).abs() < 0.0001);
        assert!((ink.tone_at(&buffers, 1) - 0.285).abs() < 0.0001);
        ink.floor = false;
        ink.materials = false;
        assert_eq!(ink.tone_at(&buffers, 1), 0.0);
        assert!((ink.tone_at(&buffers, 0) - 0.05).abs() < 0.0001);
        buffers.fog[0] = 1.0;
        assert_eq!(ink.tone_at(&buffers, 0), 0.0);
        assert_eq!(ink.line_pixels(&buffers, false)[3], 0);
    }

    #[test]
    fn faint_colored_lines_are_traceable_and_the_outputs_keep_their_folder() {
        let (mut arena, picture, layer, folder) = example();
        let mut ink = Ink3D::of(&View3D::default());
        ink.color = [20, 90, 224];
        ink.opacity = 0.25;
        let settings = LinesAndTones {
            frequency: 42.,
            angle: -21.,
            levels: 5,
            shape: 2,
            ..LinesAndTones::default()
        };
        for vector in [false, true] {
            ink.vector = vector;
            let (mut convert, active) = ink.convert(&arena, picture, layer, &settings).unwrap();
            convert.apply(&mut arena).unwrap();
            let members = doc::members(&arena, picture, folder);
            assert_eq!(members.len(), 3);
            assert_eq!([members[0], members[2]], [layer, active]);
            assert!(!picture::LayerStyle::of(arena.get_by_id(layer).unwrap()).visible);
            let tones = arena.get_by_id(members[1]).unwrap();
            let effects = effects::Effects::of(tones, 420.0);
            let (cell, angle) = effects.tone.unwrap();
            assert_eq!(
                (
                    cell,
                    effects.tone_shape,
                    effects.tone_levels,
                    effects.tone_source
                ),
                (10., 2, 5, 1)
            );
            assert!((angle.to_degrees() + 21.0).abs() < 0.01);
            let lines = arena.get_by_id(active).unwrap();
            for entity in [tones, lines] {
                assert_eq!(picture::LayerStyle::of(entity).offset, [7, 0]);
            }
            if vector {
                assert_eq!(lines.class(), vector::CLASS);
                let paths = vector::lines(lines.ext::<sue_model::Geometry>().unwrap());
                assert!(!paths.is_empty());
                assert!(
                    paths
                        .iter()
                        .flat_map(|path| &path.samples)
                        .all(|s| (s.alpha - 0.25).abs() < 0.001)
                );
            } else {
                let pixels = doc::raster(&arena, active).unwrap().bytes().unwrap();
                assert!(pixels.as_chunks::<4>().0.contains(&[20, 90, 224, 64]));
            }
            convert.revert(&mut arena).unwrap();
            assert_eq!(doc::members(&arena, picture, folder), vec![layer]);
            assert!(picture::LayerStyle::of(arena.get_by_id(layer).unwrap()).visible);
        }
    }

    #[test]
    fn lines_only_and_tones_only_make_one_layer_each() {
        let (mut arena, picture, layer, folder) = example();
        let ink = Ink3D::of(&View3D::default());
        let mut settings = LinesAndTones {
            lines: false,
            tones: false,
            ..LinesAndTones::default()
        };
        assert!(ink.convert(&arena, picture, layer, &settings).is_err());
        for tones in [false, true] {
            settings.lines = !tones;
            settings.tones = tones;
            let (mut convert, active) = ink.convert(&arena, picture, layer, &settings).unwrap();
            convert.apply(&mut arena).unwrap();
            assert_eq!(doc::members(&arena, picture, folder), vec![layer, active]);
            assert_eq!(
                effects::Effects::of(arena.get_by_id(active).unwrap(), 300.)
                    .tone
                    .is_some(),
                tones
            );
            convert.revert(&mut arena).unwrap();
        }
    }

    #[test]
    fn a_thicker_outline_increases_ink_coverage() {
        let view = View3D::default();
        let mut ink = Ink3D::of(&view);
        let buffers = render_buffers(&shape(0).to_mesh(), &view, [96, 80]);
        let area = |ink: Ink3D| {
            ink.line_pixels(&buffers, false)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| u32::from(p[3]))
                .sum::<u32>()
        };
        ink.width = 1.;
        let thin = area(ink);
        ink.width = 4.;
        assert!(area(ink) > thin * 2);
    }
}

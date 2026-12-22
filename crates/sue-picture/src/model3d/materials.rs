//! Material slots and texture coordinates retained when a model is read.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::three::Finish;
use sue_core::{Color, ColorSpace, Value};

use super::{Encoded, Entity, MATERIALS, Parsed, source_of};

mod texture_export;

/// One material used by the model. Two materials may have the same name
/// or picture. Their slot numbers, in order of first use, distinguish them.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSlot {
    /// Name in the source file. Empty for an unnamed material.
    pub name: String,
    /// Base color as shown (RGB, 0 to 1), before vertex colors and texture.
    pub color: [f32; 3],
    /// Original surface response and texture channels.
    pub finish: Finish,
    /// Width and height of the material's decoded base color picture.
    pub picture: Option<[u32; 2]>,
    /// Number of triangles using this material.
    pub faces: usize,
    /// Number of triangles with finite, nondegenerate texture coordinates.
    pub mapped: usize,
}

/// The immutable material assignments and UVs of a model. Clones share
/// the decoded model, independent of its pose, display colors or lighting.
#[derive(Clone)]
pub struct Materials(Arc<Parsed>, Edits);

impl Materials {
    /// The source's own primitive order, including a plain OBJ's UV seams.
    pub(crate) fn surface(
        &self,
        model: &Entity,
        place: &super::Placement,
    ) -> Option<(super::Surface, ([f32; 3], f32))> {
        super::surface_from(model, place, &self.0)
    }

    /// Reads the embedded source only. No sidecar files are consulted.
    #[must_use]
    pub fn of(model: &Entity) -> Option<Self> {
        let (_, parsed) = source_of(model.ext::<Encoded>()?)?;
        let edits = Edits::of(model, &parsed);
        Some(Self(parsed, edits))
    }

    /// Material slots in order of first use.
    #[must_use]
    pub fn slots(&self) -> &[MaterialSlot] {
        &self.0.slots
    }

    /// Material slot of a triangle in the decoded model.
    #[must_use]
    pub fn slot_of(&self, face: usize) -> Option<usize> {
        self.0.slot_of.get(face).map(|&n| n as usize)
    }

    /// Texture coordinates in triangle corner order, before wrapping.
    /// Missing, nonfinite or collapsed mappings cannot be painted.
    #[must_use]
    pub fn uv_of(&self, face: usize) -> Option<[[f32; 2]; 3]> {
        coordinates(&self.0.uvs, self.0.tris.as_chunks::<3>().0.get(face)?)
    }

    /// The current base color, in sRGB, before shading and texture.
    #[must_use]
    pub fn color(&self, slot: usize) -> Option<[u8; 3]> {
        let base = self.0.slots.get(slot)?.color;
        Some(
            self.1
                .0
                .get(&slot)
                .and_then(|e| e.color)
                .unwrap_or_else(|| base.map(|v| (v * 255.0).round() as u8)),
        )
    }

    /// Whether a source texture is present and enabled on this slot.
    #[must_use]
    pub fn shows_picture(&self, slot: usize) -> bool {
        self.0.slots.get(slot).is_some_and(|s| s.picture.is_some())
            && !self.1.0.get(&slot).is_some_and(|e| e.hidden)
    }

    /// Borrow the decoded source image without rebuilding the surface.
    /// Each face of a material references the same color texture.
    pub(crate) fn picture_for(&self, face: usize) -> Option<&crate::three::Texture> {
        let index = *self.0.skins.get(face)?;
        self.0.textures.get(index as usize).map(Arc::as_ref)
    }

    /// Whether the user has overridden this material.
    #[must_use]
    pub fn changed(&self, slot: usize) -> bool {
        self.1.0.contains_key(&slot)
    }

    /// Change a slot's base color. Source vertex colors remain in effect.
    pub fn set_color(&mut self, slot: usize, color: [u8; 3]) {
        if let Some(base) = self.0.slots.get(slot) {
            self.1.0.entry(slot).or_default().color =
                (color != base.color.map(|v| (v * 255.0).round() as u8)).then_some(color);
            self.1.tidy(slot);
        }
    }

    /// Effective metallic and roughness factors before texture modulation.
    #[must_use]
    pub fn finish(&self, slot: usize) -> Option<[f32; 2]> {
        let source = self.0.slots.get(slot)?.finish;
        Some(
            self.1
                .0
                .get(&slot)
                .and_then(|e| e.finish)
                .unwrap_or([source.metallic, source.roughness]),
        )
    }

    /// Edit this slot only. Texture channels continue to modulate the factors.
    pub fn set_finish(&mut self, slot: usize, factors: [f32; 2]) {
        if factors.into_iter().all(f32::is_finite)
            && let Some(base) = self.0.slots.get(slot)
        {
            let factors = factors.map(|v| v.clamp(0., 1.));
            self.1.0.entry(slot).or_default().finish =
                (factors != [base.finish.metallic, base.finish.roughness]).then_some(factors);
            self.1.tidy(slot);
        }
    }

    /// Show or hide just this material's source texture.
    pub fn show_picture(&mut self, slot: usize, show: bool) {
        if self.0.slots.get(slot).is_some_and(|s| s.picture.is_some()) {
            self.1.0.entry(slot).or_default().hidden = !show;
            self.1.tidy(slot);
        }
    }

    /// Restore just this material's original color, finish and texture.
    pub fn reset(&mut self, slot: usize) {
        self.1.0.remove(&slot);
    }

    /// Overrides to store on the model in [`MATERIALS`]. Nothing is
    /// written into the source file or the decoded model.
    #[must_use]
    pub fn value(&self) -> Value {
        Value::Map(
            self.1
                .0
                .iter()
                .map(|(slot, edit)| {
                    let mut props = BTreeMap::new();
                    if let Some([r, g, b]) = edit.color {
                        props.insert("color".to_owned(), Value::Color(Color::srgb8(r, g, b)));
                    }
                    if let Some([metal, rough]) = edit.finish {
                        props.insert("metallic".to_owned(), Value::from(f64::from(metal)));
                        props.insert("roughness".to_owned(), Value::from(f64::from(rough)));
                    }
                    if edit.hidden {
                        props.insert("hidden".to_owned(), Value::Bool(true));
                    }
                    (slot.to_string(), Value::Map(props))
                })
                .collect(),
        )
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Override {
    color: Option<[u8; 3]>,
    finish: Option<[f32; 2]>,
    hidden: bool,
}

pub(super) fn has_edits(model: &Entity) -> bool {
    matches!(model.property(MATERIALS), Some(Value::Map(map)) if !map.is_empty())
}

#[derive(Clone, Default)]
pub(super) struct Edits(BTreeMap<usize, Override>);

impl Edits {
    fn tidy(&mut self, slot: usize) {
        if self.0.get(&slot) == Some(&Override::default()) {
            self.0.remove(&slot);
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn of(model: &Entity, parsed: &Parsed) -> Self {
        let Some(Value::Map(map)) = model.property(MATERIALS) else {
            return Self::default();
        };
        Self(
            map.iter()
                .filter_map(|(slot, item)| {
                    let slot = slot.parse::<usize>().ok()?;
                    let base = parsed.slots.get(slot)?;
                    let Value::Map(item) = item else { return None };
                    let color = match item.get("color") {
                        Some(Value::Color(c)) => Some(
                            c.to_space(ColorSpace::Srgb)
                                .rgb
                                .map(|v| (v * 255.0).round() as u8),
                        ),
                        _ => None,
                    };
                    let hidden = base.picture.is_some()
                        && item.get("hidden").and_then(Value::as_bool) == Some(true);
                    let factor = |key: &str| {
                        item.get(key)
                            .and_then(Value::as_f64)
                            .filter(|x| x.is_finite())
                            .map(|x| x.clamp(0., 1.) as f32)
                    };
                    let finish = factor("metallic")
                        .zip(factor("roughness"))
                        .map(|(m, r)| [m, r]);
                    let edit = Override {
                        color,
                        hidden,
                        finish,
                    };
                    (edit != Override::default()).then_some((slot, edit))
                })
                .collect(),
        )
    }

    pub(super) fn key(&self) -> u64 {
        if self.0.is_empty() {
            return 0;
        }
        let mut bytes = Vec::new();
        for (&slot, edit) in &self.0 {
            bytes.extend((slot as u32).to_le_bytes());
            bytes.push(u8::from(edit.color.is_some()) | (u8::from(edit.hidden) << 1));
            bytes.extend(edit.color.unwrap_or_default());
            bytes.push(u8::from(edit.finish.is_some()));
            for factor in edit.finish.unwrap_or_default() {
                bytes.extend(factor.to_le_bytes());
            }
        }
        super::hash(&bytes)
    }

    /// Every primitive owns its vertex range. The rig keeps the original
    /// indices, while the smooth static model has a vertex per corner.
    pub(super) fn colors(&self, parsed: &Parsed, folded: bool) -> Vec<[f32; 3]> {
        let mut factors: Vec<_> = parsed.slots.iter().map(|s| s.color).collect();
        for (&slot, edit) in &self.0 {
            if let Some(rgb) = edit.color {
                factors[slot] = rgb.map(|v| f32::from(v) / 255.0);
            }
        }
        let mut result = if folded {
            Vec::with_capacity(parsed.tris.len())
        } else {
            vec![[1.; 3]; parsed.points.len()]
        };
        for (&slot, tri) in parsed.slot_of.iter().zip(parsed.tris.as_chunks::<3>().0) {
            let base = factors[slot as usize];
            for &at in tri {
                let tint = parsed.colors.get(at as usize).copied().unwrap_or([1.; 3]);
                let color = [0, 1, 2].map(|k| base[k] * tint[k]);
                if folded {
                    result.push(color);
                } else {
                    result[at as usize] = color;
                }
            }
        }
        result
    }

    pub(super) fn finishes(&self, parsed: &Parsed) -> Arc<[Finish]> {
        let mut factors: Vec<_> = parsed.slots.iter().map(|s| s.finish).collect();
        for (&slot, edit) in &self.0 {
            if let Some([metallic, roughness]) = edit.finish {
                factors[slot].metallic = metallic;
                factors[slot].roughness = roughness;
            }
        }
        if factors.iter().all(|f| *f == Finish::default()) {
            return Arc::default();
        }
        parsed
            .slot_of
            .iter()
            .map(|&s| factors[s as usize])
            .collect()
    }

    pub(super) fn skins(&self, parsed: &Parsed) -> Vec<u32> {
        let mut skins = parsed.skins.clone();
        if !skins.is_empty() && self.0.values().any(|edit| edit.hidden) {
            for (skin, &slot) in skins.iter_mut().zip(&parsed.slot_of) {
                if self.0.get(&(slot as usize)).is_some_and(|e| e.hidden) {
                    *skin = u32::MAX;
                }
            }
        }
        skins
    }
}

pub(super) fn coordinates(uvs: &[[f32; 2]], tri: &[u32; 3]) -> Option<[[f32; 2]; 3]> {
    let [a, b, c] = tri.map(|at| uvs.get(at as usize).copied());
    let [a, b, c] = [a?, b?, c?];
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
    (area.is_finite() && area != 0.0).then_some([a, b, c])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{COLORS, file_of, import, sample};
    use sue_core::shared_copies;

    #[test]
    fn finish_factors_and_shared_channel_maps_survive_edits_reset_and_pose() {
        use crate::{figure, three};
        use serde_json::json;
        for skinned in [false, true] {
            let mut json: serde_json::Value =
                serde_json::from_slice(&sample::painted_gltf(skinned)).unwrap();
            let m = &mut json["materials"][0];
            m["pbrMetallicRoughness"]["metallicFactor"] = json!(0.75);
            m["pbrMetallicRoughness"]["roughnessFactor"] = json!(0.5);
            m["pbrMetallicRoughness"]["metallicRoughnessTexture"] = json!({"index":0});
            m["occlusionTexture"] = json!({"index":0, "strength":0.25});
            let model = import(
                serde_json::to_vec(&json).unwrap(),
                "Enamel",
                "gltf",
                &|_| None,
            )
            .unwrap();
            let surface = |model: &Entity| {
                if skinned {
                    let mut pose = figure::Pose::of(model);
                    pose.0[0][2] = 40.;
                    figure::surface(&pose, &figure::Body::of(model))
                } else {
                    crate::model3d::surface_of(model, &three::Placement::default())
                        .unwrap()
                        .0
                }
            };
            let original = surface(&model);
            assert_eq!(original.textures.len(), 1);
            let finish = original.finishes[0];
            // The sample's blue, green, then red texel centers.
            assert_eq!(
                finish.sample(&original.textures, [0.25, 0.75]),
                [0.75, 1., 0.75]
            );
            assert_eq!(
                finish.sample(&original.textures, [0.75, 0.25]),
                [0., 0.5, 0.75]
            );
            assert_eq!(
                finish.sample(&original.textures, [0.25, 0.25]),
                [0., 1., 1.]
            );
            let mut slots = Materials::of(&model).unwrap();
            slots.set_finish(0, [0.2, 0.85]);
            slots.show_picture(0, false);
            let edited = model.clone().with_property(MATERIALS, slots.value());
            let mut restored = Materials::of(&edited).unwrap();
            assert_eq!(restored.finish(0), Some([0.2, 0.85]));
            let updated = surface(&edited);
            assert!(updated.skins.iter().all(|i| *i == u32::MAX));
            assert_eq!(updated.finishes[0].metallic, 0.2);
            assert_eq!(updated.finishes[0].roughness, 0.85);
            assert_eq!(updated.finishes[0].metal_rough, finish.metal_rough);
            assert!(
                surface(&edited.with_property(COLORS, Value::Bool(false)))
                    .finishes
                    .is_empty()
            );
            restored.reset(0);
            assert!(!restored.changed(0));
            assert_eq!(restored.finish(0), Some([0.75, 0.5]));
            assert_eq!(surface(&model).finishes, original.finishes);
        }
    }

    #[test]
    fn slots_without_a_finish_stay_matte_and_edits_are_local() {
        use crate::model3d::{Placement, surface_of};
        let gltf = import(sample::painted_gltf(false), "Matte", "gltf", &|_| None).unwrap();
        let (base, _) = surface_of(&gltf, &Placement::default()).unwrap();
        assert!(base.finishes.is_empty());
        let (obj, _) = sample::painted_obj();
        let model = import(obj, "Plain", "obj", &|_| None).unwrap();
        let mut slots = Materials::of(&model).unwrap();
        assert_eq!(slots.finish(0), Some([0., 1.]));
        slots.set_finish(0, [f32::NAN, 1.]);
        assert!(!slots.changed(0));
        slots.set_finish(0, [2., -1.]);
        let edited = model.with_property(MATERIALS, slots.value());
        let (surface, _) = surface_of(&edited, &Placement::default()).unwrap();
        assert_eq!(surface.finishes.len(), 4);
        for (face, finish) in surface.finishes.iter().enumerate() {
            if slots.slot_of(face) == Some(0) {
                assert_eq!([finish.metallic, finish.roughness], [1., 0.]);
            } else {
                assert_eq!(*finish, Finish::default());
            }
        }
        slots.set_finish(0, [0., 1.]);
        assert!(!slots.changed(0));
        let again = edited.with_property(MATERIALS, slots.value());
        assert!(surface_of(&again, &Placement::default()).is_none());
    }

    #[test]
    fn obj_explicit_metal_and_roughness_become_retained_material_factors() {
        let data = b"mtllib sample.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Rim\nf 1 2 3\n";
        let model = import(data.to_vec(), "Rim", "obj", &|name| {
            (name == "sample.mtl").then(|| b"newmtl Rim\nPm 0.8\nPr 0.15\n".to_vec())
        })
        .unwrap();
        assert_eq!(Materials::of(&model).unwrap().finish(0), Some([0.8, 0.15]));
        let (bytes, format) = file_of(&model).unwrap();
        let saved = import(bytes.to_vec(), "Rim", format, &|_| None).unwrap();
        assert_eq!(Materials::of(&saved).unwrap().finish(0), Some([0.8, 0.15]));
    }

    #[test]
    fn recoloring_one_slot_preserves_the_others_even_with_duplicate_names_and_shared_images() {
        use crate::model3d::{Placement, surface_of};
        let mut json: serde_json::Value =
            serde_json::from_slice(&sample::painted_gltf(false)).unwrap();
        let mut material = json["materials"][0].clone();
        material["name"] = "Repeat".into();
        material["pbrMetallicRoughness"]["baseColorFactor"] =
            serde_json::json!([1.0, 0.0, 0.0, 1.0]);
        json["materials"] = serde_json::json!([material, material]);
        let first = json["meshes"][0]["primitives"][0].clone();
        let mut second = first.clone();
        second["material"] = 1.into();
        json["meshes"][0]["primitives"] = serde_json::json!([first, second]);
        let model = import(
            serde_json::to_vec(&json).unwrap(),
            "Fabric",
            "gltf",
            &|_| None,
        )
        .unwrap();
        let mut materials = Materials::of(&model).unwrap();
        materials.set_color(0, [0, 255, 0]);
        materials.show_picture(0, false);
        let edited = model.clone().with_property(MATERIALS, materials.value());
        assert_eq!(file_of(&edited), file_of(&model));
        let (surface, _) = surface_of(&edited, &Placement::default()).unwrap();
        assert_eq!(surface.skins, [u32::MAX, u32::MAX, 0, 0]);
        assert_eq!(surface.colors[0][0], 0.0);
        assert!(surface.colors[0][1] > 0.7 && surface.colors[0][1] < 0.75);
        assert_eq!(surface.colors[6][0], surface.colors[0][1]);
        assert_eq!(surface.colors[6][1], 0.0);
        let mut decoded = Materials::of(&edited).unwrap();
        assert_eq!(decoded.color(0), Some([0, 255, 0]));
        assert_eq!(decoded.color(1), Some([255, 0, 0]));
        assert!(!decoded.shows_picture(0) && decoded.shows_picture(1));
        decoded.reset(0);
        assert!(!decoded.changed(0));
        let reset = edited.with_property(MATERIALS, decoded.value());
        assert_eq!(
            surface_of(&model, &Placement::default()),
            surface_of(&reset, &Placement::default())
        );
    }

    #[test]
    fn edited_models_round_trip_and_a_posed_figure_uses_its_edited_material() {
        use crate::figure::{Body, Pose, surface};
        use sue_core::ComponentRegistry;
        use sue_core::codec::{Reader, Writer};
        let mut registry = ComponentRegistry::new();
        sue_model::register(&mut registry);
        for skinned in [false, true] {
            let model = import(sample::painted_gltf(skinned), "Square", "gltf", &|_| None).unwrap();
            let mut edits = Materials::of(&model).unwrap();
            edits.set_color(0, [0, 72, 255]);
            edits.show_picture(0, false);
            let edited = model.clone().with_property(MATERIALS, edits.value());
            let mut out = Writer::new();
            edited.encode(&mut out);
            let bytes = out.into_bytes();
            let back = Entity::decode(&mut Reader::new(&bytes), &registry).unwrap();
            assert_eq!(file_of(&back), file_of(&model));
            assert_eq!(back.property(MATERIALS), edited.property(MATERIALS));
            if skinned {
                let body = Body::of(&back);
                assert_ne!(body.rig, Body::of(&model).rig);
                let mut pose = Pose::of(&back);
                pose.0[0][2] = 45.0;
                let posed = surface(&pose, &body);
                assert_eq!(posed.skins, [u32::MAX, u32::MAX]);
                assert!(posed.colors.iter().all(|c| c[2] > c[1] && c[1] > c[0]));
            }
        }
    }

    #[test]
    fn plain_obj_material_colors_are_editable_without_converting_the_embedded_source() {
        use crate::model3d::{Placement, has_colors, surface_of};
        let (obj, _) = sample::painted_obj();
        let model = import(obj.clone(), "Plain", "obj", &|_| None).unwrap();
        let mut materials = Materials::of(&model).unwrap();
        materials.set_color(1, [0, 0, 255]);
        let edited = model.with_property(MATERIALS, materials.value());
        assert!(has_colors(&edited));
        assert_eq!(file_of(&edited), Some((obj.as_slice(), "obj")));
        let (surface, _) = surface_of(&edited, &Placement::default()).unwrap();
        assert_eq!(surface.colors[0], [1.; 3]);
        assert_eq!(surface.colors[6], [0., 0., 1.]);
    }

    #[test]
    fn slots_keep_duplicate_names_distinct_and_reused_materials_together() {
        for skinned in [false, true] {
            let mut json: serde_json::Value =
                serde_json::from_slice(&sample::painted_gltf(skinned)).unwrap();
            let mut material = json["materials"][0].clone();
            material["name"] = "Fabric".into();
            json["materials"] = serde_json::json!([material, material]);
            let first = json["meshes"][0]["primitives"][0].clone();
            let mut second = first.clone();
            second["material"] = 1.into();
            json["meshes"][0]["primitives"] = serde_json::json!([first, second, first]);
            let model = import(
                serde_json::to_vec(&json).unwrap(),
                "Fabric",
                "gltf",
                &|_| None,
            )
            .unwrap()
            .with_property(COLORS, Value::from(false));
            let map = Materials::of(&model).unwrap();
            assert_eq!(map.slots().len(), 2);
            assert_eq!(map.slots()[0].name, "Fabric");
            assert_eq!(map.slots()[1].name, "Fabric");
            assert_eq!(map.slots()[0].picture, Some([2, 2]));
            assert_eq!(map.slots()[0].mapped, 4);
            assert_eq!(map.slots()[1].faces, 2);
            assert_eq!(map.0.textures.len(), 1);
            assert_eq!(map.0.slot_of, [0, 0, 1, 1, 0, 0]);
            assert_eq!(map.slot_of(6), None);
            assert_eq!(map.uv_of(usize::MAX), None);
            let (bytes, format) = file_of(&model).unwrap();
            let copy = import(bytes.to_vec(), "Again", format, &|_| None).unwrap();
            let copy = Materials::of(&copy).unwrap();
            assert_eq!(copy.slots(), map.slots());
            assert_eq!(copy.uv_of(2), map.uv_of(2));
        }
    }

    #[test]
    fn an_untextured_mesh_keeps_its_uvs_but_invalid_faces_cannot_be_painted() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&sample::painted_gltf(false)).unwrap();
        json["materials"] = serde_json::Value::Null;
        let prim = &mut json["meshes"][0]["primitives"][0];
        prim["attributes"]["COLOR_0"] = serde_json::Value::Null;
        let mut bare = prim.clone();
        bare["attributes"]["TEXCOORD_0"] = serde_json::Value::Null;
        let mapped = prim.clone();
        json["meshes"][0]["primitives"] = serde_json::json!([bare, mapped, bare]);
        let model = import(serde_json::to_vec(&json).unwrap(), "Clay", "gltf", &|_| {
            None
        })
        .unwrap();
        let map = Materials::of(&model).unwrap();
        assert!(map.0.colors.is_empty() && map.0.textures.is_empty());
        assert_eq!(map.slots()[0].faces, 6);
        assert_eq!(map.slots()[0].mapped, 2);
        assert_eq!(map.uv_of(0), None);
        assert_eq!(map.uv_of(2), Some([[0., 1.], [1., 1.], [1., 0.]]));
        assert_eq!(map.uv_of(5), None);
        let mut points = [[0., 1.], [1., 1.], [0., 1.]];
        assert_eq!(coordinates(&points, &[0, 1, 2]), None);
        points[2][1] = f32::NAN;
        assert_eq!(coordinates(&points, &[0, 1, 2]), None);
        assert_eq!(coordinates(&points, &[0, 1, 42]), None);
    }

    #[test]
    fn obj_without_an_mtl_keeps_names_uvs_and_original_bytes() {
        let bytes = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nvt 0 0\nvt 1 0\nvt 0 1\nusemtl Blue cloth\nf 1/1 2/2 3/3\nf 1 2 4\n";
        let model = import(bytes.to_vec(), "Cloth", "obj", &|_| None).unwrap();
        let map = Materials::of(&model).unwrap();
        assert_eq!(map.slots().len(), 1);
        assert_eq!(map.slots()[0].name, "Blue cloth");
        assert_eq!(map.slots()[0].mapped, 1);
        assert_eq!(map.slots()[0].faces, 2);
        assert_eq!(map.uv_of(0), None);
        assert_eq!(map.uv_of(1), Some([[0., 1.], [1., 1.], [0., 0.]]));
        assert_eq!(file_of(&model).unwrap(), (bytes.as_slice(), "obj"));
    }

    #[test]
    fn unchanged_glb_size_and_address_never_hide_a_new_material() {
        let mut json: serde_json::Value =
            serde_json::from_slice(&sample::painted_gltf(false)).unwrap();
        json["materials"][0]["name"] = "WaxRed".into();
        let mut model =
            import(serde_json::to_vec(&json).unwrap(), "Wax", "gltf", &|_| None).unwrap();
        let first = Materials::of(&model).unwrap();
        let file = model.ext_mut::<Encoded>().unwrap();
        let at = file.bytes.windows(6).position(|s| s == b"WaxRed").unwrap();
        let original = file.bytes.as_ptr();
        file.bytes.make_mut()[at..at + 6].copy_from_slice(b"WaxSky");
        assert_eq!(file.bytes.as_ptr(), original);
        assert_eq!(Materials::of(&model).unwrap().slots()[0].name, "WaxSky");
        assert_eq!(first.slots()[0].name, "WaxRed");
    }

    #[test]
    fn editing_a_file_at_the_same_address_and_length_invalidates_the_decoded_model() {
        let (obj, _) = sample::painted_obj();
        let mut model = import(obj, "Pyramid", "obj", &|_| None).unwrap();
        let old = Materials::of(&model).unwrap();
        let file = model.ext_mut::<Encoded>().unwrap();
        let at = file.bytes.windows(3).position(|s| s == b"red").unwrap();
        let original = file.bytes.as_ptr();
        let start = shared_copies();
        file.bytes.make_mut()[at..at + 3].copy_from_slice(b"sky");
        assert_eq!(shared_copies(), start);
        assert_eq!(file.bytes.as_ptr(), original);
        let new = Materials::of(&model).unwrap();
        assert_eq!(old.slots()[0].name, "red");
        assert_eq!(new.slots()[0].name, "sky");
        assert!(!Arc::ptr_eq(&old.0, &new.0));
    }
}

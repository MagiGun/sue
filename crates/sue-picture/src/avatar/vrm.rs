//! An illustrated bust for VRM 0.x hosts. The humanoid drives the paper
//! portrait. Translation, rotation and expression mixing stay with the host.
//! <https://github.com/vrm-c/vrm-specification/blob/master/specification/0.0/README.md>
//! <https://www.vseeface.icu/#required-blendshapes>

mod atlas;
mod bones;
mod buffer;
mod expressions;
mod eyes;
mod layers;
mod springs;
use springs::Springs;

#[cfg(test)]
mod tests;

use super::{Channel, Pose, Rig, Role, Studio};
use buffer::Binary;
use expressions::Faces;
use layers::{Sheet, Space};
use serde_json::{Value, json};

fn too_large() -> String {
    tr!("avatar-vrm-size")
}

/// Performer permission stored in a VRM 0.x file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VrmUser {
    /// Only the author can perform with this character.
    #[default]
    Author,
    /// Performers with explicit permission from the author.
    Licensed,
    /// The author permits anyone to perform with the character.
    Everyone,
}

impl VrmUser {
    /// Menu order and scripting discovery.
    pub const ALL: [Self; 3] = [Self::Author, Self::Licensed, Self::Everyone];

    /// VRM 0.x allowedUserName.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Author => "OnlyAuthor",
            Self::Licensed => "ExplicitlyLicensedPerson",
            Self::Everyone => "Everyone",
        }
    }

    /// Human-readable permission.
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Author => tr!("avatar-vrm-author"),
            Self::Licensed => tr!("avatar-vrm-licensed"),
            Self::Everyone => tr!("avatar-vrm-everyone"),
        }
    }
}

/// Permissions apply to this export. Redistribution stays prohibited.
#[derive(Clone, Debug)]
pub struct VrmOptions {
    /// Artist credit. Leave empty to use "Anonymous".
    pub author: String,
    /// Who may perform with this avatar.
    pub user: VrmUser,
    /// Allow commercial use by the permitted performers.
    pub commercial: bool,
    /// Use the host's VRM spring bones for loose hair and jewelry.
    pub springs: bool,
}

impl Default for VrmOptions {
    fn default() -> Self {
        Self {
            author: String::new(),
            user: VrmUser::Author,
            commercial: false,
            springs: true,
        }
    }
}

impl VrmOptions {
    /// The exact visible credit. No system account or filename is used.
    /// # Errors
    /// The field contains control characters or exceeds 80 characters.
    pub fn credit(&self) -> Result<&str, String> {
        let text = self.author.trim();
        if self.author.chars().any(char::is_control) || self.author.chars().count() > 80 {
            return Err(tr!("avatar-vrm-credit-invalid"));
        }
        Ok(if text.is_empty() { "Anonymous" } else { text })
    }
}

/// The finished GLB and the controls this particular drawing can drive.
pub struct VrmFile {
    /// A self-contained VRM 0.x file, including the poster.
    pub bytes: Vec<u8>,
    /// Texture sheet dimensions.
    pub atlas: [u32; 2],
    /// Some textures needed shrinking for a single 4096-pixel sheet.
    pub reduced: bool,
    /// Actual emitted expression groups, including the neutral pose.
    pub groups: Vec<String>,
    /// Number of moving hair, earring and ribbon drawings.
    pub springs: usize,
}

#[derive(Default)]
struct Writer {
    data: Binary,
    nodes: Vec<Value>,
    scene: Vec<usize>,
    images: Vec<Value>,
    textures: Vec<Value>,
    meshes: Vec<Value>,
    materials: Vec<Value>,
    properties: Vec<Value>,
    faces: Faces,
}

impl Writer {
    fn image(&mut self, png: &[u8]) -> Result<usize, String> {
        let view = self.data.image(png)?;
        let index = self.images.len();
        self.images
            .push(json!({"bufferView":view,"mimeType":"image/png"}));
        self.textures.push(json!({"source":index,"sampler":0}));
        Ok(index)
    }
    fn material(&mut self, layer: &Sheet) -> Result<usize, String> {
        let index = self.materials.len();
        let texture = self.image(&layer.png)?;
        let name = &layer.name;
        self.materials.push(json!({
            "name":name,"alphaMode":"BLEND","doubleSided":false,
            "pbrMetallicRoughness":{"baseColorTexture":{"index":texture},"metallicFactor":0.,"roughnessFactor":1.},
            "extensions":{"KHR_materials_unlit":{}}
        }));
        self.properties.push(json!({
            "name":name,"shader":"VRM/UnlitTransparent","renderQueue":3000,
            "vectorProperties":{"_Color":[1.,1.,1.,1.],"_MainTex":[0.,0.,1.,1.]},
            "floatProperties":{},"textureProperties":{"_MainTex":texture},
            "keywordMap":{"_ALPHABLEND_ON":true},"tagMap":{"RenderType":"Transparent"}
        }));
        Ok(index)
    }
    fn add(&mut self, layer: Sheet) -> Result<(), String> {
        let index = self.meshes.len();
        let count = layer.vertices.len();
        let normal = vec![[0., 0., -1.]; count];
        let positions = self.data.floats(&layer.vertices, true)?;
        let normals = self.data.floats(&normal, false)?;
        let uv = self.data.floats(&layer.uvs, false)?;
        let joints = self.data.joints(&layer.joints)?;
        let weights = self.data.floats(&layer.weights, false)?;
        let material = self.material(&layer)?;
        let indices = self.data.triangles(&layer.triangles)?;
        let mut primitive = json!({
            "attributes":{"POSITION":positions,"NORMAL":normals,"TEXCOORD_0":uv,"JOINTS_0":joints,"WEIGHTS_0":weights},
            "material":material,"indices":indices
        });
        let mut targets = Vec::new();
        let mut names = Vec::new();
        for (clip, deltas) in layer.shapes {
            let stream = self.data.floats(&deltas, true)?;
            self.faces.bind(clip, index, targets.len());
            targets.push(json!({"POSITION":stream}));
            names.push(clip.title());
        }
        let mut item = json!({"name":layer.name});
        if !targets.is_empty() {
            item["weights"] = json!(vec![0.; targets.len()]);
            item["extras"] = json!({"targetNames":names});
            primitive["extras"] = json!({"targetNames":names});
            primitive["targets"] = Value::Array(targets);
        }
        item["primitives"] = Value::Array(vec![primitive]);
        self.meshes.push(item);
        self.scene.push(self.nodes.len());
        self.nodes
            .push(json!({"name":layer.name,"mesh":index,"skin":0}));
        Ok(())
    }
    fn finish(
        mut self,
        title: &str,
        options: &VrmOptions,
        thumbnail: usize,
        groups: Vec<Value>,
        springs: Springs,
    ) -> Result<Vec<u8>, String> {
        let matrices = self.data.floats(&springs.inverse, false)?;
        let first = first_person(self.meshes.len());
        let extension = json!({
            "exporterVersion":"Sue","specVersion":"0.0",
            "meta":{
                "title":title,"author":options.credit()?,"version":"1","contactInformation":"","reference":"",
                "texture":thumbnail,"allowedUserName":options.user.id(),
                "violentUssageName":"Disallow","sexualUssageName":"Disallow","commercialUssageName":if options.commercial{"Allow"}else{"Disallow"},
                "otherPermissionUrl":"","licenseName":"Redistribution_Prohibited","otherLicenseUrl":""
            },
            "humanoid":bones::humanoid(),"firstPerson":first,
            "blendShapeMaster":{"blendShapeGroups":groups},
            "secondaryAnimation":{"boneGroups":springs.groups,"colliderGroups":[]},
            "materialProperties":self.properties
        });
        let doc = json!({
            "asset":{"version":"2.0","generator":"Sue"},
            "extensionsUsed":["VRM","KHR_materials_unlit"],"extensions":{"VRM":extension},
            "scene":0,"scenes":[{"nodes":self.scene}],
            "nodes":self.nodes,"meshes":self.meshes,
            "skins":[{"skeleton":bones::HIPS,"joints":springs.joints,"inverseBindMatrices":matrices}],
            "samplers":[{"magFilter":9729,"minFilter":9729,"wrapS":33071,"wrapT":33071}],
            "textures":self.textures,"images":self.images,"materials":self.materials
        });
        self.data.finish(doc)
    }
}

fn first_person(count: usize) -> Value {
    let meshes = (0..count)
        .map(|i| json!({"mesh":i,"firstPersonFlag":"ThirdPersonOnly"}))
        .collect::<Vec<_>>();
    let axis = json!({"curve":[0.,0.,0.,1.,1.,1.,1.,0.],"xRange":30.,"yRange":1.});
    json!({"firstPersonBone":bones::HEAD,
        "firstPersonBoneOffset":{"x":0.,"y":0.1,"z":0.},
        "meshAnnotations":meshes,
        "lookAtTypeName":"BlendShape","lookAtHorizontalInner":axis,"lookAtHorizontalOuter":axis,
        "lookAtVerticalDown":axis,"lookAtVerticalUp":axis
    })
}

impl Studio {
    /// Encode an illustrated VRM 0.x bust, with expression and credit details.
    /// # Errors
    /// Invalid metadata, a stale rig or a file outside the player budget.
    pub fn vrm(&self, rig: &Rig, options: &VrmOptions) -> Result<VrmFile, String> {
        options.credit()?;
        let title = super::pngtuber::title(&self.puppet.name);
        let mut file = Writer {
            scene: vec![bones::HIPS],
            nodes: bones::nodes(),
            ..Writer::default()
        };
        let size = self.fitted(256);
        let poster = file.image(&self.png(Pose::default(), size)?)?;
        let space = Space::new(self, rig)?;
        let page = atlas::layout(self)?;
        let atlas = page.size;
        let reduced = page.reduced(self);
        let motion = Springs::new(self, rig, &space, &mut file.nodes, options.springs)?;
        let springs = motion.groups.len();
        file.add(space.draw(self, rig, page, &motion)?)?;
        let expressions = file.faces.groups(&rig.expressions);
        let groups = expressions
            .iter()
            .filter_map(|group| group["name"].as_str().map(str::to_owned))
            .collect();
        let bytes = file.finish(&title, options, poster, expressions, motion)?;
        Ok(VrmFile {
            bytes,
            atlas,
            reduced,
            groups,
            springs,
        })
    }

    /// Whether a single, ordered VRM atlas needs smaller texture tiles.
    #[must_use]
    pub fn vrm_reduced(&self) -> bool {
        atlas::layout(self).is_ok_and(|page| page.reduced(self))
    }
}

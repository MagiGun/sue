//! Materials, as in Clip Studio Paint's Material palette: tones, patterns,
//! pictures and brush tips ready to put on the canvas. Sue Paint brings
//! screentones and patterns of its own, drawn at any size; pictures
//! registered with Edit, Register Material are PNG files in the materials
//! location (`materials/`), and brush tips made from pictures sit beside
//! them (`tips/`), so every project has them.
//!
//! The kinds of material are not a fixed list: each registers in a
//! [`MaterialKinds`] registry with how it is found and placed, and a later
//! kind (3D models, brushes) registers the same way. The materials found
//! are entities of a [`Library`], an arena of its own beside the project,
//! whose favorites and use change through transactions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sue_core::ReversibleTransaction;
use sue_core::txn::SetProperty;
use sue_core::{Arena, Entity, EntityId, PixelFormat, RasterTile2D, SueFile, UndoStack, Value};
use sue_platform::fs::project::{self, Stamp};
use sue_wm::icons::Icon;

pub mod pack;
pub(crate) mod removal;

/// How a material goes onto a canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// It covers the canvas (tones and patterns), in the drawing color.
    Cover,
    /// It sits in the middle, shrunk to fit (pictures).
    Fit,
    /// It goes onto a 3D drawing figure, hand or head: it poses it (pose
    /// materials) or shapes it (body shape materials).
    Pose,
    /// Its layers go onto the canvas (templates).
    Layers,
    /// It goes onto the canvas as a 3D layer of its own (3D backgrounds
    /// and objects).
    Model,
}

/// Finds the materials of a kind in the materials location, if any.
pub type Scan = fn(Option<&Path>) -> Vec<Material>;

/// A kind of material, registered with [`MaterialKinds::register`].
#[derive(Clone, Debug)]
pub struct MaterialKind {
    /// Its id, under the registering feature's namespace, e.g.
    /// `sue_paint.tone`.
    pub id: String,
    /// What people read, kept in English (`localize` shows it).
    pub name: String,
    /// Its picture in lists.
    pub glyph: Icon,
    /// How it goes onto a canvas.
    pub placement: Placement,
    /// Finds its materials.
    pub scan: Scan,
}

/// The kinds of material Sue Paint knows, in the order they register.
#[derive(Clone, Debug, Default)]
pub struct MaterialKinds {
    kinds: Vec<MaterialKind>,
}

impl MaterialKinds {
    /// Sue Paint's own kinds: tones, patterns, pictures, brush tips,
    /// poses and body shapes, effect lines, balloons, templates, and 3D
    /// backgrounds and objects.
    #[must_use]
    pub fn builtin() -> Self {
        let mut kinds = Self::default();
        let own: [(&str, &str, Icon, Placement, Scan); 11] = [
            (
                TONE,
                "Tones",
                Icon::MaterialTone,
                Placement::Cover,
                scan_tones,
            ),
            (
                PATTERN,
                "Patterns",
                Icon::MaterialPattern,
                Placement::Cover,
                scan_patterns,
            ),
            (IMAGE, "Images", Icon::Picture, Placement::Fit, scan_images),
            (
                TIP,
                "Brush tips",
                Icon::ToolBrush,
                Placement::Fit,
                scan_tips,
            ),
            (POSE, "Poses", Icon::Cube, Placement::Pose, scan_poses),
            (
                BODY,
                "Body shapes",
                Icon::Cube,
                Placement::Pose,
                scan_bodies,
            ),
            (
                EFFECT,
                "Effect lines",
                Icon::MaterialPattern,
                Placement::Cover,
                |_| scan_own(EFFECT, Placement::Cover),
            ),
            (BALLOON, "Balloons", Icon::Feedback, Placement::Fit, |_| {
                scan_own(BALLOON, Placement::Fit)
            }),
            (
                TEMPLATE,
                "Templates",
                Icon::Projects,
                Placement::Layers,
                scan_templates,
            ),
            (
                BACKGROUND,
                "3D backgrounds",
                Icon::Cube,
                Placement::Model,
                |_| scan_own(BACKGROUND, Placement::Model),
            ),
            (
                OBJECT,
                "3D objects",
                Icon::Cube,
                Placement::Model,
                scan_objects,
            ),
        ];
        for (id, name, glyph, placement, scan) in own {
            kinds
                .register(MaterialKind {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    glyph,
                    placement,
                    scan,
                })
                .expect("distinct built-in kinds");
        }
        kinds
    }

    /// Adds a kind.
    ///
    /// # Errors
    /// If a kind with its id is already registered.
    pub fn register(&mut self, kind: MaterialKind) -> Result<(), String> {
        if self.get(&kind.id).is_some() {
            return Err(format!("material kind {} is already registered", kind.id));
        }
        self.kinds.push(kind);
        Ok(())
    }

    /// The kind with `id`.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&MaterialKind> {
        self.kinds.iter().find(|kind| kind.id == id)
    }

    /// Every kind, in order.
    pub fn iter(&self) -> impl Iterator<Item = &MaterialKind> {
        self.kinds.iter()
    }

    /// Every material of every kind found in `folder` (the materials
    /// location), kind by kind.
    #[must_use]
    pub fn scan(&self, folder: Option<&Path>) -> Vec<Material> {
        self.kinds
            .iter()
            .flat_map(|kind| (kind.scan)(folder))
            .collect()
    }
}

/// Sue Paint's screentones.
pub const TONE: &str = "sue_paint.tone";
/// Sue Paint's patterns.
pub const PATTERN: &str = "sue_paint.pattern";
/// Pictures registered as materials.
pub const IMAGE: &str = "sue_paint.image";
/// Brush tips made from pictures.
pub const TIP: &str = "sue_paint.tip";
/// Poses of 3D drawing figures, hands and heads, kept to use again.
pub const POSE: &str = "sue_paint.pose";
/// Body shapes of 3D drawing figures, kept to use again.
pub const BODY: &str = "sue_paint.body";
/// Effect lines: focus lines, speed lines and the like, over the canvas.
pub const EFFECT: &str = "sue_paint.effect";
/// Balloons for the words of a comic.
pub const BALLOON: &str = "sue_paint.balloon";
/// Templates: layers (frame borders, guides, anything) that a new canvas
/// starts with or that go onto a canvas together.
pub const TEMPLATE: &str = "sue_paint.template";
/// 3D backgrounds: rooms, streets and the like, as 3D layers.
pub const BACKGROUND: &str = "sue_paint.background3d";
/// Small 3D objects: furniture and props, as 3D layers.
pub const OBJECT: &str = "sue_paint.object3d";
/// The extension of a template file: a layered `.clip` picture, so a
/// template can be shared and opened anywhere a `.clip` opens.
pub const TEMPLATE_EXTENSION: &str = "clip";

mod own;
use own::{Art, OWN};

/// One material in the library.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Its name.
    pub name: String,
    /// Its kind's id.
    pub kind: String,
    /// How it goes onto a canvas.
    pub placement: Placement,
    /// Where it comes from.
    pub source: Source,
}

impl Material {
    /// `true` for one the person added (a file), which they may delete.
    #[must_use]
    pub fn removable(&self) -> bool {
        matches!(self.source, Source::File(_))
    }

    /// What tells it apart from every other material, kept with its
    /// favorite and when it was used.
    #[must_use]
    pub fn key(&self) -> String {
        match &self.source {
            Source::Builtin(index) => {
                format!("builtin:{}", OWN.get(*index).map_or("", |(name, ..)| *name))
            }
            Source::File(path) => format!("file:{}", path.display()),
        }
    }
}

/// Where a material comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// One of Sue Paint's own, by number.
    Builtin(usize),
    /// A registered picture.
    File(PathBuf),
}

/// Every material of Sue Paint's own kinds found in `folder`, the
/// materials location.
#[must_use]
pub fn library(folder: Option<&Path>) -> Vec<Material> {
    MaterialKinds::builtin().scan(folder)
}

/// Sue Paint's own materials of `kind`.
fn scan_own(kind: &str, placement: Placement) -> Vec<Material> {
    OWN.iter()
        .enumerate()
        .filter(|(_, (_, of, _))| *of == kind)
        .map(|(index, (name, _, _))| Material {
            name: (*name).to_owned(),
            kind: kind.to_owned(),
            placement,
            source: Source::Builtin(index),
        })
        .collect()
}

fn scan_tones(_: Option<&Path>) -> Vec<Material> {
    scan_own(TONE, Placement::Cover)
}

fn scan_patterns(_: Option<&Path>) -> Vec<Material> {
    scan_own(PATTERN, Placement::Cover)
}

/// Sue Paint's frame templates, then the templates people registered:
/// the `.clip` files in `templates/`.
fn scan_templates(folder: Option<&Path>) -> Vec<Material> {
    let mut found = scan_own(TEMPLATE, Placement::Layers);
    let mut files = scan_files(folder, "templates", TEMPLATE_EXTENSION, TEMPLATE);
    for file in &mut files {
        file.placement = Placement::Layers;
    }
    found.extend(files);
    found
}

fn scan_images(folder: Option<&Path>) -> Vec<Material> {
    scan_pngs(folder.map(|folder| folder.join("materials")), IMAGE)
}

fn scan_tips(folder: Option<&Path>) -> Vec<Material> {
    scan_pngs(folder.map(|folder| folder.join("tips")), TIP)
}

fn scan_poses(folder: Option<&Path>) -> Vec<Material> {
    let mut found = scan_own(POSE, Placement::Pose);
    found.extend(scan_files(folder, "poses", "pose", POSE));
    found
}

fn scan_bodies(folder: Option<&Path>) -> Vec<Material> {
    scan_files(folder, "bodies", "body", BODY)
}

/// Sue Paint's own 3D objects, then the models people imported (kept in
/// the `models` folder to use again).
fn scan_objects(folder: Option<&Path>) -> Vec<Material> {
    let mut found = scan_own(OBJECT, Placement::Model);
    for extension in crate::model3d::EXTENSIONS {
        found.extend(
            scan_files(folder, "models", extension, OBJECT)
                .into_iter()
                .map(|material| Material {
                    placement: Placement::Model,
                    ..material
                }),
        );
    }
    found
}

/// Registers the model with its resolved buffers and textures. Repeated
/// imports reuse the same material. A different model with the same
/// name gets a numbered file so the original remains available.
///
/// # Errors
/// If the model cannot be imported or its material cannot be written.
pub fn register_model(folder: &Path, path: &Path) -> Result<PathBuf, String> {
    let (model, source) = model_with_source(path)?;
    register_imported_model(folder, source, &model)
}

/// Files a normal layer import could leave out must not be looked up
/// again in the library, where a namesake could belong to another model.
pub(crate) struct ModelSource<'a> {
    path: &'a Path,
    unresolved: Option<String>,
}

/// The importer has already packed external files into the model. Use
/// the same bytes as the new layer even if the source is no longer open.
pub(crate) fn register_imported_model(
    folder: &Path,
    source: ModelSource<'_>,
    model: &Entity,
) -> Result<PathBuf, String> {
    if let Some(file) = source.unresolved {
        return Err(tr!("model-registration-sidecar", file = file));
    }
    let path = source.path;
    let (bytes, format) = crate::model3d::file_of(model).ok_or_else(|| tr!("file-has-no-model"))?;
    let name = path.file_name().ok_or_else(|| tr!("file-has-no-model"))?;
    let mut kept = folder.join("models").join(name);
    // VRM is a self-contained GLB. Preserve its extension so reopening
    // still uses the avatar reader and its checks.
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case(format) || ext.eq_ignore_ascii_case("vrm"))
    {
        kept.set_extension(format);
    }
    let stem = kept
        .file_stem()
        .ok_or_else(|| tr!("file-has-no-model"))?
        .to_os_string();
    let extension = kept
        .extension()
        .ok_or_else(|| tr!("file-has-no-model"))?
        .to_os_string();
    let mut number = 1;
    loop {
        match sue_platform::fs::write_new(&kept, bytes) {
            Ok(()) => return Ok(kept),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if same_file(&kept, bytes) {
                    return Ok(kept);
                }
            }
            Err(error) => return Err(error.to_string()),
        }
        number += 1;
        let mut next = stem.clone();
        next.push(format!(" ({number})."));
        next.push(&extension);
        kept.set_file_name(next);
    }
}

fn same_file(path: &Path, bytes: &[u8]) -> bool {
    use std::io::Read as _;

    if !sue_platform::fs::metadata(path)
        .is_ok_and(|file| file.is_file() && file.len() == bytes.len() as u64)
    {
        return false;
    }
    let Ok(mut file) = sue_platform::fs::open(path) else {
        return false;
    };
    let mut buffer = [0; 8192];
    bytes.chunks(buffer.len()).all(|chunk| {
        let part = &mut buffer[..chunk.len()];
        file.read_exact(part).is_ok() && part == chunk
    })
}

/// The model in the 3D file at `path` (glTF, GLB, OBJ, VRM or static FBX), named after
/// the file.
///
/// # Errors
/// If the file cannot be read as a model.
pub fn model_file(path: &Path) -> Result<Entity, String> {
    model_with_source(path).map(|(model, _)| model)
}

pub(crate) fn model_with_source(path: &Path) -> Result<(Entity, ModelSource<'_>), String> {
    let name = path
        .file_stem()
        .map_or_else(|| tr!("model"), |stem| stem.to_string_lossy().into_owned());
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    let bytes = sue_platform::fs::read(path).map_err(|error| error.to_string())?;
    // Missing textures need not prevent a layer import. Remember the
    // first one for registration, including paths outside this folder.
    let missing = std::cell::OnceCell::new();
    let library = std::cell::OnceCell::new();
    let beside = |file: &str| {
        if extension.eq_ignore_ascii_case("obj") {
            library.get_or_init(|| file.to_owned());
        }
        let data = sue_platform::fs::local_sibling(path, file)
            .ok()
            .and_then(|sibling| sue_platform::fs::read(sibling).ok());
        if data.is_none() {
            missing.get_or_init(|| file.to_owned());
        }
        data
    };
    let model = crate::model3d::import(bytes, &name, &extension, &beside)?;
    // An OBJ that requested a library but fell back to plain geometry
    // still has the original mtllib instruction in its retained bytes.
    let unresolved = if matches!(crate::model3d::file_of(&model), Some((_, "obj"))) {
        library.into_inner()
    } else {
        missing.into_inner()
    };
    Ok((model, ModelSource { path, unresolved }))
}

/// The files ending in `.<extension>` in `dir` of `folder` as materials of
/// `kind` that go onto a 3D layer, by name.
fn scan_files(folder: Option<&Path>, dir: &str, extension: &str, kind: &str) -> Vec<Material> {
    let Some(entries) = folder
        .map(|folder| folder.join(dir))
        .and_then(|dir| sue_platform::list_dir(&dir, true).ok())
    else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .map(|entry| entry.path)
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| Material {
            name: path.file_stem().map_or_else(
                || tr!("material"),
                |stem| stem.to_string_lossy().into_owned(),
            ),
            kind: kind.to_owned(),
            placement: Placement::Pose,
            source: Source::File(path),
        })
        .collect()
}

/// A pose material's figure kind and rotations, including every turn
/// of a registered imported model even when the model is not open.
#[must_use]
pub fn pose_of(material: &Material) -> Option<(crate::figure::Kind, crate::figure::Pose)> {
    pose_material(material).map(|source| (source.kind, source.pose))
}

/// Keep the rig information alongside the turns until the target has
/// been checked. Material thumbnails only need the public pair above.
pub(crate) struct PoseMaterial {
    pub kind: crate::figure::Kind,
    pub pose: crate::figure::Pose,
    rig: Option<String>,
}

impl PoseMaterial {
    pub(crate) fn fits_imported(&self, body: &crate::figure::Body) -> bool {
        if self.kind != crate::figure::Kind::Imported || body.kind != self.kind || body.rig == 0 {
            return false;
        }
        let joints = body.joints();
        // Two-line files have only the turns to check. New registrations
        // also identify each joint and its parent in rotation order.
        !joints.is_empty()
            && joints.len() == self.pose.0.len()
            && self
                .rig
                .as_ref()
                .is_none_or(|rig| *rig == rig_layout(&joints))
    }
}

/// A stable description, independent of the transient mesh cache key,
/// materials, morphs and placement. Zero denotes a root, other parents
/// are one-based. Escape names to keep the descriptor on one line.
fn rig_layout(joints: &[crate::figure::Joint]) -> String {
    use std::fmt::Write;
    let mut out = String::from("rig-v1");
    for joint in joints {
        let parent = joint.parent.map_or(0, |index| index + 1);
        write!(out, ";{parent}:\"{}\"", joint.name.escape_default()).expect("write to string");
    }
    out
}

fn decode_pose(text: &str) -> Option<PoseMaterial> {
    use crate::figure::{Body, Kind, Pose};
    let mut lines = text.lines();
    let key = lines.next()?.trim();
    let kind = Kind::from_key(key);
    if key != kind.key() {
        return None;
    }
    let line = lines.next()?.trim();
    if kind != Kind::Imported {
        let count = Body {
            kind,
            ..Body::default()
        }
        .joints()
        .len();
        return Some(PoseMaterial {
            kind,
            pose: Pose::from_text_for(line, count),
            rig: None,
        });
    }
    // Imported rigs have no default joint count. Reject malformed or
    // incomplete triples instead of filling them with a zero rotation.
    let mut turns = Vec::new();
    for joint in line.strip_prefix("v1;")?.split(';') {
        if turns.len() >= crate::model3d::MOST_BONES {
            return None;
        }
        let mut values = joint.split(',');
        let mut turn = [0.; 3];
        for angle in &mut turn {
            *angle = values
                .next()?
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())?;
        }
        if values.next().is_some() {
            return None;
        }
        turns.push(turn);
    }
    let rig = match lines.next() {
        Some(line) if line.starts_with("rig-v1;") && lines.next().is_none() => {
            Some(line.to_owned())
        }
        Some(_) => return None,
        None => None,
    };
    Some(PoseMaterial {
        kind,
        pose: Pose(turns),
        rig,
    })
}

pub(crate) fn pose_material(material: &Material) -> Option<PoseMaterial> {
    match &material.source {
        Source::Builtin(index) => {
            let Some((_, _, Art::Pose(kind, preset))) = OWN.get(*index) else {
                return None;
            };
            let body = crate::figure::Body {
                kind: *kind,
                ..crate::figure::Body::default()
            };
            Some(PoseMaterial {
                kind: *kind,
                pose: body.preset(*preset),
                rig: None,
            })
        }
        Source::File(path) => {
            let text = String::from_utf8(sue_platform::fs::read(path).ok()?).ok()?;
            decode_pose(&text)
        }
    }
}

/// Keeps a pose when only its kind and joint rotations are available.
/// Register Pose in the app also supplies the original joint layout.
///
/// # Errors
/// If the imported rotations are invalid or the file cannot be written.
pub fn register_pose(
    folder: &Path,
    name: &str,
    kind: crate::figure::Kind,
    pose: &crate::figure::Pose,
) -> Result<PathBuf, String> {
    write_pose(folder, name, kind, pose, None)
}

pub(crate) fn register_figure_pose(
    folder: &Path,
    name: &str,
    body: &crate::figure::Body,
    pose: &crate::figure::Pose,
) -> Result<PathBuf, String> {
    if body.kind != crate::figure::Kind::Imported {
        return register_pose(folder, name, body.kind, pose);
    }
    let joints = body.joints();
    if body.rig == 0 || joints.len() != pose.0.len() {
        return Err(tr!("pose-imported-rig-required"));
    }
    write_pose(folder, name, body.kind, pose, Some(&rig_layout(&joints)))
}

fn write_pose(
    folder: &Path,
    name: &str,
    kind: crate::figure::Kind,
    pose: &crate::figure::Pose,
    rig: Option<&str>,
) -> Result<PathBuf, String> {
    if kind == crate::figure::Kind::Imported
        && (!(1..=crate::model3d::MOST_BONES).contains(&pose.0.len())
            || !pose.0.iter().flatten().all(|angle| angle.is_finite()))
    {
        return Err(tr!("pose-imported-rig-required"));
    }
    let mut text = format!("{}\n{}\n", kind.key(), pose.to_text());
    if let Some(rig) = rig {
        text.push_str(rig);
        text.push('\n');
    }
    let dir = folder.join("poses");
    sue_platform::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{}.pose", safe_name(name)));
    sue_platform::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())?;
    Ok(path)
}

/// A body shape material's body shape, read from its file
/// ([`crate::figure::Body::shape_text`]).
#[must_use]
pub fn body_of(material: &Material) -> Option<crate::figure::Body> {
    let Source::File(path) = &material.source else {
        return None;
    };
    let text = String::from_utf8(sue_platform::fs::read(path).ok()?).ok()?;
    crate::figure::Body::default().with_shape_text(&text)
}

/// Keeps `body`'s shape as a body shape material named `name` in Sue
/// Paint's `folder`; returns its file.
///
/// # Errors
/// If it will not write.
pub fn register_body(
    folder: &Path,
    name: &str,
    body: &crate::figure::Body,
) -> Result<PathBuf, String> {
    let dir = folder.join("bodies");
    sue_platform::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{}.body", safe_name(name)));
    sue_platform::write_atomic(&path, body.shape_text().as_bytes())
        .map_err(|error| error.to_string())?;
    Ok(path)
}

/// `name` made fit for a file name.
fn safe_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe.trim().is_empty() {
        tr!("material")
    } else {
        safe.trim().to_owned()
    }
}

/// The PNG files in `dir` as materials of `kind`, by name.
fn scan_pngs(dir: Option<PathBuf>, kind: &str) -> Vec<Material> {
    let Some(entries) = dir.and_then(|dir| sue_platform::list_dir(&dir, true).ok()) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .map(|entry| entry.path)
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| Material {
            name: path.file_stem().map_or_else(
                || tr!("material"),
                |stem| stem.to_string_lossy().into_owned(),
            ),
            kind: kind.to_owned(),
            placement: Placement::Fit,
            source: Source::File(path),
        })
        .collect()
}

/// `ink` (0 to 1 a pixel) in `color` on clear, `size`.
fn draw(size: [u32; 2], color: [u8; 3], ink: fn(f32, f32) -> f32) -> RasterTile2D {
    let mut pixels = Vec::with_capacity((size[0] * size[1] * 4) as usize);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let alpha = (ink(x as f32 + 0.5, y as f32 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
            pixels.extend_from_slice(&[color[0], color[1], color[2], alpha]);
        }
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, pixels)
        .unwrap_or_else(|_| RasterTile2D::new(1, 1, PixelFormat::Rgba8).expect("one pixel"))
}

/// A material drawn whole into a `size` box: its ink in `color` over
/// white paper, on clear.
fn draw_framed(
    size: [u32; 2],
    color: [u8; 3],
    ink: fn(f32, f32, f32, f32) -> [f32; 2],
) -> RasterTile2D {
    let (w, h) = (size[0].max(1), size[1].max(1));
    // The box runs from -1 to 1 down; a pixel is this wide.
    let px = 2.0 / h as f32;
    let aspect = w as f32 / h as f32;
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let (u, v) = ((x as f32 + 0.5) * px - aspect, (y as f32 + 0.5) * px - 1.0);
            let [ink, paper] = ink(u, v, aspect, px);
            let (ink, paper) = (ink.clamp(0.0, 1.0), paper.clamp(0.0, 1.0));
            let alpha = ink + (1.0 - ink) * paper;
            let mut pixel = [0_u8; 4];
            if alpha > 0.0 {
                // Ink over white paper.
                let share = ink / alpha;
                for (out, of) in pixel.iter_mut().zip(color) {
                    *out = (f32::from(of) * share + 255.0 * (1.0 - share)).round() as u8;
                }
                pixel[3] = (alpha * 255.0).round() as u8;
            }
            pixels.extend_from_slice(&pixel);
        }
    }
    RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels)
        .unwrap_or_else(|_| RasterTile2D::new(1, 1, PixelFormat::Rgba8).expect("one pixel"))
}

/// The largest box of `aspect` (width over height) inside `size`.
fn box_in(size: [u32; 2], aspect: f32) -> [u32; 2] {
    let (w, h) = (size[0].max(1) as f32, size[1].max(1) as f32);
    if w / h > aspect {
        [((h * aspect).round() as u32).max(1), size[1].max(1)]
    } else {
        [size[0].max(1), ((w / aspect).round() as u32).max(1)]
    }
}

/// The frame borders of layout `layout` on a `size` page, as a picture.
fn draw_frames(size: [u32; 2], layout: usize) -> Option<RasterTile2D> {
    let [w, h] = size;
    let rows = crate::manga::LAYOUTS.get(layout)?.1;
    let unit = w.min(h) as f32;
    let panels = crate::manga::layout(
        rows,
        w as f32,
        h as f32,
        unit * 0.06,
        unit * 0.025,
        unit * 0.04,
    );
    let pixels = crate::manga::render_frames(&panels, w, h, (unit * 0.008).max(1.0), [255; 3]);
    RasterTile2D::from_bytes(w, h, PixelFormat::Rgba8, pixels).ok()
}

/// The model of a 3D background or object material: a model entity
/// named after it.
#[must_use]
pub fn model_of(material: &Material) -> Option<Entity> {
    let index = match &material.source {
        Source::Builtin(index) => *index,
        // A model people imported.
        Source::File(path) => return model_file(path).ok(),
    };
    let (_, _, Art::Model(build)) = OWN.get(index)? else {
        return None;
    };
    Some(Entity::empty(crate::localize(&material.name), sue_model::class::MODEL).with_ext(build()))
}

/// How the 3D layer of a 3D background material is looked into: from
/// inside, where a person would stand. `None` for any other material (a
/// small object is looked at from a corner above, as a new 3D layer is).
#[must_use]
pub fn view_of(material: &Material) -> Option<crate::three::View3D> {
    let Source::Builtin(index) = material.source else {
        return None;
    };
    match OWN.get(index)? {
        (_, kind, Art::Model(build)) if *kind == BACKGROUND => Some(own::eye_view(&build(), 60.0)),
        _ => None,
    }
}

/// The frame layout of one of Sue Paint's frame templates.
#[must_use]
pub fn frames_of(material: &Material) -> Option<usize> {
    let Source::Builtin(index) = material.source else {
        return None;
    };
    match OWN.get(index)? {
        (_, _, Art::Frames(layout)) => Some(*layout),
        _ => None,
    }
}

/// The material as a picture: Sue Paint's own at `size` in `color`, a
/// registered one as it is.
#[must_use]
pub fn picture(material: &Material, size: [u32; 2], color: [u8; 3]) -> Option<RasterTile2D> {
    match &material.source {
        Source::Builtin(index) => match OWN.get(*index)?.2 {
            Art::Tiled(ink) => Some(draw(size, color, ink)),
            // Effect lines take the canvas's shape; balloons keep theirs.
            Art::Framed { ink, .. } if material.placement == Placement::Cover => {
                Some(draw_framed(size, color, ink))
            }
            Art::Framed { aspect, ink } => Some(draw_framed(box_in(size, aspect), color, ink)),
            Art::Pose(..) => posed(material, size),
            Art::Model(build) => {
                // A background is looked into as it lands, from inside; an
                // object from a corner above.
                let view = view_of(material).unwrap_or(crate::three::View3D {
                    yaw: 32.0,
                    pitch: 22.0,
                    ..crate::three::View3D::default()
                });
                let buffers = crate::three::render_buffers(&build().to_mesh(), &view, size);
                crate::three::draw(&buffers, &view)
            }
            Art::Frames(layout) => {
                draw_frames(box_in(size, std::f32::consts::FRAC_1_SQRT_2), layout)
            }
        },
        Source::File(_) if material.placement == Placement::Pose => posed(material, size),
        Source::File(path) if material.placement == Placement::Model => {
            // A model people imported, from a corner above.
            let model = model_file(path).ok()?;
            let view = crate::three::View3D {
                yaw: 28.0,
                pitch: 12.0,
                distance: 4.6,
                style: 0,
                ..crate::three::View3D::default()
            };
            let buffers = crate::three::render_model(
                &model,
                &view,
                size,
                &crate::three::Placement::default(),
            )?;
            crate::three::draw(&buffers, &view)
        }
        Source::File(path) if material.placement == Placement::Layers => {
            // A template: its layers flattened.
            let bytes = sue_platform::fs::read(path).ok()?;
            let (arena, picture) = crate::clip_io::picture_arena(&bytes)?;
            let flat = crate::composite::flatten(
                &arena,
                picture,
                crate::composite::RenderOptions::default(),
            )?;
            crate::doc::fitted(&flat, size)
        }
        Source::File(path) => {
            let bytes = sue_platform::fs::read(path).ok()?;
            sue_io::decode_png(&bytes).ok().map(|decoded| decoded.tile)
        }
    }
}

/// A pose or body shape material: the posed figure, or the body shape
/// standing, drawn at `size`.
fn posed(material: &Material, size: [u32; 2]) -> Option<RasterTile2D> {
    let (pose, body) = if material.kind == BODY {
        (crate::figure::Pose::default(), body_of(material)?)
    } else {
        let (kind, pose) = pose_of(material)?;
        let body = crate::figure::Body {
            kind,
            ..crate::figure::Body::default()
        };
        (pose, body)
    };
    let view = crate::three::View3D {
        yaw: 18.0,
        pitch: 6.0,
        distance: 4.4,
        ..crate::three::View3D::default()
    };
    let buffers = crate::figure::render(&pose, &body, &view, size);
    crate::three::draw(&buffers, &view)
}

/// The layer that puts `material` on a `size` canvas: tones and patterns
/// cover it (in `color`), pictures sit in the middle, shrunk to fit.
#[must_use]
pub fn layer(material: &Material, size: [u32; 2], color: [u8; 3]) -> Option<RasterTile2D> {
    if material.placement == Placement::Cover {
        return picture(material, size, color);
    }
    // One of Sue Paint's own balloons is drawn at half the canvas, so it
    // is crisp at the size it lands at.
    let drawn = if matches!(material.source, Source::Builtin(_)) {
        [size[0] / 2, size[1] / 2]
    } else {
        size
    };
    let tile = picture(material, drawn, color)?;
    fitted(&tile, size)
}

/// `tile` (straight RGBA8) made to fit inside `size` keeping its shape,
/// never larger than it is, in the middle of a clear picture of `size`.
pub use crate::doc::fitted;

/// `tile` (straight RGBA8) repeated over a clear picture of `size` from
/// its top left corner.
#[must_use]
pub fn tiled(tile: &RasterTile2D, size: [u32; 2]) -> Option<RasterTile2D> {
    let (w, h) = (tile.width(), tile.height());
    if w == 0 || h == 0 || tile.format() != PixelFormat::Rgba8 {
        return None;
    }
    let bytes = tile.bytes()?;
    let mut out = vec![0_u8; (size[0] * size[1] * 4) as usize];
    for y in 0..size[1] {
        for x in 0..size[0] {
            let from = (((y % h) * w + x % w) * 4) as usize;
            let to = ((y * size[0] + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
        }
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, out).ok()
}

/// Keeps `tile` (RGBA8) as a picture material named `name` in Sue Paint's
/// `folder`, cut to what it covers; returns its file.
///
/// # Errors
/// If it is empty, or will not encode or write.
pub fn register(folder: &Path, name: &str, tile: &RasterTile2D) -> Result<PathBuf, String> {
    let png = cut_png(tile)?;
    let safe = safe_name(name);
    let dir = folder.join("materials");
    sue_platform::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join(format!("{safe}.png"));
    sue_platform::write_atomic(&path, &png).map_err(|error| error.to_string())?;
    Ok(path)
}

/// `tile` (RGBA8) cut to what it covers, as a PNG file's bytes.
///
/// # Errors
/// If it is not RGBA8, is empty, or will not encode.
pub fn cut_png(tile: &RasterTile2D) -> Result<Vec<u8>, String> {
    if tile.bytes().is_none() {
        return Err(tr!("only-rgba-layers-register-as-materials"));
    }
    let (_, [w, h], pixels) = cut(tile).ok_or(tr!("layer-empty-draw-something-register-first"))?;
    sue_io::encode_png_rgba(w, h, &pixels)
}

/// What `tile` (RGBA8) covers: its corner, its size and its pixels, or
/// nothing when all of it is clear.
pub(crate) fn cut(tile: &RasterTile2D) -> Option<([u32; 2], [u32; 2], Vec<u8>)> {
    let bytes = tile.bytes()?;
    let (w, h) = (tile.width(), tile.height());
    let (mut min, mut max) = ([u32::MAX; 2], [0_u32; 2]);
    for y in 0..h {
        for x in 0..w {
            if bytes[((y * w + x) * 4 + 3) as usize] > 0 {
                min = [min[0].min(x), min[1].min(y)];
                max = [max[0].max(x), max[1].max(y)];
            }
        }
    }
    if min[0] > max[0] {
        return None;
    }
    let (cw, ch) = (max[0] - min[0] + 1, max[1] - min[1] + 1);
    let mut cut = Vec::with_capacity((cw * ch * 4) as usize);
    for y in min[1]..=max[1] {
        let at = ((y * w + min[0]) * 4) as usize;
        cut.extend_from_slice(&bytes[at..at + (cw * 4) as usize]);
    }
    Some((min, [cw, ch], cut))
}

/// `tile` (straight RGBA8) made to fit inside `size` keeping its shape,
/// never larger than it is, with its middle at the picture point `at`
/// (in the middle without one), on a clear picture of `size`: what a
/// picture dropped on the canvas becomes.
#[must_use]
pub fn placed(tile: &RasterTile2D, size: [u32; 2], at: Option<[f32; 2]>) -> Option<RasterTile2D> {
    let middle = fitted(tile, size)?;
    let Some(at) = at else {
        return Some(middle);
    };
    let bytes = middle.bytes()?;
    let shift = [
        (at[0] - size[0] as f32 / 2.0).round() as i64,
        (at[1] - size[1] as f32 / 2.0).round() as i64,
    ];
    let (w, h) = (i64::from(size[0]), i64::from(size[1]));
    let mut out = vec![0_u8; bytes.len()];
    for y in 0..h {
        let from_y = y - shift[1];
        if !(0..h).contains(&from_y) {
            continue;
        }
        for x in 0..w {
            let from_x = x - shift[0];
            if !(0..w).contains(&from_x) {
                continue;
            }
            let to = ((y * w + x) * 4) as usize;
            let from = ((from_y * w + from_x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&bytes[from..from + 4]);
        }
    }
    RasterTile2D::from_bytes(size[0], size[1], PixelFormat::Rgba8, out).ok()
}

/// The class of a material entity in a [`Library`].
pub const CLASS: &str = "sue_paint.material";
/// A material's kind id (text).
pub const KIND_KEY: &str = "sue_paint.material.kind";
/// What tells a material apart ([`Material::key`], text).
pub const SOURCE_KEY: &str = "sue_paint.material.source";
/// `true` for a favorite.
pub const FAVORITE_KEY: &str = "sue_paint.material.favorite";
/// When it was last used, in seconds since 1970.
pub const USED_KEY: &str = "sue_paint.material.used";
/// How many times it was used.
pub const USES_KEY: &str = "sue_paint.material.uses";
/// When it was added, in seconds since 1970 (0 for Sue Paint's own).
pub const ADDED_KEY: &str = "sue_paint.material.added";
/// The words people tagged it with, separated by commas.
pub const TAGS_KEY: &str = "sue_paint.material.tags";
/// The file in the materials location keeping the library's entities.
const LIBRARY_FILE: &str = "library.sue";
/// The rice key of the materials location ("" is Sue Paint's folder).
pub const LOCATION_KEY: &str = "sue_paint.materials_dir";

/// Where the materials are kept: the folder Settings names, or Sue
/// Paint's own folder.
#[must_use]
pub fn location(cx: &sue_wm::AppletContext<'_>) -> Option<PathBuf> {
    let chosen = cx.rice().get_str(LOCATION_KEY).unwrap_or("").trim();
    if chosen.is_empty() {
        crate::colorsets::folder(cx)
    } else {
        Some(PathBuf::from(chosen))
    }
}

/// One material of a [`Library`], as its entity says.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Its entity.
    pub id: EntityId,
    /// The material.
    pub material: Material,
    /// `true` for a favorite.
    pub favorite: bool,
    /// When it was last used (0: never).
    pub used: i64,
    /// How many times it was used. One used before Sue counted has one.
    pub uses: i64,
    /// When it was added (0 for Sue Paint's own).
    pub added: i64,
    /// The words people tagged it with.
    pub tags: Vec<String>,
}

/// Every material found, as entities of an arena of its own: their kind,
/// favorite and use are properties, changed through transactions on the
/// library's own history, and kept in the materials location so the ids
/// and favorites survive a restart.
#[derive(Debug)]
pub struct Library {
    arena: Arena,
    history: UndoStack<Arena>,
    materials: Vec<(EntityId, Material)>,
    folder: Option<PathBuf>,
    // A pack may be reviewed for some time before its files are installed.
    // Only the metadata actually opened or saved here may be replaced.
    stamp: std::sync::Mutex<Option<Stamp>>,
    stale: std::sync::atomic::AtomicBool,
}

fn new_material(material: &Material, key: String) -> Entity {
    let added = match &material.source {
        Source::File(path) => sue_platform::fs::metadata(path)
            .ok()
            .and_then(|metadata| metadata.modified())
            .and_then(|time| time.duration_since(sue_platform::time::UNIX_EPOCH).ok())
            .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0)),
        Source::Builtin(_) => 0,
    };
    Entity::empty(material.name.clone(), CLASS)
        .with_property(SOURCE_KEY, key)
        .with_property(ADDED_KEY, added)
}

impl Library {
    /// Finds every material of `kinds` in `folder`, keeping the entities,
    /// favorites and use an earlier run kept there.
    #[must_use]
    pub fn scan(kinds: &MaterialKinds, folder: Option<&Path>) -> Self {
        let mut stamp = None;
        let previous = folder
            .and_then(|folder| sue_platform::fs::read(folder.join(LIBRARY_FILE)).ok())
            .and_then(|bytes| {
                let arena = SueFile::from_bytes(&bytes)
                    .ok()?
                    .arena(&sue_model::registry())
                    .ok()?;
                stamp = Some(Stamp::of_bytes(&bytes));
                Some(arena)
            });
        // A large saved library should cost one pass over the metadata,
        // even when the first thing opened this session is the finder.
        let mut kept = HashMap::new();
        if let Some(previous) = &previous {
            for (_, entity) in previous.iter() {
                if entity.class() == CLASS
                    && let Some(key) = entity.property(SOURCE_KEY).and_then(Value::as_str)
                {
                    kept.entry(key).or_insert(entity);
                }
            }
        }
        let mut arena = Arena::new();
        let mut materials = Vec::new();
        for material in kinds.scan(folder) {
            let key = material.key();
            let entity = match kept.get(key.as_str()).copied() {
                Some(entity) => entity.clone(),
                None => new_material(&material, key),
            }
            .with_property(KIND_KEY, material.kind.clone());
            let id = entity.id();
            if arena.insert_keep_id(entity).is_ok() {
                materials.push((id, material));
            }
        }
        Self {
            arena,
            history: UndoStack::new(),
            materials,
            folder: folder.map(Path::to_path_buf),
            stamp: std::sync::Mutex::new(stamp),
            stale: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// The library's arena.
    #[must_use]
    pub fn arena(&self) -> &Arena {
        &self.arena
    }

    /// Every material, as found.
    #[must_use]
    pub fn entries(&self) -> Vec<Entry> {
        self.materials
            .iter()
            .filter_map(|(id, material)| {
                let entity = self.arena.get_by_id(*id).ok()?;
                let int = |key: &str| entity.property(key).and_then(Value::as_i64).unwrap_or(0);
                let used = int(USED_KEY);
                Some(Entry {
                    id: *id,
                    material: material.clone(),
                    favorite: entity
                        .property(FAVORITE_KEY)
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    used,
                    uses: int(USES_KEY).max(i64::from(used > 0)),
                    added: int(ADDED_KEY),
                    tags: entity
                        .property(TAGS_KEY)
                        .and_then(Value::as_str)
                        .map(tags_of)
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    /// The material of entity `id`.
    #[must_use]
    pub fn material(&self, id: EntityId) -> Option<&Material> {
        self.materials
            .iter()
            .find(|(of, _)| *of == id)
            .map(|(_, material)| material)
    }

    /// Makes `id` a favorite (`on`) or not, and keeps it.
    ///
    /// # Errors
    /// If it is not in the library or the library cannot be written.
    pub fn set_favorite(&mut self, id: EntityId, on: bool) -> Result<(), String> {
        self.set(id, FAVORITE_KEY, Value::Bool(on))
    }

    /// Notes that `id` was used at `now` (seconds since 1970), and counts
    /// it. One step of the library's own history.
    ///
    /// # Errors
    /// If it is not in the library or the library cannot be written.
    pub fn used(&mut self, id: EntityId, now: u64) -> Result<(), String> {
        let entity = self
            .arena
            .get_by_id(id)
            .map_err(|error| error.to_string())?;
        let int = |key: &str| entity.property(key).and_then(Value::as_i64).unwrap_or(0);
        let uses = int(USES_KEY).max(i64::from(int(USED_KEY) > 0));
        self.change([
            (
                id,
                USED_KEY,
                Value::Int(i64::try_from(now).unwrap_or(i64::MAX)),
            ),
            (id, USES_KEY, Value::Int(uses.saturating_add(1))),
        ])
    }

    /// Tags each material with its words, and keeps them. One step of the
    /// library's own history.
    ///
    /// # Errors
    /// If one is not in the library or the library cannot be written.
    pub fn set_tags(&mut self, tags: &[(EntityId, Vec<String>)]) -> Result<(), String> {
        let values = tags
            .iter()
            .map(|(id, tags)| (*id, Value::Text(tags.join(", "))));
        self.set_each(TAGS_KEY, values)
    }

    fn set(&mut self, id: EntityId, key: &str, value: Value) -> Result<(), String> {
        self.set_each(key, [(id, value)])
    }

    pub(crate) fn stale(&self) -> bool {
        self.stale.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn set_many(
        &mut self,
        ids: &[EntityId],
        key: &str,
        value: Value,
    ) -> Result<(), String> {
        self.set_each(key, ids.iter().map(|&id| (id, value.clone())))
    }

    fn set_each(
        &mut self,
        key: &str,
        values: impl IntoIterator<Item = (EntityId, Value)>,
    ) -> Result<(), String> {
        self.change(values.into_iter().map(|(id, value)| (id, key, value)))
    }

    fn change<'a>(
        &mut self,
        values: impl IntoIterator<Item = (EntityId, &'a str, Value)>,
    ) -> Result<(), String> {
        let mut changes = sue_core::txn::Batch::new(tr!("material-pack-data-history"));
        for (id, key, value) in values {
            let e = self
                .arena
                .get_by_id(id)
                .map_err(|error| error.to_string())?;
            if e.property(key) != Some(&value) {
                changes.push(Box::new(SetProperty::new(id, key, value)));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        changes
            .apply(&mut self.arena)
            .map_err(|error| error.to_string())?;
        if let Err(error) = self.save() {
            let _ = changes.revert(&mut self.arena);
            return Err(error);
        }
        self.history.record(changes);
        Ok(())
    }

    /// Takes back the last change (`redo` puts it back). Returns `true`
    /// if there was one.
    ///
    /// # Errors
    /// If the change cannot be reverted or the library written.
    pub fn undo(&mut self, redo: bool) -> Result<bool, String> {
        let done = if redo {
            self.history.redo(&mut self.arena)
        } else {
            self.history.undo(&mut self.arena)
        }
        .map_err(|error| error.to_string())?;
        if done && let Err(error) = self.save() {
            if redo {
                let _ = self.history.undo(&mut self.arena);
            } else {
                let _ = self.history.redo(&mut self.arena);
            }
            return Err(error);
        }
        Ok(done)
    }

    /// Writes the library's entities into the materials location.
    ///
    /// # Errors
    /// If the file cannot be written.
    pub fn save(&self) -> Result<(), String> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let mut file = SueFile::new();
        file.set_arena(&self.arena);
        sue_platform::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
        let path = folder.join(LIBRARY_FILE);
        let bytes = file.to_bytes();
        let mut stamp = self
            .stamp
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(error) = project::write_if_unchanged(&path, *stamp, &bytes) {
            self.stale.store(true, std::sync::atomic::Ordering::Relaxed);
            return Err(if error.kind() == std::io::ErrorKind::AlreadyExists {
                tr!("material-library-conflict")
            } else {
                error.to_string()
            });
        }
        *stamp = Some(Stamp::of_bytes(&bytes));
        Ok(())
    }
}

/// The tags of a comma separated list: each trimmed, empty ones and
/// repeats left out.
#[must_use]
pub fn tags_of(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text.split(',').map(str::trim).filter(|tag| !tag.is_empty()) {
        if !tags.iter().any(|known| known.eq_ignore_ascii_case(tag)) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

/// The tags every one of `all` has, in the first one's order.
pub(crate) fn shared_tags<'a>(all: impl IntoIterator<Item = &'a [String]>) -> Vec<String> {
    let mut all = all.into_iter();
    let mut shared = all.next().unwrap_or_default().to_vec();
    for tags in all {
        shared.retain(|tag| tags.iter().any(|known| known.eq_ignore_ascii_case(tag)));
    }
    shared
}

/// `tags` of one material once the tags it shares with the others picked
/// went from `before` to `after`: its own stay.
pub(crate) fn retagged(tags: &[String], before: &[String], after: &[String]) -> Vec<String> {
    let in_list = |list: &[String], tag: &String| list.iter().any(|t| t.eq_ignore_ascii_case(tag));
    let mut out: Vec<String> = tags
        .iter()
        .filter(|tag| !in_list(before, tag) || in_list(after, tag))
        .cloned()
        .collect();
    for tag in after {
        if !in_list(&out, tag) {
            out.push(tag.clone());
        }
    }
    out
}

/// Copies the picture file `from` into the materials location as a
/// material of `kind` (images or brush tips), under a name not taken.
///
/// # Errors
/// If it is not a PNG or cannot be copied.
pub fn add_file(folder: &Path, kind: &str, from: &Path) -> Result<PathBuf, String> {
    let png = from
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"));
    if !png {
        return Err(tr!("materials-are-png-files"));
    }
    let dir = folder.join(if kind == TIP { "tips" } else { "materials" });
    sue_platform::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let name = from
        .file_name()
        .map_or_else(|| "material.png".into(), |name| name.to_os_string());
    let mut to = dir.join(&name);
    let stem = to
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut n = 2;
    while sue_platform::fs::exists(&to) {
        to = dir.join(format!("{stem} ({n}).png"));
        n += 1;
    }
    let bytes = sue_platform::fs::read(from).map_err(|error| error.to_string())?;
    sue_platform::write_atomic(&to, &bytes).map_err(|error| error.to_string())?;
    Ok(to)
}

#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn coverage(tile: &RasterTile2D) -> f32 {
        let bytes = tile.bytes().unwrap();
        bytes
            .chunks(4)
            .map(|pixel| f32::from(pixel[3]) / 255.0)
            .sum::<f32>()
            / (bytes.len() / 4) as f32
    }

    /// Every one of Sue Paint's own materials drawn on one sheet, for a
    /// person to look at: written to the folder `SUE_REVIEW_DIR` names
    /// (`cargo test -p sue-paint review_sheet -- --ignored`).
    #[test]
    #[ignore = "writes a picture for review"]
    fn review_sheet_of_sue_paints_own_materials() {
        let Some(dir) = std::env::var_os("SUE_REVIEW_DIR") else {
            return;
        };
        let own: Vec<Material> = library(None)
            .into_iter()
            .filter(|material| matches!(material.source, Source::Builtin(_)))
            .collect();
        let (cell, columns) = (144_u32, 10_u32);
        let rows = (own.len() as u32).div_ceil(columns);
        let (w, h) = (cell * columns, cell * rows);
        let mut sheet = vec![255_u8; (w * h * 4) as usize];
        for (index, material) in own.iter().enumerate() {
            let size = [cell - 8, cell - 8];
            let tile = match material.placement {
                Placement::Fit => layer(material, size, [0; 3]),
                _ => picture(material, size, [0; 3]),
            }
            .unwrap_or_else(|| panic!("{} draws", material.name));
            let tile = crate::doc::fitted(&tile, size).unwrap_or(tile);
            let bytes = tile.bytes().unwrap();
            let (x0, y0) = (
                (index as u32 % columns) * cell + 4,
                (index as u32 / columns) * cell + 4,
            );
            for y in 0..tile.height() {
                for x in 0..tile.width() {
                    let from = ((y * tile.width() + x) * 4) as usize;
                    let to = (((y0 + y) * w + x0 + x) * 4) as usize;
                    let alpha = u32::from(bytes[from + 3]);
                    for channel in 0..3 {
                        let under = u32::from(sheet[to + channel]);
                        sheet[to + channel] = ((u32::from(bytes[from + channel]) * alpha
                            + under * (255 - alpha))
                            / 255) as u8;
                    }
                }
            }
        }
        let png = sue_io::encode_png_rgba(w, h, &sheet).unwrap();
        let path = std::path::Path::new(&dir).join("own-materials.png");
        sue_platform::fs::write(&path, png).unwrap();
        // The effect lines at a canvas's own shape.
        for name in [
            "Focus lines",
            "Speed lines",
            "Flash",
            "Gloom lines",
            "Dot gradation",
        ] {
            let material = own.iter().find(|material| material.name == name).unwrap();
            let tile = picture(material, [480, 320], [0; 3]).unwrap();
            let mut flat = tile.bytes().unwrap().to_vec();
            for pixel in flat.chunks_mut(4) {
                let alpha = u32::from(pixel[3]);
                for value in pixel.iter_mut().take(3) {
                    *value = ((u32::from(*value) * alpha + 255 * (255 - alpha)) / 255) as u8;
                }
                pixel[3] = 255;
            }
            let png = sue_io::encode_png_rgba(480, 320, &flat).unwrap();
            let file = name.to_lowercase().replace(' ', "-");
            sue_platform::fs::write(std::path::Path::new(&dir).join(format!("{file}.png")), png)
                .unwrap();
        }
    }

    #[test]
    fn imported_materials_match_joint_count_and_order_without_a_mesh_cache_id() {
        use crate::figure::{Body, Kind, Pose};
        let model =
            crate::model3d::import(crate::model3d::sample::post_gltf(), "Post", "gltf", &|_| {
                None
            })
            .unwrap();
        let body = Body::of(&model);
        let turns = Pose(vec![[3., 0., -4.], [0., 21.5, 0.]]);
        let legacy = format!("imported\n{}\n", turns.to_text());
        let saved = decode_pose(&legacy).unwrap();
        assert_eq!(saved.kind, Kind::Imported);
        assert_eq!(saved.pose, turns);
        assert!(saved.fits_imported(&body));
        assert!(!saved.fits_imported(&Body::default()));
        assert!(
            !decode_pose("imported\nv1;0,0,0\n")
                .unwrap()
                .fits_imported(&body)
        );
        let descriptor = rig_layout(&body.joints());
        let text = format!("{legacy}{descriptor}\n");
        assert!(decode_pose(&text).unwrap().fits_imported(&body));
        assert!(
            !decode_pose(&text.replace("Arm", "Leg"))
                .unwrap()
                .fits_imported(&body)
        );
        let mut swapped = body.joints();
        swapped.swap(0, 1);
        assert!(
            !decode_pose(&format!("{legacy}{}\n", rig_layout(&swapped)))
                .unwrap()
                .fits_imported(&body)
        );
        for bad in [
            "v1;",
            "v1;1,2",
            "v1;1,2,3,4",
            "v1;0,NaN,0",
            "v1;1,2,3;",
            "v2;0,0,0",
        ] {
            assert!(decode_pose(&format!("imported\n{bad}\n")).is_none());
        }
    }

    #[test]
    fn poses_register_as_materials_and_come_back() {
        use crate::figure::{Body, Kind};
        let folder = std::env::temp_dir().join(format!("sue-poses-{}", std::process::id()));
        let _ = sue_platform::fs::remove_dir_all(&folder);
        let hand = Body {
            kind: Kind::Hand,
            ..Body::default()
        };
        let fist = hand.preset(2);
        let path = register_pose(&folder, "Hand pose 1", Kind::Hand, &fist).unwrap();
        assert_eq!(path, folder.join("poses").join("Hand pose 1.pose"));
        let found: Vec<Material> = library(Some(&folder))
            .into_iter()
            .filter(|material| material.kind == POSE && material.removable())
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "Hand pose 1");
        assert_eq!(found[0].placement, Placement::Pose);
        assert_eq!(pose_of(&found[0]), Some((Kind::Hand, fist)));
        // Its thumbnail is the posed hand, drawn.
        let thumb = picture(&found[0], [64, 64], [0; 3]).unwrap();
        assert!(coverage(&thumb) > 0.05, "{}", coverage(&thumb));
        let _ = sue_platform::fs::remove_dir_all(&folder);
    }

    #[test]
    fn tones_cover_their_share_and_pictures_register_and_place() {
        let library = library(None);
        assert!(library.iter().any(|material| material.kind == TONE));
        assert!(library.iter().any(|material| material.kind == PATTERN));
        // A 30% dot tone covers about 30% of the canvas, in its color.
        let dot = library
            .iter()
            .find(|material| material.name == "Dot 30%")
            .unwrap();
        let tone = layer(dot, [256, 256], [10, 20, 30]).unwrap();
        assert_eq!((tone.width(), tone.height()), (256, 256));
        let share = coverage(&tone);
        assert!((share - 0.3).abs() < 0.04, "{share}");
        assert_eq!(&tone.bytes().unwrap()[..3], &[10, 20, 30]);

        // A picture registered is cut to what it covers and comes back.
        let folder = std::env::temp_dir().join(format!("sue-materials-{}", std::process::id()));
        let _ = sue_platform::fs::remove_dir_all(&folder);
        let mut pixels = vec![0_u8; 40 * 30 * 4];
        for y in 10..20 {
            for x in 5..25 {
                pixels[(y * 40 + x) * 4..][..4].copy_from_slice(&[200, 0, 0, 255]);
            }
        }
        let tile = RasterTile2D::from_bytes(40, 30, PixelFormat::Rgba8, pixels).unwrap();
        let empty = RasterTile2D::new(4, 4, PixelFormat::Rgba8).unwrap();
        assert!(register(&folder, "Nothing", &empty).is_err());
        register(&folder, "Red / box", &tile).unwrap();
        let mine: Vec<Material> = super::library(Some(&folder))
            .into_iter()
            .filter(|material| material.kind == IMAGE)
            .collect();
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].name, "Red _ box");
        let back = picture(&mine[0], [0, 0], [0; 3]).unwrap();
        assert_eq!((back.width(), back.height()), (20, 10));
        // Placed in the middle of a canvas.
        let placed = layer(&mine[0], [100, 50], [0; 3]).unwrap();
        let at = |x: usize, y: usize| placed.bytes().unwrap()[(y * 100 + x) * 4 + 3];
        assert_eq!(at(50, 25), 255);
        assert_eq!(at(5, 5), 0);
        let _ = sue_platform::fs::remove_dir_all(&folder);
    }

    #[test]
    fn kinds_register_once_and_the_library_keeps_favorites_and_ids() {
        let mut kinds = MaterialKinds::builtin();
        let tones = kinds.get(TONE).unwrap().clone();
        assert!(kinds.register(tones).is_err());
        kinds
            .register(MaterialKind {
                id: "test.nothing".to_owned(),
                name: "Nothing".to_owned(),
                glyph: Icon::Cube,
                placement: Placement::Fit,
                scan: |_| Vec::new(),
            })
            .unwrap();
        // Tones, patterns, images, brush tips, poses, body shapes, effect
        // lines, balloons, templates, 3D backgrounds and objects, and the
        // new one.
        assert_eq!(kinds.iter().count(), 12);

        let folder = std::env::temp_dir().join(format!("sue-library-{}", std::process::id()));
        let _ = sue_platform::fs::remove_dir_all(&folder);
        let mut pixels = vec![0_u8; 8 * 8 * 4];
        pixels[3] = 255;
        let tile = RasterTile2D::from_bytes(8, 8, PixelFormat::Rgba8, pixels).unwrap();
        register(&folder, "Mine", &tile).unwrap();
        let mut library = Library::scan(&kinds, Some(&folder));
        let entries = library.entries();
        assert!(entries.iter().any(|entry| entry.material.kind == TONE));
        let mine = entries
            .iter()
            .find(|entry| entry.material.name == "Mine")
            .unwrap()
            .clone();
        assert!(mine.material.removable() && mine.added > 0);
        let entity = library.arena().get_by_id(mine.id).unwrap();
        assert_eq!(entity.class(), CLASS);
        assert_eq!(
            entity.property(KIND_KEY).and_then(Value::as_str),
            Some(IMAGE)
        );

        // A favorite is a transaction: undone and redone, and kept.
        library.set_favorite(mine.id, true).unwrap();
        library.used(mine.id, 1_000).unwrap();
        assert!(library.undo(false).unwrap());
        assert_eq!(
            library
                .entries()
                .iter()
                .find(|entry| entry.id == mine.id)
                .unwrap()
                .used,
            0
        );
        assert!(library.undo(true).unwrap());
        library.used(mine.id, 1_000).unwrap();
        let again = Library::scan(&kinds, Some(&folder));
        let back = again
            .entries()
            .into_iter()
            .find(|entry| entry.material.name == "Mine")
            .unwrap();
        assert_eq!(back.id, mine.id, "the entity keeps its id");
        assert!(back.favorite);
        assert_eq!(back.used, 1_000);
        assert_eq!(back.uses, 2, "both uses count, in one second too");
        // One step of the history takes back the time and the count.
        let mut again = again;
        again.used(mine.id, 2_000).unwrap();
        assert!(again.undo(false).unwrap());
        let of = |library: &Library| {
            let entries = library.entries();
            let entry = entries.iter().find(|entry| entry.id == mine.id).unwrap();
            (entry.used, entry.uses)
        };
        assert_eq!(of(&again), (1_000, 2));
        // A library of before the counting: used at some time counts once.
        again.set(mine.id, USES_KEY, Value::Int(0)).unwrap();
        assert_eq!(of(&again), (1_000, 1));
        again.used(mine.id, 3_000).unwrap();
        assert_eq!(of(&again), (3_000, 2));

        // A PNG copies in under a free name; anything else does not.
        let copied = add_file(&folder, TIP, &folder.join("materials").join("Mine.png")).unwrap();
        assert!(copied.ends_with("tips/Mine.png") || copied.ends_with("tips\\Mine.png"));
        let twice = add_file(&folder, TIP, &copied).unwrap();
        assert!(twice.to_string_lossy().contains("Mine (2)"));
        assert!(add_file(&folder, IMAGE, Path::new("notes.txt")).is_err());
        let found = Library::scan(&kinds, Some(&folder));
        assert_eq!(
            found
                .entries()
                .iter()
                .filter(|entry| entry.material.kind == TIP)
                .count(),
            2
        );
        let _ = sue_platform::fs::remove_dir_all(&folder);
    }
}

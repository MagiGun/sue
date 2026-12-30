//! OpenEXR files: opened with the layers they hold, and one question for
//! those with light above white.

use std::path::{Path, PathBuf};

use egui::{ColorImage, Image, TextureHandle, TextureOptions, Ui, vec2};
use sue_core::txn::{Batch, Relate, SpawnEntity};
use sue_core::{CHILD, Entity, EntityId, OrderKey, RasterTile2D, Relation};
use sue_io::openexr::{File, Layer};
use sue_model::{class, picture};
use sue_wm::ui::{form_grid, slider};
use sue_wm::{AppletContext, Theme};

use super::{Landing, SuePaint, has_extension};
use crate::dialogs::{Dialog, Outcome};
use crate::doc::{self, MEMBER};

/// How much light to keep, tried on a small copy of the picture.
#[derive(Clone)]
pub(crate) struct Exposure {
    small: File,
    /// In stops.
    pub value: f64,
    shown: Option<(f64, TextureHandle)>,
}

impl std::fmt::Debug for Exposure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Exposure").field(&self.value).finish()
    }
}

impl Exposure {
    /// The question, when `file` holds colors brighter than white.
    fn of(file: &File) -> Option<Self> {
        (file.brightest() > 1.004).then(|| Self {
            small: file.small(480),
            value: 0.0,
            shown: None,
        })
    }

    /// The same for a run of pictures, asked of its first, middle and last.
    pub fn of_run(paths: &[PathBuf]) -> Option<Self> {
        let at = |index: usize| paths.get(index);
        [
            at(0),
            at(paths.len() / 2),
            at(paths.len().saturating_sub(1)),
        ]
        .into_iter()
        .flatten()
        .filter(|path| has_extension(path, &["exr"]))
        .find_map(|path| {
            let bytes = sue_platform::fs::read(path).ok()?;
            Self::of(&sue_io::openexr::read(&bytes).ok()?)
        })
    }

    /// The picture and the bar. Answers whether the bar moved.
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        if self.shown.as_ref().is_none_or(|(at, _)| *at != self.value)
            && let Ok(tile) = self.small.flat(self.value as f32)
        {
            let size = [tile.width() as usize, tile.height() as usize];
            let image = ColorImage::from_rgba_unmultiplied(size, tile.bytes().unwrap_or_default());
            let texture = ui
                .ctx()
                .load_texture("openexr-exposure", image, TextureOptions::LINEAR);
            self.shown = Some((self.value, texture));
        }
        if let Some((_, texture)) = &self.shown {
            let tall = 260.0;
            let room = vec2(ui.available_width(), tall);
            ui.vertical_centered(|ui| ui.add(Image::new(texture).max_size(room)));
        }
        let label = tr!("exr-exposure");
        let moved = form_grid(ui, "openexr-exposure", theme, |grid| {
            grid.row(&label, |ui| {
                slider("openexr-exposure", &mut self.value, -10.0..=10.0)
                    .name(&label)
                    .default_value(0.0)
                    .decimals(1)
                    .step(0.1)
                    .show(ui, theme)
                    .changed()
            })
            .inner
        });
        if moved {
            ui.ctx().request_repaint();
        }
        moved
    }
}

/// How the files that come in now are read.
#[derive(Clone, Copy, Debug)]
pub(in crate::studio) struct Reading {
    pub exposure: f32,
    /// Each is one layer: the finished picture.
    pub flat: bool,
}

#[derive(Clone)]
struct Waiting {
    path: PathBuf,
    bytes: Vec<u8>,
    as_layer: bool,
    at: Option<Landing>,
    /// Where it goes: Batch Import turns to a new page for each file.
    picture: Option<EntityId>,
}

/// The files that wait for an answer. They all take the same one.
#[derive(Clone)]
pub(crate) struct Question {
    exposure: Exposure,
    waiting: Vec<Waiting>,
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let paths = self.waiting.iter().map(|waiting| &waiting.path);
        f.debug_list().entries(paths).finish()
    }
}

impl Question {
    pub fn show(&mut self, ui: &mut Ui, theme: &Theme) -> Outcome {
        self.exposure.show(ui, theme);
        Outcome::Open
    }
}

/// Reads a file and says in plain words what is wrong with it.
pub(super) fn read(file: &str, bytes: &[u8]) -> Result<File, String> {
    sue_io::openexr::read(bytes).map_err(|error| failed(file, error))
}

fn failed(file: &str, error: &str) -> String {
    let error = sue_lang::translate("io", error);
    tr!("cannot-open", file = file, error = crate::why(&error))
}

/// The finished picture alone, for the places that take one picture.
pub(super) fn flat(file: &str, bytes: &[u8], exposure: f32) -> Result<RasterTile2D, String> {
    let read = read(file, bytes)?;
    read.flat(exposure).map_err(|error| failed(file, &error))
}

impl SuePaint {
    /// Whether `bytes` have to wait for the exposure.
    pub(super) fn waits_for_exposure(
        &mut self,
        path: &Path,
        file: &str,
        bytes: &[u8],
        as_layer: bool,
        at: Option<Landing>,
    ) -> Result<bool, String> {
        if self.files.exr.is_some() || sue_platform::is_agent_session() {
            return Ok(false);
        }
        let Some(exposure) = Exposure::of(&read(file, bytes)?) else {
            return Ok(false);
        };
        let waiting = Waiting {
            path: path.to_path_buf(),
            bytes: bytes.to_vec(),
            as_layer,
            at,
            picture: self.picture(),
        };
        if let Some(Dialog::OpenExr(question)) = &mut self.dialog {
            question.waiting.push(waiting);
        } else {
            self.dialog = Some(Dialog::OpenExr(Box::new(Question {
                exposure,
                waiting: vec![waiting],
            })));
        }
        Ok(true)
    }

    pub(crate) fn openexr_ok(&mut self, cx: &mut AppletContext<'_>, question: &Question) {
        self.files.exr = Some(Reading {
            exposure: question.exposure.value as f32,
            flat: false,
        });
        for one in &question.waiting {
            if one.as_layer
                && let Some(picture) = one.picture.filter(|id| self.picture() != Some(*id))
            {
                self.activate(&cx.world.arena, picture);
            }
            self.open_read(cx, &one.path, &one.bytes, one.as_layer, one.at);
        }
        self.files.exr = None;
    }

    /// Opens a file with its layers: a canvas of its own, or above the
    /// current layer, in a folder when there are several.
    pub(super) fn open_exr(
        &mut self,
        cx: &mut AppletContext<'_>,
        path: &Path,
        name: &str,
        file: &str,
        bytes: &[u8],
        as_layer: bool,
    ) -> Result<(), String> {
        let exposure = self.files.exr.map_or(0.0, |reading| reading.exposure);
        let made = read(file, bytes)?
            .picture(name, exposure)
            .map_err(|error| failed(file, &error))?;
        let mut layers: Vec<Entity> = made.layers.into_iter().map(Layer::into_entity).collect();
        // The finished picture, which is what one looks for.
        let main = layers.first().map(Entity::id);
        let mut edit = Batch::new(tr!("open-3", file = file));
        let current = self.picture().filter(|_| as_layer);
        let mut members = Vec::new();
        let (picture, keys) = if let Some(picture) = current {
            let folder = (layers.len() > 1)
                .then(|| Entity::empty(name, class::FOLDER).with_property(doc::OPEN, true));
            for layer in &mut layers {
                crate::depth::fit(&cx.world.arena, picture, layer);
            }
            if let Some(folder) = &folder {
                members.extend(layers.iter().map(|layer| (folder.id(), layer.id())));
            }
            layers.extend(folder);
            let arena = &cx.world.arena;
            let (keys, outer) = doc::landing(arena, picture, self.layer(), layers.len());
            members.extend(outer.zip(layers.last().map(Entity::id)));
            (picture, keys)
        } else {
            let [width, height] = made.size;
            let mut image = Entity::empty(name, class::IMAGE)
                .with_property(picture::WIDTH, i64::from(width))
                .with_property(picture::HEIGHT, i64::from(height))
                .with_property(picture::DEPTH, 16_i64)
                .with_meta(sue_io::meta::BYTES, bytes.len().to_string());
            if sue_platform::fs::image_drop::bytes(path).is_none() {
                image.set_meta(sue_io::meta::SOURCE, path.display().to_string());
            }
            let picture = image.id();
            edit = edit.then(SpawnEntity::new(image));
            (picture, OrderKey::sequence(None, layers.len()))
        };
        for (layer, key) in layers.into_iter().zip(keys) {
            let child = Relation::new(picture, CHILD, layer.id()).ordered(key);
            edit = edit.then(SpawnEntity::new(layer).with_relation(child));
        }
        for (folder, layer) in members {
            edit = edit.then(Relate::new(Relation::new(folder, MEMBER, layer)));
        }
        if !Self::apply(cx, edit) {
            return Ok(());
        }
        if current.is_none() {
            self.activate(&cx.world.arena, picture);
            if sue_platform::fs::image_drop::bytes(path).is_some() {
                // Dropped from another program: no file holds it.
                self.clean.insert(picture, u64::MAX);
            } else {
                self.saved_at.insert(picture, cx.history.cursor());
                self.stroke_marks.saved_now(picture, cx.arena());
            }
        }
        if let Some(doc) = self.doc_mut() {
            doc.layer = main;
            doc.picked.clear();
            doc.mask_edit = false;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;

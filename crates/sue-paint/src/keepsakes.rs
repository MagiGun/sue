//! What Sue Paint puts into a person's own copy of their things
//! ([`sue_wm::keepsakes`]), offered before an update.
//!
//! Each thing goes in as the file its own Export makes, so its own Import
//! brings it back: brushes as `.suebrush`, materials as `.suepack`, color
//! sets as `.gpl` (which other painting programs read too), Auto Action
//! sets as `.sueactions` and workspaces as `.sueworkspace`. Sue Paint's
//! whole folder goes along as it is, for what has no such file.
//!
//! A project's pictures go in as `.clip`, one for each page, because every
//! version of Sue opens that, and so does Clip Studio Paint.

use sue_core::{EntityId, JobContext, SueFile};
use sue_model::picture;
use sue_wm::AppletContext;
use sue_wm::keepsakes::{Keepsake, KeepsakeSource, Made, PutCopy, file_name};

use crate::brush_rows::share;
use crate::composite::RenderOptions;
use crate::materials::{Entry, Source, pack};
use crate::studio::SuePaint;
use crate::tools::SubTool;
use crate::{clip_io, colorsets, composite, story};

/// The most brushes one `.suebrush` file holds.
const BRUSHES: usize = 256;

impl SuePaint {
    /// Everything Sue Paint keeps for the person outside their files.
    pub(crate) fn make_keepsakes(&mut self, cx: &mut AppletContext<'_>) -> Vec<Keepsake> {
        // Sue may never have shown the canvas in this run.
        self.load_extras(cx);
        self.brush_rows_frame(cx);
        let folder = colorsets::folder(cx);
        self.color_sets.load(folder.as_deref());
        let mut kept = Vec::new();
        self.keep_brushes(&mut kept);
        self.keep_materials(cx, &mut kept);
        self.keep_colors(&mut kept);
        self.keep_actions(&mut kept);
        self.keep_workspaces(&mut kept);
        if let Some(folder) = folder.filter(|folder| sue_platform::fs::is_dir(folder)) {
            kept.push(Keepsake {
                group: tr!("keep-settings"),
                back: tr!("keep-settings-back"),
                name: tr!("keep-paint-folder"),
                count: 0,
                source: KeepsakeSource::Folder(folder),
            });
        }
        kept
    }

    /// The brushes a person added, copied or renamed.
    fn keep_brushes(&self, kept: &mut Vec<Keepsake>) {
        let own: Vec<SubTool> = self
            .toolbox
            .slots()
            .iter()
            .flat_map(|slot| slot.subs())
            .filter(|sub| sub.tool.paints() && is_own(sub))
            .cloned()
            .collect();
        if own.is_empty() {
            return;
        }
        kept.push(Keepsake {
            group: tr!("keep-brushes"),
            back: tr!("keep-brushes-back"),
            name: format!("{}.suebrush", tr!("keep-brushes-file")),
            count: own.len(),
            source: KeepsakeSource::Make(Box::new(move |_| {
                let mut made = Made::default();
                for some in own.chunks(BRUSHES) {
                    pack_up(some, &share::export, &|sub| sub.name.clone(), &mut made);
                }
                made
            })),
        });
    }

    /// The pictures, patterns and brush tips a person registered.
    fn keep_materials(&mut self, cx: &AppletContext<'_>, kept: &mut Vec<Keepsake>) {
        let own: Vec<Entry> = self
            .material_entries(cx)
            .into_iter()
            .filter(|entry| {
                matches!(entry.material.source, Source::File(_)) && pack::supported(entry)
            })
            .collect();
        if own.is_empty() {
            return;
        }
        kept.push(Keepsake {
            group: tr!("keep-materials"),
            back: tr!("keep-materials-back"),
            name: format!("{}.{}", tr!("keep-materials-file"), pack::EXTENSION),
            count: own.len(),
            source: KeepsakeSource::Make(Box::new(move |_| {
                let mut made = Made::default();
                for some in own.chunks(pack::MAX_ENTRIES) {
                    pack_up(
                        some,
                        &pack::export,
                        &|entry| entry.material.name.clone(),
                        &mut made,
                    );
                }
                made
            })),
        });
    }

    /// The color sets that are not as Sue Paint brings them.
    fn keep_colors(&self, kept: &mut Vec<Keepsake>) {
        let builtin = colorsets::builtin();
        for set in &self.color_sets.sets {
            if !builtin.contains(set) {
                kept.push(Keepsake {
                    group: tr!("keep-colors"),
                    back: tr!("keep-colors-back"),
                    name: format!("{}.gpl", file_name(&set.name)),
                    count: 1,
                    source: KeepsakeSource::Bytes(colorsets::export_gpl(set).into_bytes()),
                });
            }
        }
    }
}

/// `some` in one file, or in halves while `export` refuses all of it (too
/// large, or one that cannot go in). What it refuses alone is named.
fn pack_up<T>(
    some: &[T],
    export: &impl Fn(&[T]) -> Result<Vec<u8>, String>,
    name: &impl Fn(&T) -> String,
    made: &mut Made,
) {
    match export(some) {
        Ok(bytes) => made.files.push(bytes),
        Err(_) if some.len() > 1 => {
            let (first, rest) = some.split_at(some.len() / 2);
            pack_up(first, export, name, made);
            pack_up(rest, export, name, made);
        }
        Err(error) => made
            .left
            .extend(some.iter().map(|one| format!("{}: {error}", name(one)))),
    }
}

/// `true` for a brush that did not come with Sue Paint.
fn is_own(sub: &SubTool) -> bool {
    sub.shared_brush.is_some()
        || !sub
            .tool
            .sub_tools()
            .iter()
            .any(|original| original.name == sub.name)
}

/// The pictures of the project in `file` as `.clip` files, handed to `put`
/// one by one. A picture `.clip` cannot hold (one with a World Space
/// camera) goes in as it looks, as a PNG.
pub(crate) fn open_copies(
    file: &SueFile,
    title: &str,
    job: &JobContext,
    put: &mut PutCopy<'_>,
) -> Result<(), String> {
    let arena = file
        .arena(&sue_model::registry())
        .map_err(|error| error.to_string())?;
    // A story's pages in their order, then the pictures in none.
    let mut pictures: Vec<EntityId> = Vec::new();
    for (_, entity) in arena.iter() {
        if entity.class() == story::STORY {
            pictures.extend(story::pages(&arena, entity.id()));
        }
    }
    for (_, entity) in arena.iter() {
        if picture::is_picture(entity) && !pictures.contains(&entity.id()) {
            pictures.push(entity.id());
        }
    }
    let many = pictures.len() > 1;
    let digits = pictures.len().to_string().len().max(2);
    for (index, id) in pictures.into_iter().enumerate() {
        if job.is_cancelled() {
            return Ok(());
        }
        let name = if many {
            format!("{title} {:0digits$}", index + 1)
        } else {
            title.to_owned()
        };
        match clip_io::encode(&arena, id) {
            Ok(bytes) => put(&format!("{name}.clip"), &bytes)?,
            Err(error) => {
                let tile = composite::flatten(&arena, id, RenderOptions::default()).ok_or(error)?;
                put(&format!("{name}.png"), &sue_io::encode_png(&tile)?)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

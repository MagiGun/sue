//! Use the regular cancellable Transfers queue. Capture only the model
//! and its painted materials, never the rest of the picture.

use std::io::{Error, ErrorKind};
use std::path::Path;

use sue_core::Arena;
use sue_wm::AppletContext;

use super::{Done, Steps, SuePaint, What, before_writing};
use crate::three::paint::RenderSource;

fn write_archive(path: &Path, source: RenderSource, steps: Steps<'_>) -> Result<Done, String> {
    before_writing(path, steps)?;
    let mut done = Done::default();
    // Exclusive creation is checked by the filesystem, including for a
    // racing export to the same destination. A failed stream is removed.
    sue_platform::fs::write_new_with(path, |target| {
        let (slots, bytes) = source
            .write_textures(target, |fraction| {
                steps.go_on()?;
                steps.set(fraction);
                Ok(())
            })
            .map_err(Error::other)?;
        done.files = 1;
        done.frames = slots;
        done.bytes = bytes;
        steps.go_on().map_err(Error::other)
    })
    .map_err(|error| {
        if error.kind() == ErrorKind::AlreadyExists {
            tr!("model-textures-exists")
        } else {
            error.to_string()
        }
    })?;
    Ok(done)
}

impl SuePaint {
    fn exporting_textures(&self) -> bool {
        self.exports
            .running
            .iter()
            .any(|job| job.what == What::Textures)
    }

    /// Command queries do not decode the model or scan any triangles.
    pub(crate) fn can_export_model_textures(&self, arena: &Arena) -> bool {
        !self.exporting_textures()
            && self
                .object_3d(arena)
                .and_then(|(_, id)| arena.get_by_id(id).ok())
                .is_some_and(crate::model3d::is_imported)
    }

    pub(crate) fn export_model_textures(&mut self, cx: &mut AppletContext<'_>, path: &Path) {
        if self.exporting_textures() {
            cx.fail(tr!("model-textures-busy"));
            return;
        }
        let arena = &cx.world.arena;
        let Some(model) = self
            .object_3d(arena)
            .and_then(|(_, id)| arena.get_by_id(id).ok())
            .filter(|model| crate::model3d::is_imported(model))
        else {
            cx.fail(tr!("model-textures-select"));
            return;
        };
        let Some(source) = RenderSource::capture(arena, model) else {
            cx.fail(tr!("model-textures-missing"));
            return;
        };
        let mut destination = path.to_path_buf();
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            destination.as_mut_os_string().push(".zip");
        }
        let target = destination.clone();
        self.run_export(cx, What::Textures, &destination, move |steps| {
            write_archive(&target, source, steps)
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_survives_and_failure_removes_the_partial_archive() {
        let path = std::env::temp_dir().join(format!(
            "sue-uv-{}-{}.zip",
            std::process::id(),
            sue_core::clock::since_epoch().as_nanos()
        ));
        let arena = Arena::new();
        let model = sue_core::Entity::empty("Unmapped", sue_model::class::MODEL);
        let input = || RenderSource::capture(&arena, &model).unwrap();
        sue_platform::fs::write_new(&path, b"existing").unwrap();
        assert_eq!(
            write_archive(&path, input(), Steps::NOW).unwrap_err(),
            tr!("model-textures-exists")
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"existing");
        sue_platform::fs::remove_file(&path).unwrap();
        assert!(write_archive(&path, input(), Steps::NOW).is_err());
        assert!(!path.exists());
        // The same name can now be used for a real export. Count the
        // one ZIP and its two material folders separately.
        let (obj, _) = crate::model3d::sample::painted_obj();
        let model = crate::model3d::import(obj, "Fabric", "obj", &|_| None).unwrap();
        let captured = RenderSource::capture(&arena, &model).unwrap();
        let done = write_archive(&path, captured, Steps::NOW).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        sue_platform::fs::remove_file(&path).unwrap();
        assert_eq!((done.files, done.frames, done.bytes), (1, 2, bytes.len()));
        let files = sue_io::zip::read_zip(&bytes).unwrap();
        assert_eq!(
            files
                .iter()
                .filter(|(name, _)| name.ends_with("/UV.png"))
                .count(),
            2
        );
    }
}

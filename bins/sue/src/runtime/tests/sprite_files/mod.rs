//! Files of pixel art in Sue Paint, as a person opens, draws, saves and
//! exports them: Aseprite files, sprite sheets and palettes.

use super::*;
use sue_core::{Arena, EntityId};
use sue_io::ase::{self, Ase, testkit};
use sue_paint::{anim, composite, doc};

mod aseprite;
mod palettes;
mod sheets;

/// Sue Paint with a folder for files.
struct Files {
    paint: PaintDriver,
}

impl Files {
    fn new(tag: &str) -> Self {
        Self {
            paint: PaintDriver::new(tag),
        }
    }

    /// Writes `bytes` as `name` in the folder.
    fn put(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.paint.root.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// Opens `path` as a dropped file is.
    fn open(&mut self, path: &std::path::Path) {
        let now = self.paint.now;
        self.paint.runtime.request(
            ShellRequest::OpenFile(path.to_owned()),
            &mut NoTextures,
            now,
        );
        self.paint.settle(12);
    }

    fn command(&mut self, command: &str) {
        self.paint.command(command);
        self.paint.settle(4);
    }

    fn arena(&self) -> &Arena {
        &self.paint.runtime.engine.world.arena
    }

    /// The canvas in front.
    fn picture(&self) -> EntityId {
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let applet = self.paint.runtime.applets.get(&paint);
        applet.and_then(|applet| applet.focus()).unwrap()
    }

    /// Whether Sue Paint would ask to save something.
    fn unsaved(&self) -> usize {
        let paint = AppletId::new(sue_paint::ID).unwrap();
        let applet = self.paint.runtime.applets.get(&paint).unwrap();
        applet.unsaved(self.arena()).len()
    }

    /// Answers the picker that is open with `path`.
    fn pick(&mut self, path: &std::path::Path) {
        let asked = self.paint.runtime.pending_pick().cloned();
        let now = self.paint.now;
        self.paint.runtime.request(
            ShellRequest::Picked {
                pick: asked.expect("a picker is open"),
                path: path.to_owned(),
            },
            &mut NoTextures,
            now,
        );
        self.paint.settle(12);
    }

    /// The names of the canvas's layers, bottom first, without the cels
    /// of its animation folders.
    fn names(&self) -> Vec<String> {
        let arena = self.arena();
        let layers = doc::layers(arena, self.picture()).into_iter();
        let cel = |id| {
            let folder = doc::folder_of(arena, id);
            folder.is_some_and(|folder| anim::is_animation_folder(arena, folder))
        };
        layers
            .filter(|info| !cel(info.id))
            .map(|info| info.name)
            .collect()
    }
}

/// What `picture` shows on the timeline's frame `frame`, straight RGBA.
fn shown(arena: &Arena, picture: EntityId, frame: u32) -> Vec<[u8; 4]> {
    let view = anim::frame_view(arena, picture, frame, None, None);
    let options = composite::RenderOptions {
        paper: true,
        drafts: false,
    };
    let flat = composite::flatten_view(arena, picture, options, view.as_ref()).unwrap();
    flat.bytes().unwrap().as_chunks::<4>().0.to_vec()
}

//! Sue Paint's materials library as the workspace keeps it between
//! frames, and the pictures of its files on Sue START's cards.
//!
//! The Hub's Materials place that lived here went with the Hub in 0.0.9:
//! Sue START lists only the recent projects. The materials stay in the
//! workspace, in the Material palette. Everything here is on this device;
//! nothing goes online.

use std::path::PathBuf;

use sue_wm::files::Thumbnailer;

use crate::materials::Library;

mod thumbnail;

/// How Sue Paint makes a card's picture of one of its files.
pub(crate) fn thumbnailer() -> Thumbnailer {
    Thumbnailer::from_reader(thumbnail::make)
}

/// A branch of the materials tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Node {
    /// Every material.
    #[default]
    All,
    /// One kind, by id.
    Kind(String),
    /// The favorites.
    Favorite,
    /// The ones used, newest first.
    Recent,
}

/// The material library the workspace's palettes read, found when first
/// asked for (with the folder it was found in), and whether the cache
/// was looked through for what older versions left in it.
#[derive(Debug, Default)]
pub(crate) struct MaterialsPlace {
    library: Option<(Option<PathBuf>, Library)>,
}

impl MaterialsPlace {
    /// The materials changed on disk; find them again.
    pub(crate) fn materials_changed(&mut self) {
        self.library = None;
    }

    /// The library in `folder`, found again when the folder changed or
    /// the files did.
    pub(crate) fn library(
        &mut self,
        kinds: &crate::materials::MaterialKinds,
        folder: Option<PathBuf>,
    ) -> &mut Library {
        if self
            .library
            .as_ref()
            .is_none_or(|(scanned, library)| *scanned != folder || library.stale())
        {
            let library = Library::scan(kinds, folder.as_deref());
            self.library = Some((folder, library));
        }
        let (_, library) = self.library.as_mut().expect("found above");
        library
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::ReversibleTransaction;
    use sue_wm::files::Thumbs;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sue-paint-hub-{tag}-{}", std::process::id()));
        let _ = sue_platform::fs::remove_dir_all(&dir);
        sue_platform::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_hub_draws_a_project_without_a_preview_of_its_own() {
        // A Sue Paint project holds no THMB preview yet, so its card's
        // picture comes from Sue Paint's thumbnailer.
        let root = temp("thumb");
        let mut arena = sue_core::Arena::new();
        let (mut edit, picture) = crate::doc::create(&crate::doc::NewPicture {
            name: "Card".to_owned(),
            width: 40,
            height: 20,
            ..crate::doc::NewPicture::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        assert!(arena.get_by_id(picture).is_ok());
        let mut file = sue_core::SueFile::new();
        file.set_arena(&arena);
        let project = root.join("Card.sue");
        sue_platform::fs::write(&project, file.to_bytes()).unwrap();

        let mut thumbs = Thumbs::new(Some(thumbnailer()));
        assert!(thumbs.get(&project).is_none());
        let begun = sue_core::clock::Instant::now();
        while thumbs.poll() {
            assert!(begun.elapsed().as_secs() < 20);
            std::thread::yield_now();
        }
        let (_, thumb) = thumbs.get(&project).expect("Sue Paint's picture");
        assert_eq!(thumb.size, [40, 20]);
        assert_eq!(&thumb.pixels[..4], &[255, 255, 255, 255], "white paper");
        // Without Sue Paint's thumbnailer the shared browser has none.
        let mut plain = Thumbs::default();
        assert!(plain.get(&project).is_none());
        while plain.poll() {
            std::thread::yield_now();
        }
        assert!(plain.get(&project).is_none());
        let _ = sue_platform::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_new_canvas_page_opens_by_its_own_names() {
        let mut page = crate::mobile::NewCanvas::default();
        assert!(page.navigate("new-canvas"));
        assert_eq!(page.category, Some(0));
        assert!(page.navigate("new-canvas/2"));
        assert_eq!(page.category, Some(2));
        assert!(page.navigate("new-canvas/close"));
        assert_eq!(page.category, None);
        assert!(!page.navigate("new-canvas/x"));
        assert!(!page.navigate("start/new"));
    }
}

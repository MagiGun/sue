use super::*;
use crate::{
    dialogs::{NewDialog, Project, new::settings_edit},
    doc::NewPicture,
    story::{self, InnerBorder},
};
use sue_core::{Arena, ReversibleTransaction};

#[test]
fn full_comic_initializes_every_page_and_previews_drafts_without_writing() {
    let spec = NewPicture {
        width: 300,
        height: 200,
        dpi: 254.0,
        ..NewPicture::default()
    };
    let mut new = NewDialog::new(&spec);
    new.choose(Project::ComicAll);
    new.width = spec.width;
    new.height = spec.height;
    new.dpi = spec.dpi;
    new.borders.bleed_mm = 0.0;
    new.borders.inner = Some(InnerBorder {
        size: [280.0, 180.0],
        offset: [0.0; 2],
    });
    let mut arena = Arena::new();
    let (mut create, _, pages) = story::create(&spec, 2, "Borders", false).unwrap();
    create.apply(&mut arena).unwrap();
    let page = pages[0];
    settings_edit(&arena, page, &new)
        .unwrap()
        .apply(&mut arena)
        .unwrap();
    let initial = new.borders.borders([300, 200], spec.dpi);
    for id in pages {
        assert_eq!(story::borders(&arena, id), Some(initial));
    }

    let mut dialog = CanvasProperties {
        picture: page,
        name: String::new(),
        dpi: spec.dpi,
        deep: false,
        paper: None,
        paper_color: [255; 3],
        paper_shown: false,
        crop_only: true,
        borders: Some((
            BorderSettings::of(arena.get_by_id(page).unwrap()),
            [300, 200],
        )),
    };
    assert_eq!(dialog.preview_borders(), Some(initial));
    let draft = &mut dialog.borders.as_mut().unwrap().0;
    draft.inner = Some(InnerBorder {
        size: [280.0, 170.0],
        offset: [0.0, -5.0],
    });
    assert_eq!(
        dialog.preview_borders().unwrap().inner,
        [10.0, 10.0, 290.0, 180.0]
    );
    assert_eq!(story::borders(&arena, page), Some(initial));
}

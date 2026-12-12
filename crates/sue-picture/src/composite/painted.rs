//! Which layers show paint where: the layers the Operation tool's Select
//! layer (and Move layer's click) picks. A layer counts at a pixel when
//! the compositor lays anything of it there: shown with every folder
//! around it, with opacity, not masked away (its own mask and its
//! folders'), and, when it clips to the layer below, only where that one
//! shows. Whatever covers it from above does not matter.

use std::collections::HashSet;

use sue_core::{Arena, EntityId};

use super::gather::{Layer, Source, gather_view, prepare};
use super::rows::{Stack, fold, laid};
use super::{FrameView, RenderOptions, split};

/// The layers of `picture` (never folders) that show anything in the
/// picture pixels `[x0, y0, x1, y1]` (right and bottom left out), as
/// frame `view` shows them and with `options`' paper and drafts.
#[must_use]
pub fn painted_in(
    arena: &Arena,
    picture: EntityId,
    [x0, y0, x1, y1]: [u32; 4],
    options: RenderOptions,
    view: Option<&FrameView>,
) -> HashSet<EntityId> {
    if x1 <= x0 || y1 <= y0 {
        return HashSet::new();
    }
    let mut layers = gather_view(arena, picture, options, view);
    prepare(&mut layers, [x0, y0, x1, y1]);
    let mut all = Vec::new();
    every_id(&layers, &mut all);
    let rows: Vec<u32> = (y0..y1).collect();
    let found = split(&rows, |&y| {
        let mut seen = HashSet::new();
        for x in x0..x1 {
            shown_at(&layers, x, y, &mut seen);
            if seen.len() == all.len() {
                break;
            }
        }
        seen
    });
    found.into_iter().flatten().collect()
}

/// Every layer of `layers` with an id that is not a folder, members of
/// folders included.
fn every_id(layers: &[Layer<'_>], out: &mut Vec<EntityId>) {
    for layer in layers {
        match &layer.source {
            Source::Group(members) => every_id(members, out),
            Source::Correction(_) => {}
            _ => out.extend(layer.id),
        }
    }
}

/// Walks `layers` at `(x, y)` as [`fold`] does, putting into `seen` each
/// one the compositor lays anything of there.
fn shown_at(layers: &[Layer<'_>], x: u32, y: u32, seen: &mut HashSet<EntityId>) {
    let mut state = Stack::EMPTY;
    let state = &mut state;
    for layer in layers {
        // A correction changes what is below it; it has no paint of its
        // own, and the base clipped layers clip to stays as it was.
        if matches!(layer.source, Source::Correction(_)) {
            continue;
        }
        if layer.empty_at(x, y) {
            if !layer.style.clip {
                state.base_visible = layer.style.visible;
                state.base_alpha = 0.0;
            }
            continue;
        }
        let source = laid(layer, x, y, state, |members| {
            let mut inner = Stack::EMPTY;
            fold(members, x, y, &mut inner);
            inner.color
        });
        if !source.is_some_and(|source| source[3] > 0.0) {
            continue;
        }
        match &layer.source {
            // The folder lays something here: its members that show in it
            // are what does.
            Source::Group(members) => shown_at(members, x, y, seen),
            _ => {
                if let Some(id) = layer.id {
                    seen.insert(id);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{self, NewPicture};
    use sue_core::{PixelFormat, RasterTile2D, UndoStack};
    use sue_model::picture;

    /// A picture `width` by 1 with no paper and no layer.
    fn blank(width: u32) -> (Arena, EntityId, UndoStack<Arena>) {
        let mut arena = Arena::new();
        let mut history = UndoStack::new();
        let (edit, picture) = doc::create(&NewPicture {
            width,
            height: 1,
            paper: None,
            ..NewPicture::default()
        })
        .unwrap();
        history.apply(&mut arena, edit).unwrap();
        let first = doc::layers(&arena, picture)
            .into_iter()
            .find(|info| info.kind == picture::LayerKind::Raster)
            .unwrap()
            .id;
        history
            .apply(
                &mut arena,
                doc::Edit::new("Delete").then(doc::delete(first)),
            )
            .unwrap();
        (arena, picture, history)
    }

    /// A raster layer on top, its alpha one a column.
    fn layer(
        arena: &mut Arena,
        history: &mut UndoStack<Arena>,
        picture: EntityId,
        alpha: &[u8],
    ) -> EntityId {
        let bytes: Vec<u8> = alpha.iter().flat_map(|a| [0, 0, 0, *a]).collect();
        let raster =
            RasterTile2D::from_bytes(alpha.len() as u32, 1, PixelFormat::Rgba8, bytes).unwrap();
        let (spawn, id) =
            doc::add_layer_pixels(arena, picture, None, "Layer".to_owned(), raster).unwrap();
        history
            .apply(arena, doc::Edit::new("Add").then(spawn))
            .unwrap();
        id
    }

    fn set(
        arena: &mut Arena,
        history: &mut UndoStack<Arena>,
        id: EntityId,
        key: &str,
        value: impl Into<sue_core::Value>,
    ) {
        history.apply(arena, doc::set(id, key, value)).unwrap();
    }

    fn at(arena: &Arena, picture: EntityId, x: u32) -> HashSet<EntityId> {
        painted_in(
            arena,
            picture,
            [x, 0, x + 1, 1],
            RenderOptions::default(),
            None,
        )
    }

    #[test]
    fn a_layer_counts_where_it_has_paint_whatever_covers_it() {
        let (mut arena, picture, mut history) = blank(3);
        let low = layer(&mut arena, &mut history, picture, &[255, 255, 0]);
        let high = layer(&mut arena, &mut history, picture, &[255, 0, 0]);
        assert_eq!(at(&arena, picture, 0), HashSet::from([low, high]));
        assert_eq!(at(&arena, picture, 1), HashSet::from([low]));
        assert!(at(&arena, picture, 2).is_empty());
        let all = painted_in(
            &arena,
            picture,
            [1, 0, 3, 1],
            RenderOptions::default(),
            None,
        );
        assert_eq!(all, HashSet::from([low]));
    }

    #[test]
    fn hidden_folders_and_no_opacity_hide_paint() {
        let (mut arena, picture, mut history) = blank(1);
        let ink = layer(&mut arena, &mut history, picture, &[255]);
        let (edit, inner) = doc::new_folder(&arena, picture, Some(ink), true);
        history.apply(&mut arena, edit).unwrap();
        let (edit, outer) = doc::new_folder(&arena, picture, Some(inner), true);
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(doc::folders_around(&arena, ink), vec![inner, outer]);
        assert_eq!(at(&arena, picture, 0), HashSet::from([ink]));
        // The outer folder hidden: nothing in it shows, Through or not.
        set(&mut arena, &mut history, outer, picture::VISIBLE, false);
        assert!(at(&arena, picture, 0).is_empty());
        set(&mut arena, &mut history, outer, picture::BLEND, "normal");
        assert!(at(&arena, picture, 0).is_empty());
        set(&mut arena, &mut history, outer, picture::VISIBLE, true);
        assert_eq!(at(&arena, picture, 0), HashSet::from([ink]));
        // A folder at no opacity, then the layer itself.
        set(&mut arena, &mut history, inner, picture::OPACITY, 0.0);
        assert!(at(&arena, picture, 0).is_empty());
        set(&mut arena, &mut history, inner, picture::OPACITY, 1.0);
        set(&mut arena, &mut history, ink, picture::OPACITY, 0.0);
        assert!(at(&arena, picture, 0).is_empty());
    }

    #[test]
    fn masks_hide_paint_while_they_are_on() {
        let (mut arena, picture, mut history) = blank(2);
        let ink = layer(&mut arena, &mut history, picture, &[255, 255]);
        let (edit, _) = doc::new_mask(&arena, ink, |x, _| if x == 0 { 1.0 } else { 0.0 }).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(at(&arena, picture, 0), HashSet::from([ink]));
        assert!(at(&arena, picture, 1).is_empty());
        set(&mut arena, &mut history, ink, doc::MASK_ON, false);
        assert_eq!(at(&arena, picture, 1), HashSet::from([ink]));
        // A folder's mask hides its layers the same way.
        let (edit, folder) = doc::new_folder(&arena, picture, Some(ink), true);
        history.apply(&mut arena, edit).unwrap();
        let (edit, _) =
            doc::new_mask(&arena, folder, |x, _| if x == 0 { 0.0 } else { 1.0 }).unwrap();
        history.apply(&mut arena, edit).unwrap();
        assert!(at(&arena, picture, 0).is_empty());
        assert_eq!(at(&arena, picture, 1), HashSet::from([ink]));
    }

    #[test]
    fn a_clipped_layer_counts_only_where_its_base_shows() {
        let (mut arena, picture, mut history) = blank(2);
        let base = layer(&mut arena, &mut history, picture, &[255, 0]);
        let clipped = layer(&mut arena, &mut history, picture, &[255, 255]);
        set(&mut arena, &mut history, clipped, picture::CLIP, true);
        assert_eq!(at(&arena, picture, 0), HashSet::from([base, clipped]));
        assert!(at(&arena, picture, 1).is_empty());
        // Its base hidden, it shows nowhere.
        set(&mut arena, &mut history, base, picture::VISIBLE, false);
        assert!(at(&arena, picture, 0).is_empty());
    }

    #[test]
    fn a_fill_layer_counts_everywhere() {
        let (mut arena, picture, mut history) = blank(2);
        let black = sue_core::Color::srgb8(0, 0, 0);
        let (edit, fill) = doc::new_fill_layer(&arena, picture, None, "Fill", black);
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(at(&arena, picture, 1), HashSet::from([fill]));
    }
}

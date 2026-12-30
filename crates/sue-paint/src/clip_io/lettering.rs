//! An explicit edit for live lettering whose imported style missed the
//! emphasis of a regular face. Reopening a project never changes its text.

use sue_core::{Arena, EntityId, PixelFormat};
use sue_io::clip::{ClipContent, ClipTextRun, column, native};
use sue_io::sqlite::Value;
use sue_model::{Foreign, picture};

use super::{FORMAT, keep, print};
use crate::doc;
use crate::lettering::{Lettering, locked, retext};

/// Emphasis to **add** to one unchanged text layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub layer: EntityId,
    pub name: String,
    pub bold: bool,
    pub italic: bool,
}

/// The changes that can be made together on one page and the number
/// of otherwise matching layers omitted for each reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub picture: EntityId,
    pub changes: Vec<Change>,
    pub protected: usize,
    pub edited: usize,
}

fn lines(words: &str) -> String {
    words.replace("\r\n", "\n").replace('\r', "\n")
}

/// Compare the two retained descriptions, independent of the current
/// text. Only a single uniform run with missing emphasis is unambiguous.
/// In particular, never infer emphasis from the name of a layer or font.
fn original(foreign: &Foreign) -> Option<(ClipTextRun, bool, bool)> {
    if foreign.format != FORMAT || !matches!(foreign.part.as_str(), "layer" | "layer-copy") {
        return None;
    }
    let layer = keep::layer_from(&foreign.data).ok()?;
    let blob = |key| column(&layer.columns, key).and_then(Value::bytes);
    if ["TextLayerStringArray", "TextLayerAttributesArray"]
        .iter()
        .any(|key| blob(key).is_some_and(|data| !data.is_empty()))
    {
        return None;
    }
    let ClipContent::Text(mut imported) = layer.content? else {
        return None;
    };
    let mut source = native::text_of(blob("TextLayerString")?, blob("TextLayerAttributes")?)?;
    if imported.runs.len() != 1 || source.runs.len() != 1 {
        return None;
    }
    let mut before = imported.runs.pop()?;
    let after = source.runs.pop()?;
    before.text = lines(&before.text);
    if before.text.trim().is_empty()
        || before.text != after.text
        || before.font != after.font
        || before.size != after.size
        || before.color != after.color
        || (before.bold && !after.bold)
        || (before.italic && !after.italic)
    {
        return None;
    }
    let bold = after.bold && !before.bold;
    let italic = after.italic && !before.italic;
    (bold || italic).then_some((before, bold, italic))
}

/// Inspect the selected page without changing it. This hashes pixels
/// only for potential repairs. Keep the result while showing the dialog.
#[must_use]
pub fn preview(arena: &Arena, picture: EntityId) -> Preview {
    let mut plan = Preview {
        picture,
        changes: Vec::new(),
        protected: 0,
        edited: 0,
    };
    if !arena.get_by_id(picture).is_ok_and(picture::is_picture) {
        return plan;
    }
    for layer in picture::layers(arena, picture) {
        let Ok(entity) = arena.get_by_id(layer) else {
            continue;
        };
        if entity.class() != doc::TEXT {
            continue;
        }
        let Some(foreign) = entity.ext::<Foreign>() else {
            continue;
        };
        let Some((before, bold, italic)) = original(foreign) else {
            continue;
        };
        let Some(current) = Lettering::of(entity) else {
            continue;
        };
        if (!bold || current.style.bold) && (!italic || current.style.italic) {
            continue;
        }
        if locked(arena, layer) || picture::is_alpha_locked(entity) {
            plan.protected += 1;
            continue;
        }
        let mask = doc::mask_of(arena, layer).and_then(|id| arena.get_by_id(id).ok());
        if lines(&current.content) != before.text
            || current.style.bold != before.bold
            || current.style.italic != before.italic
            || !current.marks.marks().is_empty()
            || doc::raster(arena, layer).is_none_or(|r| r.format() != PixelFormat::Rgba8)
            || !foreign.unchanged(&print::layer(entity, mask))
        {
            plan.edited += 1;
            continue;
        }
        plan.changes.push(Change {
            layer,
            name: entity.name().to_owned(),
            bold,
            italic,
        });
    }
    plan
}

/// Build one undo step from a reviewed page. Retain the live layer's
/// placement, size, line endings and layout. Its raster can extend past
/// the canvas, so redraw at that raster's own size.
///
/// # Errors
/// The preview is empty, the page has changed or a layer cannot be redrawn.
pub fn restore(arena: &Arena, plan: &Preview) -> Result<doc::Edit, String> {
    let stale = || tr!("clip-lettering-stale");
    if plan.changes.is_empty() {
        return Err(tr!("clip-lettering-none"));
    }
    if preview(arena, plan.picture) != *plan {
        return Err(stale());
    }
    let mut edit = doc::Edit::new(tr!("clip-lettering-restore"));
    for change in &plan.changes {
        let id = change.layer;
        let mut live =
            Lettering::of(arena.get_by_id(id).map_err(|_| stale())?).ok_or_else(stale)?;
        live.style.bold |= change.bold;
        live.style.italic |= change.italic;
        let raster = doc::raster(arena, id).ok_or_else(stale)?;
        let step = retext(arena, id, &live, raster.width(), raster.height()).ok_or_else(stale)?;
        edit = edit.then(step);
    }
    Ok(edit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::{ReversibleTransaction, SueFile, UndoStack};
    use sue_io::clip::{ClipAlign, ClipBitmap, ClipDocument, ClipLayer, ClipText};

    // Retain the two descriptions an import of a regular face can have.
    // The CSP columns hold the emphasis. The imported run and the saved
    // text properties missed it and still use the original CRLF.
    fn title(name: &str, bold: bool, italic: bool) -> ClipLayer {
        let mut layer = ClipLayer::raster(name, -5, 0, ClipBitmap::color(192, 96, &[]));
        let mut text = ClipText {
            runs: vec![ClipTextRun {
                text: "Title\r\nline two".into(),
                font: "Tahoma".into(),
                size: 18.0,
                color: [24, 52, 89, 255],
                bold,
                italic,
                underline: false,
                strike: false,
            }],
            at: [12.0, 7.0],
            frame: None,
            vertical: false,
            align: ClipAlign::Start,
            line_spacing: 1.0,
        };
        layer.columns = native::text_columns(&text, None, 72.0, &layer.columns, layer.offset)
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        text.runs[0].bold = false;
        text.runs[0].italic = false;
        layer.content = Some(ClipContent::Text(text));
        layer
    }

    fn opened(layers: Vec<ClipLayer>) -> (Arena, EntityId) {
        let mut page = ClipDocument::new(192, 96, 72.0);
        page.root.children = layers;
        let (mut load, id, _) = crate::clip_io::new_picture(&page, "Page", "Open").unwrap();
        let mut arena = Arena::new();
        load.apply(&mut arena).unwrap();
        (arena, id)
    }

    fn text(arena: &Arena, id: EntityId) -> Lettering {
        Lettering::of(arena.get_by_id(id).unwrap()).unwrap()
    }

    #[test]
    fn emphasis_only_preserves_layout_and_undo_restores_pixels_and_properties() {
        let (mut arena, page) = opened(vec![
            title("Title", true, false),
            title("Aside", false, true),
            title("Plain", false, false),
        ]);
        let revision = arena.revision();
        let plan = preview(&arena, page);
        assert_eq!(plan.changes.len(), 2);
        assert_eq!(plan.changes.iter().filter(|c| c.italic).count(), 1);
        let id = plan.changes.iter().find(|c| c.bold).unwrap().layer;
        let mut expected = text(&arena, id);
        assert!(expected.content.contains("\r\n"));
        expected.style.bold = true;
        let pixels = doc::raster(&arena, id).unwrap().clone();
        let props = arena.get_by_id(id).unwrap().properties().clone();
        let edit = restore(&arena, &plan).unwrap();
        assert_eq!(arena.revision(), revision);
        let mut history = UndoStack::new();
        history.apply(&mut arena, edit).unwrap();
        assert_eq!(text(&arena, id), expected);
        let after = doc::raster(&arena, id).unwrap();
        assert_eq!(after.width(), pixels.width());
        assert_ne!(after.bytes(), pixels.bytes());
        for change in &plan.changes {
            let style = text(&arena, change.layer).style;
            assert_eq!((style.bold, style.italic), (change.bold, change.italic));
        }
        let done = preview(&arena, page);
        assert!(done.changes.is_empty());
        assert!(restore(&arena, &done).is_err());
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(doc::raster(&arena, id), Some(&pixels));
        assert_eq!(arena.get_by_id(id).unwrap().properties(), &props);
        assert_eq!(preview(&arena, page), plan);
        assert!(history.redo(&mut arena).unwrap());
        assert_eq!(text(&arena, id), expected);
        let mut file = SueFile::new();
        file.set_arena(&arena);
        let reopened = file.arena(&sue_model::registry()).unwrap();
        assert_eq!(text(&reopened, id), expected);
        assert!(preview(&reopened, page).changes.is_empty());
    }

    #[test]
    fn edited_words_pixels_and_locks_invalidate_the_review() {
        let mut folder = ClipLayer::folder("Folder");
        folder.children.push(title("Child", true, false));
        let (mut arena, page) = opened(vec![
            folder,
            title("Words", true, false),
            title("Pixels", true, false),
            title("Alpha", true, false),
            title("Locked", true, false),
            title("Safe", true, false),
        ]);
        let plan = preview(&arena, page);
        assert_eq!(plan.changes.len(), 6);
        let layers = doc::layers(&arena, page);
        let id = |name: &str| layers.iter().find(|l| l.name == name).unwrap().id;
        doc::set(id("Locked"), picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        doc::set(id("Folder"), picture::LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        doc::set(id("Alpha"), picture::ALPHA_LOCKED, true)
            .apply(&mut arena)
            .unwrap();
        doc::set(id("Words"), "text.content", "Replacement")
            .apply(&mut arena)
            .unwrap();
        doc::raster_mut(&mut arena, id("Pixels"))
            .unwrap()
            .bytes_mut()
            .unwrap()[3] ^= 255;
        assert!(restore(&arena, &plan).is_err());
        let mut now = preview(&arena, page);
        assert_eq!((now.protected, now.edited), (3, 2));
        assert_eq!(now.changes.len(), 1);
        assert_eq!(now.changes[0].layer, id("Safe"));
        now.changes[0].italic = true;
        assert!(restore(&arena, &now).is_err());
        assert!(!text(&arena, id("Safe")).style.bold);
    }

    #[test]
    fn mismatched_original_words_multiple_boxes_and_mixed_runs_are_skipped() {
        let mut changed = title("Other words", true, false);
        let Some(ClipContent::Text(saved)) = &mut changed.content else {
            unreachable!()
        };
        saved.runs[0].text = "Revised".into();
        let mut boxes = title("Boxes", true, false);
        boxes
            .columns
            .push(("TextLayerStringArray".into(), Value::Blob(vec![1])));
        let mut mixed = title("Mixed", true, false);
        let Some(ClipContent::Text(saved)) = &mixed.content else {
            unreachable!()
        };
        let mut source = saved.clone();
        source.runs[0].text = "Title".into();
        source.runs.push(ClipTextRun {
            text: "\r\nline two".into(),
            bold: true,
            ..source.runs[0].clone()
        });
        mixed.columns = native::text_columns(&source, None, 72.0, &mixed.columns, mixed.offset)
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect();
        let (arena, page) = opened(vec![changed, boxes, mixed]);
        assert!(preview(&arena, page).changes.is_empty());
    }

    #[test]
    #[ignore = "SUE_LETTERING_SAMPLE is a read-only .sue with the first imported comic page"]
    fn local_saved_comic_recovers_three_bold_layers() {
        let path = std::env::var_os("SUE_LETTERING_SAMPLE").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let file = SueFile::from_bytes(&bytes).unwrap();
        let mut arena = file.arena(&sue_model::registry()).unwrap();
        let page = arena
            .iter()
            .find(|(_, e)| picture::is_picture(e) && e.name() == "page0001")
            .unwrap()
            .1
            .id();
        let plan = preview(&arena, page);
        assert_eq!(plan.changes.len(), 3, "{plan:?}");
        assert!(plan.changes.iter().all(|c| c.bold && !c.italic));
        let mut history = UndoStack::new();
        let edit = restore(&arena, &plan).unwrap();
        history.apply(&mut arena, edit).unwrap();
        for change in &plan.changes {
            assert!(text(&arena, change.layer).style.bold);
        }
        assert!(history.undo(&mut arena).unwrap());
        assert_eq!(preview(&arena, page), plan);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

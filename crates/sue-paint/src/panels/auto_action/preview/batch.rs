//! Review a single layer name across the current story. A story shares a
//! history stack, so the whole chapter can be committed or undone together.
use super::{Plan, Target, make_edit, source_pixels};
use crate::{doc, story, studio::SuePaint};
use sue_core::{Arena, EntityId};
use sue_model::picture::{LayerKind, LayerStyle};

// Bound the sum of uncompressed source pixels before preparing undo patches.
// Only one page at a time has a full-size scratch buffer.
const LIMIT: usize = if cfg!(target_pointer_width = "32") {
    48
} else {
    160
};

#[derive(Clone, Debug)]
pub(super) struct Page {
    pub label: String,
    pub checked: bool,
    pub layer: Result<Target, String>,
    bytes: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Batch {
    pub enabled: bool,
    pub pages: Vec<Page>,
    pub showing: usize,
    pub name: String,
}

pub(super) fn writable(arena: &Arena, layer: EntityId) -> Result<(), String> {
    for id in std::iter::once(layer).chain(doc::folders_around(arena, layer)) {
        let entity = arena.get_by_id(id).map_err(|_| tr!("auto-preview-stale"))?;
        if sue_model::picture::is_locked(entity)
            || sue_model::picture::is_alpha_locked(entity)
            || !LayerStyle::of(entity).visible
        {
            return Err(tr!("auto-book-protected"));
        }
    }
    Ok(())
}

fn find(arena: &Arena, picture: EntityId, name: &str) -> Result<Target, String> {
    let mut named = doc::layers(arena, picture)
        .into_iter()
        .filter(|info| info.name == name);
    let info = named.next().ok_or_else(|| tr!("auto-book-absent"))?;
    if named.next().is_some() {
        return Err(tr!("auto-book-ambiguous"));
    }
    if info.kind != LayerKind::Raster
        || SuePaint::is_file_object(arena, info.id)
        || crate::vector::is_vector(arena, info.id)
        || crate::three::is_3d(arena, info.id)
        || !arena
            .get_by_id(info.id)
            .is_ok_and(|e| e.class() == sue_model::class::LAYER)
        || doc::linked::source(arena, info.id).is_some()
        || crate::anim::timeline(arena, picture).is_some()
    {
        return Err(tr!("auto-book-kind"));
    }
    writable(arena, info.id)?;
    Ok(Target {
        picture,
        layer: info.id,
        view: 0,
        revision: arena.revision(),
        layer_revision: info.revision,
        selection: None,
        offset: info.style.offset,
    })
}

impl Batch {
    pub fn open(arena: &Arena, source: &Target, name: &str) -> Option<Self> {
        if source.selection.is_some() || name.trim().is_empty() {
            return None;
        }
        let book = story::story_of(arena, source.picture)?;
        let ids = story::pages(arena, book);
        if ids.len() < 2 {
            return None;
        }
        let showing = ids.iter().position(|&p| p == source.picture)?;
        let pages: Vec<_> = ids
            .into_iter()
            .enumerate()
            .map(|(index, picture)| {
                let label = tr!(
                    "auto-book-page",
                    number = index + 1,
                    name = arena.get_by_id(picture).map_or("", |e| e.name())
                );
                let mut bytes = 0;
                let layer = find(arena, picture, name).and_then(|target| {
                    bytes = source_pixels(arena, target.layer)?.0.len();
                    Ok(target)
                });
                Page {
                    label,
                    checked: layer.is_ok(),
                    layer,
                    bytes,
                }
            })
            .collect();
        if pages[showing].layer.as_ref().ok()?.layer != source.layer {
            return None;
        }
        Some(Self {
            pages,
            showing,
            enabled: false,
            name: name.to_owned(),
        })
    }

    pub fn count(&self) -> usize {
        self.pages.iter().filter(|p| p.checked).count()
    }

    pub fn validate(&self) -> Result<(), String> {
        let mut size = 0usize;
        for page in self.pages.iter().filter(|p| p.checked) {
            if let Err(why) = &page.layer {
                return Err(why.clone());
            }
            size = size.saturating_add(page.bytes);
        }
        if size == 0 {
            return Err(tr!("auto-book-empty"));
        }
        if size > LIMIT * 1024 * 1024 {
            return Err(tr!("auto-book-size", limit = LIMIT));
        }
        Ok(())
    }

    pub fn prepare(
        &self,
        arena: &Arena,
        plan: &Plan,
        label: &str,
    ) -> Result<(doc::Edit, usize), String> {
        self.validate()?;
        let mut out = doc::Edit::new(label);
        let mut changed = 0;
        for page in self.pages.iter().filter(|p| p.checked) {
            let target = page.layer.as_ref().map_err(Clone::clone)?;
            if target.revision != arena.revision()
                || find(arena, target.picture, &self.name).as_ref() != Ok(target)
            {
                return Err(tr!("auto-preview-stale"));
            }
            if let Some((edit, _)) = make_edit(arena, target, plan, None, label)? {
                out = out.then(edit);
                changed += 1;
            }
        }
        Ok((out, changed))
    }
}

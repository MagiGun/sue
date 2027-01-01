//! Working with few colors: a color set made of a picture's colors, one
//! color changed for another in every layer, and the shades a pen steps
//! through.

use std::sync::Arc;

use sue_brush::pixel::shades::Shades;
use sue_core::txn::SetProperty;
use sue_core::{Arena, Color, EntityId, Value};
use sue_model::picture::LayerKind;
use sue_wm::AppletContext;

use crate::colorsets::{self, Swatch};
use crate::dialogs::filter::{Filtered, filtered};
use crate::doc;
use crate::filters::Filter;
use crate::pixel::palette::{Count, MOST};
use crate::studio::SuePaint;
use crate::studio::later::{pixels, takes_long};

impl SuePaint {
    /// Every raster layer of the picture, cels too, with its pixels; only
    /// those that may change when `unlocked`.
    pub(crate) fn every_raster(&self, arena: &Arena, unlocked: bool) -> Vec<Filtered> {
        let Some(picture) = self.picture() else {
            return Vec::new();
        };
        doc::layers(arena, picture)
            .into_iter()
            .filter(|info| info.kind == LayerKind::Raster && !doc::is_folder(arena, info.id))
            .filter(|info| !unlocked || !info.locked)
            .filter_map(|info| {
                Some(Filtered {
                    id: info.id,
                    held: doc::held(arena, info.id)?,
                    offset: info.style.offset,
                })
            })
            .collect()
    }

    /// Color Set from Layer, or from every layer of the picture: a new
    /// color set of the colors there, the best of them when they are more
    /// than a set is good for.
    pub(crate) fn color_set_from(&mut self, cx: &mut AppletContext<'_>, every: bool) {
        let arena = &cx.world.arena;
        let current = self.layer_info(arena);
        let mut layers = self.every_raster(arena, false);
        if !every {
            layers.retain(|layer| current.as_ref().is_some_and(|info| info.id == layer.id));
        }
        let name = if every {
            self.picture()
                .and_then(|id| Some(arena.get_by_id(id).ok()?.name().to_owned()))
        } else {
            current.map(|info| info.name)
        };
        let Some(name) = name.filter(|_| !layers.is_empty()) else {
            cx.fail(tr!("only-raster-layers-can-change"));
            return;
        };
        let size = |layer: &Filtered| pixels([layer.held.width(), layer.held.height()]);
        let long = takes_long(layers.iter().map(size).sum());
        let label = tr!("color-set-from-picture");
        self.later(cx, &label, long, move |_, stop| {
            let mut count = Count::default();
            for layer in layers.iter().take_while(|_| !stop()) {
                count.add(layer.held.bytes().unwrap_or_default());
            }
            let (found, colors) = (count.len(), count.best(MOST));
            let name = name.clone();
            Ok(Box::new(move |paint: &mut Self, cx| {
                if colors.is_empty() {
                    cx.fail(tr!("no-colors-there"));
                    return;
                }
                paint.color_sets.load(colorsets::folder(cx).as_deref());
                let count = colors.len();
                let cells = colors.into_iter().map(|rgb| Some(Swatch::of(rgb)));
                paint.color_sets.add_set(&name, cells.collect());
                paint.set_tab = 0;
                paint.project_colors.showing = false;
                paint.save_color_sets(cx);
                cx.notify(if found > count {
                    tr!(
                        "color-set-made-best",
                        name = name,
                        count = count,
                        found = found
                    )
                } else {
                    tr!("color-set-made", name = name, count = count)
                });
            }))
        });
    }

    /// Every pixel of exactly the color `from` becomes `to`, in every
    /// unlocked raster layer and cel of the picture, and so do the color
    /// fill layers of it: one step. With a selection only in it.
    pub(crate) fn replace_everywhere(
        &mut self,
        cx: &mut AppletContext<'_>,
        from: [u8; 3],
        to: [u8; 3],
    ) {
        let arena = &cx.world.arena;
        let layers = self.every_raster(arena, true);
        let selection = self.doc().and_then(|doc| doc.selection.clone());
        let fills: Vec<EntityId> = match (&selection, self.picture()) {
            (None, Some(picture)) => doc::layers(arena, picture)
                .into_iter()
                .filter(|info| !info.locked)
                .filter_map(|info| arena.get_by_id(info.id).ok())
                .filter(|entity| {
                    entity.class() == doc::FILL_LAYER
                        && doc::swatches::link(entity).is_none()
                        && doc::swatches::fill_color(arena, entity) == plain(from)
                })
                .map(sue_core::Entity::id)
                .collect(),
            _ => Vec::new(),
        };
        let size = |layer: &Filtered| pixels([layer.held.width(), layer.held.height()]);
        let long = takes_long(layers.iter().map(size).sum());
        let filter = Filter::ReplaceColor { from, to };
        let label = filter.label();
        self.later(cx, &label.clone(), long, move |_, stop| {
            let mut edits = Vec::new();
            for layer in layers.iter().take_while(|_| !stop()) {
                let after = filtered(&layer.held, filter, selection.as_ref(), layer.offset)
                    .ok_or_else(|| tr!("only-raster-layers-can-change"))?;
                edits.extend(doc::replaced(layer.id, &label, &layer.held, after));
            }
            edits.extend(fills.iter().map(|id| {
                let color = Value::from(plain(to));
                doc::Edit::new(&label).then(SetProperty::new(*id, doc::FILL_COLOR, color))
            }));
            let made = edits.into_iter().reduce(doc::Edit::then);
            Ok(Self::kept(made, label.clone()))
        });
    }

    /// The steps the Shade pen takes: to the lighter colors of the open
    /// color set, with the sub color to the darker ones. `None` when the
    /// set has none.
    pub(crate) fn shades(&self) -> Option<Arc<Shades>> {
        let cells = self.color_sets.cells().iter();
        let shades = Shades::of(
            cells.map(|cell| cell.as_ref().map(|swatch| swatch.rgb)),
            !self.sub_active,
        );
        (!shades.is_empty()).then(|| Arc::new(shades))
    }
}

fn plain([r, g, b]: [u8; 3]) -> Color {
    Color::srgb8(r, g, b)
}

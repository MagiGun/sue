//! Changes of the panels of a frame border layer, and of their lines.

use sue_core::{Arena, EntityId};
use sue_wm::AppletContext;

use super::{Edit, SuePaint};
use crate::doc;
use crate::manga::Panel;
use crate::manga::style::{self, Style};

/// For a mixed selection, only propagate the control the artist changed.
fn restyle(styles: &mut [Style], picked: &[usize], before: Style, after: Style) {
    for &index in picked {
        let Some(style) = styles.get_mut(index) else {
            continue;
        };
        if before.color != after.color {
            style.color = after.color;
        }
        if before.width != after.width {
            style.width = after.width;
        }
        if before.edge != after.edge {
            style.edge = after.edge;
        }
    }
}

/// The edit that gives frame border layer `layer` these panels, the line
/// of each as it is.
pub(super) fn reshaped(
    arena: &Arena,
    layer: EntityId,
    panels: &[Panel],
    label: &str,
) -> Result<Edit, String> {
    let source = arena.get_by_id(layer).map_err(|error| error.to_string())?;
    let styles = style::read(source, panels.len());
    doc::comic::set_frames(arena, layer, panels, &styles, label, None)
}

impl SuePaint {
    pub(crate) fn change_frame_style(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        picked: &[usize],
        before: Style,
        after: Style,
    ) {
        if before == after || picked.is_empty() || self.layer() != Some(layer) {
            return;
        }
        let arena = &cx.world.arena;
        let (Some(panels), Ok(source)) = (doc::comic::panels(arena, layer), arena.get_by_id(layer))
        else {
            return;
        };
        let mut styles = style::read(source, panels.len());
        restyle(&mut styles, picked, before, after);
        self.set_frames(cx, layer, panels, styles, &tr!("edit-frame"), None);
    }

    /// Gives frame border layer `layer` these panels and lines, as one
    /// step, and has the Object tool pick the panels `picked` then.
    pub(super) fn set_frames(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        panels: Vec<Panel>,
        styles: Vec<Style>,
        label: &str,
        picked: Option<Vec<usize>>,
    ) {
        let name = label.to_owned();
        self.comic_step(
            cx,
            label,
            move |arena| {
                let edit = doc::comic::set_frames(arena, layer, &panels, &styles, &name, None)?;
                Ok((edit, picked.clone().map(|picked| (layer, picked))))
            },
            |paint, _, picked| {
                if picked.is_some() {
                    paint.comic_picked = picked;
                }
            },
        );
    }

    /// Gives frame border layer `layer` these panels, as one step.
    pub(super) fn redraw_frames(
        &mut self,
        cx: &mut AppletContext<'_>,
        layer: EntityId,
        panels: Vec<Panel>,
        label: &str,
    ) {
        let name = label.to_owned();
        let work = move |arena: &Arena| Ok((reshaped(arena, layer, &panels, &name)?, ()));
        self.comic_step(cx, label, work, |_, _, ()| ());
    }
}

#[cfg(test)]
mod tests;

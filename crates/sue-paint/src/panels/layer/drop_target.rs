//! The destination of a layer drag and the mark that previews that move.

use super::{
    DropPlace, EntityId, LayerKind, Metrics, Rect, StrokeKind, SuePaint, Theme, Ui, doc, pos2,
};
use crate::anim;
use sue_core::Arena;
use sue_wm::ui::Radius;

/// Keep long names inside the window and leave the pointed edge visible.
pub(super) fn label_rect(
    screen: Rect,
    at: egui::Pos2,
    size: egui::Vec2,
    gap: f32,
    target: Option<Target>,
) -> Rect {
    let left = if at.x + gap + size.x <= screen.right() {
        at.x + gap
    } else {
        at.x - gap - size.x
    };
    let above = matches!(target, Some(Target::Place(_, DropPlace::Below)));
    let up = at.y - gap - size.y;
    let down = at.y + gap;
    let top = if (above && up >= screen.top()) || down + size.y > screen.bottom() {
        up
    } else {
        down
    };
    let x = left.clamp(screen.left(), (screen.right() - size.x).max(screen.left()));
    let y = top.clamp(screen.top(), (screen.bottom() - size.y).max(screen.top()));
    Rect::from_min_size(pos2(x, y), size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Target {
    Place(EntityId, DropPlace),
    Blocked,
}

impl Target {
    pub(super) fn placement(self) -> Option<(EntityId, DropPlace)> {
        match self {
            Self::Place(id, place) => Some((id, place)),
            Self::Blocked => None,
        }
    }

    /// Use the existing drag label, including when the last child lies
    /// below the scroll area and the actual insertion line is out of view.
    pub(super) fn caption(self, stack: &[doc::LayerInfo]) -> Option<String> {
        let Some((id, place)) = self.placement() else {
            return Some(tr!("layer-drop-blocked"));
        };
        let name = stack.iter().find(|item| item.id == id)?.name.as_str();
        Some(match place {
            DropPlace::Above => tr!("layer-drop-above", name = name),
            DropPlace::Below => tr!("layer-drop-below", name = name),
            DropPlace::Into => tr!("layer-drop-inside", name = name),
        })
    }
}

/// The hovered row. Parents still count in a filtered, unindented list.
pub(super) struct Row<'a> {
    pub info: &'a doc::LayerInfo,
    pub parents: &'a [EntityId],
    pub rect: Rect,
}

impl Row<'_> {
    /// Only the row under the pointer needs to check the moving selection.
    /// Use the same outermost roots as the edit, including a whole folder
    /// carried along by dragging a selected child.
    pub(super) fn target(
        &self,
        paint: &SuePaint,
        arena: &Arena,
        stack: &[doc::LayerInfo],
        dragged: EntityId,
        y: f32,
    ) -> Target {
        let (Some(picture), Some(active)) = (paint.picture(), paint.doc()) else {
            return Target::Blocked;
        };
        let selected = |id| active.layer == Some(id) || active.picked.contains(&id);
        if !active.picked.is_empty() && selected(dragged) {
            let picked: Vec<_> = stack
                .iter()
                .map(|item| item.id)
                .filter(|id| selected(*id))
                .collect();
            let moving = SuePaint::outermost(arena, &picked);
            self.resolve(arena, picture, stack, &moving, y)
        } else {
            self.resolve(arena, picture, stack, &[dragged], y)
        }
    }

    fn resolve(
        &self,
        arena: &Arena,
        picture: EntityId,
        stack: &[doc::LayerInfo],
        moving: &[EntityId],
        y: f32,
    ) -> Target {
        let id = self.info.id;
        if moving.is_empty()
            || moving
                .iter()
                .any(|root| *root == id || self.parents.contains(root))
            || stack
                .iter()
                .any(|item| item.kind == LayerKind::Paper && moving.contains(&item.id))
        {
            return Target::Blocked;
        }
        if self.info.kind == LayerKind::Paper {
            return Target::Place(id, DropPlace::Above);
        }
        let mut accepts_children = doc::is_folder(arena, id);
        let inside_track = self
            .parents
            .iter()
            .any(|parent| anim::is_animation_folder(arena, *parent));
        if (inside_track || anim::is_animation_folder(arena, id))
            && moving.iter().any(|root| {
                doc::is_folder(arena, *root)
                    && anim::contains_animation_folder(arena, picture, *root)
            })
        {
            if inside_track {
                // Even a sibling of this cel would land inside its track.
                return Target::Blocked;
            }
            // A track can be a sibling of the target track, never a cel.
            accepts_children = false;
        }
        Target::Place(id, zone(self.rect, y, accepts_children))
    }
}

/// The name is on the upper line, above the row center. Both lines
/// should offer an inside drop. Reserve the outside fifth on either
/// edge for a sibling, across the full row width.
fn zone(rect: Rect, y: f32, accepts_children: bool) -> DropPlace {
    if accepts_children {
        let edge = (rect.height() * 0.2).round();
        if y < rect.top() + edge {
            DropPlace::Above
        } else if y >= rect.bottom() - edge {
            DropPlace::Below
        } else {
            DropPlace::Into
        }
    } else if y < rect.center().y {
        DropPlace::Above
    } else {
        DropPlace::Below
    }
}

/// The placement mark is painted after the rows. A folder dropped below
/// an expanded folder lands after its children, at its sibling's indent.
pub(super) struct Mark {
    anchor: EntityId,
    place: DropPlace,
    row: Rect,
    depth: usize,
    end: f32,
}

impl Mark {
    pub(super) fn new(target: Target, row: Rect, depth: usize) -> Option<Self> {
        let (anchor, place) = target.placement()?;
        Some(Self {
            anchor,
            place,
            row,
            depth,
            end: row.bottom(),
        })
    }

    pub(super) fn include(&mut self, row: Rect, parents: &[EntityId]) {
        if self.place == DropPlace::Below && parents.contains(&self.anchor) {
            self.end = self.end.max(row.bottom());
        }
    }

    pub(super) fn paint(&self, ui: &Ui, between: f32, metrics: &Metrics, theme: &Theme) {
        let painter = ui.painter();
        let clip = ui.clip_rect();
        let mut stroke = theme.selected_stroke();
        stroke.width = stroke.width.max(2.);
        if sue_wm::ui::contrast(stroke.color, theme.panel) < 3.
            || sue_wm::ui::contrast(stroke.color, theme.fill_selected()) < 3.
        {
            stroke.color = theme.text;
        }
        let margin = stroke.width;
        let cap_radius = stroke.width + theme.border_width;
        if clip.height() <= margin * 2. || self.row.width() <= metrics.pad * 2. {
            return;
        }
        if self.place == DropPlace::Into {
            painter.rect_stroke(
                self.row.shrink(0.5),
                theme.radius(Radius::Xs),
                stroke,
                StrokeKind::Inside,
            );
            return;
        }

        let y = if self.place == DropPlace::Above {
            self.row.top() - between
        } else {
            self.end + between
        };
        let low = clip.bottom() - margin;
        let line = y.clamp(clip.top() + margin, low);
        let indent = 2. * (metrics.gap + metrics.cell) + self.depth as f32 * metrics.indent;
        let start = (self.row.left() + indent).min(self.row.center().x);
        let end = self.row.right() - metrics.pad;
        if self.end > self.row.bottom() {
            painter.vline(start, self.row.bottom().min(line)..=line, stroke);
            painter.circle_filled(pos2(start, self.row.bottom()), cap_radius, stroke.color);
            if self.end > clip.bottom() {
                // Show that the destination continues offscreen. A line
                // on the last visible cel would suggest a different move.
                let tip = pos2(start, low);
                for side in [-1., 1.] {
                    painter.line_segment(
                        [tip, pos2(start + side * metrics.pad, low - metrics.pad)],
                        stroke,
                    );
                }
                return;
            }
        }
        painter.hline(start..=end, line, stroke);
        painter.circle_filled(pos2(start, line), cap_radius, stroke.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::Doc;
    use DropPlace::{Above, Below, Into};
    use egui::vec2;
    use sue_core::ReversibleTransaction;

    fn row(top: f32) -> Rect {
        Rect::from_min_size(pos2(600., top), vec2(248., 40.))
    }

    #[test]
    fn edges_take_the_gap_and_folders_keep_a_full_middle_band() {
        let bounds = row(120.);
        for (y, place) in [
            (118., Above),
            (127.9, Above),
            (128., Into),
            (131., Into),
            (140., Into),
            (149., Into),
            (151.9, Into),
            (152., Below),
            (162., Below),
        ] {
            assert_eq!(zone(bounds, y, true), place, "{y}");
        }
        for (y, place) in [(118., Above), (139.9, Above), (140., Below), (162., Below)] {
            assert_eq!(zone(bounds, y, false), place, "{y}");
        }
    }

    #[test]
    fn below_an_open_folder_follows_its_children_and_below_a_closed_one_stops_at_its_row() {
        let neck = EntityId::new();
        let details = EntityId::new();
        let mut mark = Mark::new(Target::Place(neck, Below), row(100.), 1).unwrap();
        assert_eq!(mark.end, 140.);
        mark.include(row(142.), &[neck]);
        mark.include(row(184.), &[details, neck]);
        mark.include(row(226.), &[details]);
        assert_eq!(mark.end, 224.);
        assert_eq!(mark.depth, 1);
        assert!(Mark::new(Target::Blocked, row(100.), 1).is_none());
        for place in [Above, Into] {
            let mut mark = Mark::new(Target::Place(neck, place), row(100.), 1).unwrap();
            mark.include(row(142.), &[neck]);
            assert_eq!(mark.end, 140.);
        }
    }

    #[test]
    fn the_drag_label_stays_on_screen_and_clear_of_the_pointed_edge() {
        let screen = Rect::from_min_size(pos2(20., 24.), vec2(720., 600.));
        let size = vec2(190., 44.);
        let anchor = EntityId::new();
        let at = pos2(700., 250.);
        for place in [Above, Below, Into] {
            let target = Some(Target::Place(anchor, place));
            let label = label_rect(screen, at, size, 8., target);
            assert!(label.right() < at.x);
            if place == Below {
                assert!(label.bottom() < at.y);
            } else {
                assert!(label.top() > at.y);
            }
            for pos in [screen.left_top(), screen.right_bottom(), screen.center()] {
                let label = label_rect(screen, pos, size, 8., target);
                assert!(screen.contains_rect(label) && !label.contains(pos));
            }
        }
    }

    #[test]
    fn a_track_or_wrapped_track_moves_beside_a_track_but_never_into_one_of_its_cels() {
        let mut arena = Arena::new();
        let (mut create, picture) = doc::create(&doc::NewPicture {
            width: 4,
            height: 4,
            ..Default::default()
        })
        .unwrap();
        create.apply(&mut arena).unwrap();
        let (mut edit, hair, _) = anim::add_folder(&arena, picture, None);
        edit.apply(&mut arena).unwrap();
        let (mut edit, hair_cel) = anim::new_cel(&arena, picture, hair, 0).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, wrapper) = doc::new_folder(&arena, picture, Some(hair), true);
        edit.apply(&mut arena).unwrap();
        let (mut edit, neck, _) = anim::add_folder(&arena, picture, None);
        edit.apply(&mut arena).unwrap();
        let (mut edit, neck_cel) = anim::new_cel(&arena, picture, neck, 0).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, group) = doc::new_folder(&arena, picture, None, false);
        edit.apply(&mut arena).unwrap();
        let (mut edit, camera) = crate::camera::new_camera(&arena, picture, None);
        edit.apply(&mut arena).unwrap();
        doc::set(group, doc::OPEN, false).apply(&mut arena).unwrap();
        doc::set(neck, doc::OPEN, false).apply(&mut arena).unwrap();
        let stack = doc::layers(&arena, picture);
        let layer = |kind| stack.iter().find(|info| info.kind == kind).unwrap().id;
        let paint = layer(LayerKind::Raster);
        let paper = layer(LayerKind::Paper);
        let over = |app: &SuePaint, dragged, onto, y| {
            let parents = doc::folders_around(&arena, onto);
            let info = stack.iter().find(|info| info.id == onto).unwrap();
            Row {
                info,
                parents: &parents,
                rect: row(100.),
            }
            .target(app, &arena, &stack, dragged, y)
        };
        let mut app = SuePaint::default();
        app.docs.push(Doc::new(picture));
        for src in [hair, wrapper] {
            assert_eq!(over(&app, src, neck, 119.), Target::Place(neck, Above));
            assert_eq!(over(&app, src, neck, 120.), Target::Place(neck, Below));
            assert_eq!(over(&app, src, neck_cel, 101.), Target::Blocked);
            assert_eq!(over(&app, src, neck_cel, 139.), Target::Blocked);
        }
        // A cel or an ordinary layer dropped on the name of a track
        // becomes a drawing in it. Whole tracks use half-rows above.
        for y in [110., 112., 120., 130.] {
            assert_eq!(over(&app, hair_cel, neck, y), Target::Place(neck, Into));
            assert_eq!(over(&app, paint, neck, y), Target::Place(neck, Into));
        }
        for folder in [group, camera] {
            assert_eq!(
                over(&app, wrapper, folder, 120.),
                Target::Place(folder, Into)
            );
            assert_eq!(over(&app, hair, folder, 139.), Target::Place(folder, Below));
        }
        assert_eq!(over(&app, wrapper, hair_cel, 101.), Target::Blocked);
        assert_eq!(over(&app, paint, paper, 139.), Target::Place(paper, Above));
        assert_eq!(over(&app, paper, group, 120.), Target::Blocked);
        // A mixed selection is indivisible. Grabbing a selected drawing
        // carries the selected folder that owns it, even in search results.
        app.docs[0].layer = Some(hair_cel);
        app.docs[0].picked = vec![wrapper, hair, paint];
        assert_eq!(over(&app, hair_cel, neck, 125.), Target::Place(neck, Below));
        assert_eq!(over(&app, paint, neck_cel, 125.), Target::Blocked);
    }
}

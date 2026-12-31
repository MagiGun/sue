//! Compress only uninterrupted runs. A row stands for a genuine split,
//! the current step or a reachable tip. The graph never navigates the
//! undo stack to discover what an alternative contains.

use egui::{Color32, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2};
use sue_core::{NodeId, UndoStack};
use sue_wm::Theme;
use sue_wm::ui::{Density, ScrollView, Space, TextRole, Tip, focus_ring, tooltip};

use super::Tips;

/// Keep space for names, even after many nested forks. Beyond these
/// columns the line continues in the last one and the split's step is
/// still explicit. Each visible row paints its own incoming line, even
/// when the split above is outside the scroll window.
const LANES: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Line {
    #[default]
    None,
    Other,
    Applied,
    Redo,
}

#[derive(Clone, Copy)]
struct Route {
    first: NodeId,
    node: NodeId,
    column: usize,
    parent: Option<usize>,
    through: [Line; LANES],
}

struct Row {
    route: Route,
    incoming: Line,
    outgoing: Line,
    split: bool,
    /// Number of the tip, zero at steps that continue.
    number: usize,
}

/// Walk once, iteratively, following children in creation order. The
/// first child inherits its parent's branch. Assign numbers in order
/// of the first step of each branch, independent of drawing order.
fn outline<T>(history: &UndoStack<T>, path: &[NodeId]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut ends = Vec::new();
    let mut pending = vec![Route {
        first: history.first(),
        node: history.first(),
        column: 0,
        parent: None,
        through: [Line::None; LANES],
    }];
    let on_path = |node| {
        let depth = history.depth_of(node).unwrap_or_default();
        if path.get(depth) != Some(&node) {
            Line::Other
        } else if depth <= history.depth() {
            Line::Applied
        } else {
            Line::Redo
        }
    };
    while let Some(mut route) = pending.pop() {
        while route.node != history.cursor()
            && let [next] = history.children(route.node)
        {
            route.node = *next;
        }
        let children = history.children(route.node);
        let incoming = on_path(route.node);
        let mut outgoing = Line::None;
        if children.is_empty() {
            ends.push((route.first, rows.len()));
        }
        // Working backwards records the state of the line that will
        // continue past this child to its later siblings.
        for (i, &child) in children.iter().enumerate().rev() {
            let mut through = route.through;
            through[route.column] = outgoing;
            let next = Route {
                node: child,
                first: if i == 0 { route.first } else { child },
                parent: Some(route.column),
                column: (route.column + usize::from(children.len() > 1)).min(LANES - 1),
                through,
            };
            pending.push(next);
            let edge = on_path(child);
            if edge != Line::Other || outgoing == Line::None {
                outgoing = edge;
            }
        }
        rows.push(Row {
            route,
            incoming,
            outgoing,
            split: children.len() > 1,
            number: 0,
        });
    }
    ends.sort_unstable_by_key(|&(first, _)| first);
    for (i, (_, row)) in ends.into_iter().enumerate() {
        rows[row].number = i + 1;
    }
    rows
}

#[cfg(test)]
pub(super) fn numbered_tips<T>(history: &UndoStack<T>) -> Vec<NodeId> {
    let mut rows = outline(history, &super::route(history).0);
    rows.retain(|row| row.number != 0);
    rows.sort_unstable_by_key(|row| row.number);
    rows.into_iter().map(|row| row.route.node).collect()
}

struct Labels {
    title: String,
    detail: String,
    note: String,
    help: String,
}

impl Row {
    fn labels<T>(&self, history: &UndoStack<T>) -> Labels {
        let node = self.route.node;
        let depth = history.depth_of(node).unwrap_or_default();
        let children = history.children(node).len();
        let last = history.label(node).unwrap_or_default();
        let count = tr!("history-step-count", count = depth);
        let note = if node == history.cursor() {
            tr!("history-graph-current")
        } else if self.incoming == Line::Redo {
            tr!("history-graph-redo")
        } else if children > 1 {
            tr!("history-fork", count = children)
        } else {
            count
        };
        if self.number == 0 {
            let title = if node == history.first() {
                tr!("history-graph-start")
            } else {
                tr!("history-graph-step", number = depth)
            };
            let detail = if node == history.first() && self.split && node == history.cursor() {
                tr!("history-fork", count = children)
            } else if node == NodeId::ROOT {
                String::new()
            } else if node == history.first() {
                tr!("history-earlier")
            } else {
                last.to_owned()
            };
            let help = if children > 1 {
                tr!("history-graph-split", count = children)
            } else {
                tr!("history-back-hint")
            };
            return Labels {
                title,
                detail,
                note,
                help,
            };
        }
        let first = self.route.first;
        let start = history.label(first).unwrap_or_default();
        let detail = if first == history.first() || start == last {
            last.to_owned()
        } else {
            tr!("history-graph-route", first = start, last = last)
        };
        let from = history
            .depth_of(first)
            .unwrap_or_default()
            .saturating_sub(1);
        let help = if first == history.first() {
            tr!("history-original", last = last)
        } else if from == 0 {
            tr!("history-from-start", last = last)
        } else {
            tr!("history-after", step = from, last = last)
        };
        let restore = tr!("history-restore", last = last);
        Labels {
            title: tr!("history-branch", number = self.number),
            detail,
            note,
            help: format!("{help}\n{restore}"),
        }
    }
}

pub(super) fn show<T>(
    ui: &mut Ui,
    theme: &Theme,
    history: &UndoStack<T>,
    path: &[NodeId],
    opening: bool,
    tips: &mut Tips,
) -> Option<NodeId> {
    let rows = outline(history, path);
    let lanes = rows.iter().map(|row| row.route.column).max().unwrap_or(0);
    let height = (Density::of(ui).row() + theme.space(Space::P8)).max(
        theme.text_size(TextRole::Body)
            + theme.text_size(TextRole::Caption)
            + theme.space(Space::P8),
    );
    let room = ui.available_height();
    let mut go = None;
    ScrollView::vertical("sue-paint-branches")
        .min_scrolled_height(0.)
        .on(theme.panel)
        .show_rows(ui, theme, height, rows.len(), |ui, range| {
            if opening
                && rows.len() as f32 * height > room
                && let Some(index) = rows
                    .iter()
                    .position(|row| row.route.node == history.cursor())
            {
                let dy = (index as f32 - range.start as f32) * height;
                let target = Rect::from_min_size(
                    ui.next_widget_position() + Vec2::Y * dy,
                    vec2(ui.available_width(), height),
                );
                ui.scroll_to_rect(target, Some(egui::Align::Center));
            }
            for index in range {
                let row = &rows[index];
                let node = row.route.node;
                let rect = ui.allocate_space(vec2(ui.available_width(), height)).1;
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let id = ui.scope_id().with(("history-branch", node));
                let response = ui.interact(rect, id, Sense::click());
                let current = node == history.cursor();
                let words = row.labels(history);
                response.widget_info(|| {
                    WidgetInfo::selected(
                        Role::TreeItem,
                        ui.is_enabled(),
                        current,
                        format!("{}, {}, {}", words.title, words.detail, words.note),
                    )
                });
                let fill = if current {
                    theme.fill_selected()
                } else if response.is_pointer_button_down_on() {
                    theme.fill_pressed()
                } else if response.hovered() {
                    theme.fill_hover()
                } else {
                    theme.panel
                };
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::ZERO, fill);
                let soft = theme.text_muted_on(fill);
                let text = row.diagram(ui, rect, lanes, current, theme, [soft, fill]);
                let preview = if row.number > 0 && text.width() >= 178. {
                    tips.visible(ui, node)
                } else {
                    None
                };
                words.paint(ui, theme, text, current, soft, preview);
                focus_ring(ui, &response, 0., theme);
                if response.clicked() {
                    go = Some(node);
                }
                tooltip(response, &Tip::new(&words.title).help(&words.help), theme);
            }
        });
    go
}

impl Row {
    /// A bright solid line is applied. A broken one is where Redo will
    /// go. Hollow circles are other versions and diamonds are splits.
    fn diagram(
        &self,
        ui: &Ui,
        rect: Rect,
        lanes: usize,
        current: bool,
        theme: &Theme,
        [soft, fill]: [Color32; 2],
    ) -> Rect {
        let painter = ui.painter();
        let ink = theme.text;
        let icon = Density::of(ui).icon();
        let inset = theme.space(Space::P12);
        let dash = theme.space(Space::P4);
        let margin = inset + theme.space(Space::P8);
        let active = Stroke::new(Theme::STRONG_STROKE, ink);
        let step = ((rect.width() * 0.32 - margin) / lanes.max(1) as f32)
            .clamp(icon / 2. + theme.hairline().width, icon);
        let x = |column: usize| sue_wm::ui::snap_line(rect.left() + inset + column as f32 * step);
        let y = sue_wm::ui::snap_line(rect.center().y);
        let at = pos2(x(self.route.column), y);
        let draw = |a: Pos2, b: Pos2, line: Line| {
            if line == Line::None || a == b {
                return;
            }
            if line == Line::Redo {
                painter.extend(Shape::dashed_line(&[a, b], active, dash, dash));
            } else {
                let stroke = if line == Line::Applied {
                    active
                } else {
                    Stroke::new(theme.hairline().width, soft)
                };
                painter.line_segment([a, b], stroke);
            }
        };
        if let Some(parent) = self.route.parent {
            for column in 0..parent {
                draw(
                    pos2(x(column), rect.top()),
                    pos2(x(column), rect.bottom()),
                    self.route.through[column],
                );
            }
            let trunk = self.route.through[parent];
            let above = if matches!(trunk, Line::Applied | Line::Redo) {
                trunk
            } else {
                self.incoming
            };
            let bend = pos2(x(parent), y);
            draw(pos2(bend.x, rect.top()), bend, above);
            draw(bend, pos2(bend.x, rect.bottom()), trunk);
            draw(bend, at, self.incoming);
        }
        draw(at, pos2(at.x, rect.bottom()), self.outgoing);
        let color = if self.incoming == Line::Other {
            soft
        } else {
            ink
        };
        let inside = if current { ink } else { fill };
        let stroke = Stroke::new(
            if current {
                Theme::STRONG_STROKE
            } else {
                theme.icon_stroke(icon)
            },
            color,
        );
        let radius = icon / 4.;
        if self.split {
            let arm = radius + Theme::STRONG_STROKE;
            let x = Vec2::X * arm;
            let y = Vec2::Y * arm;
            painter.add(Shape::convex_polygon(
                vec![at - y, at + x, at + y, at - x],
                inside,
                stroke,
            ));
        } else {
            painter.circle(
                at,
                if current {
                    radius + stroke.width / 2.
                } else {
                    radius
                },
                inside,
                stroke,
            );
        }
        if current {
            painter.circle_filled(at, Theme::STRONG_STROKE, fill);
        }
        Rect::from_min_max(
            pos2((x(lanes) + inset).min(rect.right()), rect.top()),
            rect.max,
        )
    }
}

impl Labels {
    /// Place a short status opposite the title. The edit on the second
    /// line can use the entire width, including the space under the status.
    fn paint(
        &self,
        ui: &Ui,
        theme: &Theme,
        mut text: Rect,
        current: bool,
        soft: Color32,
        preview: Option<&egui::TextureHandle>,
    ) {
        let painter = ui.painter().with_clip_rect(text.intersect(ui.clip_rect()));
        let gap = theme.space(Space::P8);
        text.max.x -= gap;
        if let Some(texture) = preview {
            let height = theme.space(Space::P32);
            let width = height * 1.25;
            let slot = Rect::from_center_size(
                pos2(text.right() - width / 2., text.center().y),
                vec2(width, (text.height() - theme.space(Space::P4)).min(height)),
            );
            let size = texture.size_vec2();
            let scale = (slot.width() / size.x).min(slot.height() / size.y);
            let dest = Rect::from_center_size(slot.center(), size * scale);
            painter.image(
                texture.id(),
                dest,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                crate::panels::run_button::UNTINTED,
            );
            text.max.x = slot.left() - gap;
        }
        let line = |words: &str, role, color, width: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(
                words.to_owned(),
                theme.text_font(role),
                color,
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.));
            painter.layout_job(job)
        };
        let role = if current {
            TextRole::BodyStrong
        } else {
            TextRole::Body
        };
        let note = line(&self.note, TextRole::Caption, soft, text.width() * 0.46);
        let status = text.width() >= 116.;
        let room = if status {
            text.width() - note.size().x - gap
        } else {
            text.width()
        };
        let title = line(&self.title, role, theme.text, room);
        let detail = line(&self.detail, TextRole::Caption, soft, text.width());
        let below = if self.detail.is_empty() {
            0.
        } else {
            detail.size().y
        };
        let top = (text.center().y - (title.size().y + below) * 0.5).round();
        let lower = top + title.size().y;
        if status {
            let at = pos2(text.right() - note.size().x, lower - note.size().y);
            painter.galley(at, note, soft);
        }
        painter.galley(pos2(text.left(), top), title, theme.text);
        if below > 0. {
            painter.galley(pos2(text.left(), lower), detail, soft);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sue_core::txn::Batch;

    fn add(tree: &mut UndoStack<()>) -> NodeId {
        tree.record(Batch::new("Ink"))
    }

    fn graph(tree: &UndoStack<()>) -> Vec<Row> {
        outline(tree, &super::super::route(tree).0)
    }

    #[test]
    fn history_graph_keeps_nested_splits_and_numbers_tips_by_creation_order() {
        let mut tree = UndoStack::new();
        let shared = add(&mut tree);
        let original = add(&mut tree);
        tree.checkout(&mut (), NodeId::ROOT).unwrap();
        let other = add(&mut tree);
        tree.checkout(&mut (), shared).unwrap();
        let nested = add(&mut tree);
        let rows = graph(&tree);
        assert_eq!(
            rows.iter()
                .map(|row| (row.route.node, row.number))
                .collect::<Vec<_>>(),
            [
                (NodeId::ROOT, 0),
                (shared, 0),
                (original, 1),
                (nested, 3),
                (other, 2)
            ]
        );
        assert!(rows[0].split && rows[1].split);
        assert_eq!(rows[2].route.through[0], Line::Other);
        assert_eq!(rows[2].route.through[1], Line::Applied);
        assert_eq!(rows[2].incoming, Line::Other);
        assert_eq!(rows[3].incoming, Line::Applied);
        assert_eq!(rows[4].route.parent, Some(0));
        tree.undo(&mut ()).unwrap();
        tree.select_redo_branch(original).unwrap();
        let rows = graph(&tree);
        assert_eq!(rows[1].outgoing, Line::Redo);
        assert_eq!(rows[2].incoming, Line::Redo);
        assert_eq!(rows[3].incoming, Line::Other);
        assert_eq!(tree.cursor(), shared);
        tree.redo(&mut ()).unwrap();
        assert_eq!(tree.cursor(), original);
    }

    #[test]
    fn history_graph_keeps_the_cursor_inside_a_compressed_redo_run() {
        let mut tree = UndoStack::new();
        let split = add(&mut tree);
        let other = add(&mut tree);
        tree.undo(&mut ()).unwrap();
        add(&mut tree);
        let cursor = add(&mut tree);
        let mut end = cursor;
        for _ in 0..4_096 {
            end = add(&mut tree);
        }
        tree.checkout(&mut (), cursor).unwrap();
        let rows = graph(&tree);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].route.node, split);
        assert_eq!(rows[1].route.node, other);
        assert_eq!(rows[2].route.node, cursor);
        assert!(!rows[2].split);
        assert_eq!(rows[2].incoming, Line::Applied);
        assert_eq!(rows[2].outgoing, Line::Redo);
        assert_eq!(rows[3].route.column, rows[2].route.column);
        assert_eq!(rows[3].route.node, end);
        assert_eq!(rows[3].incoming, Line::Redo);
        tree.checkout(&mut (), end).unwrap();
        assert_eq!(tree.take_since(split).len(), 4_098);
        assert_eq!(numbered_tips(&tree), [other]);
    }

    #[test]
    fn history_graph_bounds_the_gutter_without_losing_nested_versions() {
        let mut tree = UndoStack::new();
        let mut tips = Vec::new();
        for _ in 0..80 {
            tips.push(add(&mut tree));
            tree.undo(&mut ()).unwrap();
            add(&mut tree);
        }
        tips.push(tree.cursor());
        let rows = graph(&tree);
        assert!(rows.iter().all(|row| row.route.column < LANES));
        assert_eq!(numbered_tips(&tree), tips);
    }
}

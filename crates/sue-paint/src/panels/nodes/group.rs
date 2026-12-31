//! Groups: boxes with a name around nodes that belong together. What lies
//! in a box goes along when its title is dragged, and its eye skips it.

use egui::StrokeKind;

use super::card::{GAP, PAD};
use super::*;

/// How small a box can be made.
const LEAST: [f32; 2] = [120.0, 72.0];
/// How large one is that was put down without a node.
const ROOM: [f32; 2] = [2.0 * WIDTH + 3.0 * PAD, 240.0];
/// How large the marks are at the corners of the picked one.
const MARK: f32 = 7.0;
/// How far from a corner it is held.
const GRIP: f32 = 14.0;
/// How much of a box covers the ground.
const FACE: f32 = 0.5;

/// The name of a group while it is typed.
#[derive(Clone, Debug)]
pub(super) struct Naming {
    pub(super) key: NodeKey,
    text: String,
    /// The field has the keyboard.
    open: bool,
}

impl NodesUi {
    /// The box of a group, with what the pointer does to it. `None` for a
    /// node.
    pub(super) fn frame(&self, nodes: &Nodes<'_>, key: NodeKey) -> Option<Rect> {
        let [wide, tall] = nodes.group_size(key)?;
        let size = vec2(wide, tall * self.tall());
        let mut rect = Rect::from_min_size(self.place(nodes, key), size);
        if let Some(Hold::Corner(held, [right, bottom], by)) = self.hold
            && held == key
        {
            match right {
                true => rect.max.x = (rect.max.x + by.x).max(rect.min.x + LEAST[0]),
                false => rect.min.x = (rect.min.x + by.x).min(rect.max.x - LEAST[0]),
            }
            match bottom {
                true => rect.max.y = (rect.max.y + by.y).max(rect.min.y + LEAST[1]),
                false => rect.min.y = (rect.min.y + by.y).min(rect.max.y - LEAST[1]),
            }
        }
        Some(rect)
    }

    /// The groups, those around others first.
    pub(super) fn groups(&self, nodes: &Nodes<'_>) -> Vec<(NodeKey, Rect)> {
        let all = nodes.graph().nodes().map(|(key, _)| key);
        let mut all: Vec<_> = all
            .filter_map(|key| Some((key, self.frame(nodes, key)?)))
            .collect();
        all.sort_by(|(_, a), (_, b)| b.area().total_cmp(&a.area()));
        all
    }

    /// What lies in a group: the nodes with their middle in it, and the
    /// groups that are in it whole.
    pub(super) fn inside(&self, nodes: &Nodes<'_>, group: NodeKey) -> Vec<NodeKey> {
        let Some(frame) = self.frame(nodes, group) else {
            return Vec::new();
        };
        let lies = |key: NodeKey| match self.frame(nodes, key) {
            Some(other) => frame != other && frame.contains_rect(other),
            None => frame.contains(self.rect(nodes, key).center()),
        };
        let all = nodes.graph().nodes().map(|(key, _)| key);
        all.filter(|key| *key != group && lies(*key)).collect()
    }

    /// What keeps the groups around their nodes when `moved` of them go
    /// `by` to the right: a group of which all go goes along, one of which
    /// some go becomes wider.
    pub(super) fn follow(&self, nodes: &Nodes<'_>, moved: &[NodeKey], by: f32) -> Vec<GraphOp> {
        let mut ops = Vec::new();
        for (group, _) in self.groups(nodes) {
            let Some(size) = nodes.group_size(group) else {
                continue;
            };
            let [x, y] = nodes
                .graph()
                .node(group)
                .map_or([0.0; 2], |node| node.position);
            let mut own = self.inside(nodes, group);
            own.retain(|key| !nodes.is_group(*key));
            let going = own.iter().filter(|key| moved.contains(key)).count();
            if going == 0 {
                continue;
            }
            match going == own.len() {
                true => ops.push(GraphOp::Move(group, [x + by, y])),
                false => ops.extend(Nodes::group_at(group, [x, y], [size[0] + by, size[1]])),
            }
        }
        ops
    }

    /// Adds a group around the picked node, else at `at` or in the middle
    /// of what is `shown`, and has its name typed.
    pub(super) fn add_group(
        &mut self,
        world: &GraphWorld<'_>,
        at: Option<Pos2>,
        shown: Rect,
        row: f32,
    ) -> Ask {
        let nodes = world.truth;
        let around = match self.picked {
            Some(Picked::Node(key)) if at.is_none() => Some(self.rect(nodes, key)),
            _ => None,
        };
        let rect = match around {
            Some(rect) => {
                let mut rect = rect.expand(2.0 * PAD);
                rect.min.y -= row + GAP;
                rect
            }
            None => {
                let room = Vec2::from(ROOM);
                let min = at.unwrap_or_else(|| shown.center() - room / 2.0);
                Rect::from_min_size(min, room)
            }
        };
        let size = [rect.width(), rect.height() / self.tall()];
        let (edit, key) = nodes.add_group(self.kept(rect.min), size);
        self.picked = Some(Picked::Node(key));
        // Fingers would have the keyboard come up over the graph.
        self.naming = (!self.touch).then(|| Naming {
            key,
            text: tr!("node-group"),
            open: false,
        });
        Ask::Keep(edit)
    }

    /// The field with the name of a group. Enter keeps it, Escape does
    /// not.
    fn name_field(
        &mut self,
        scene: &mut Ui,
        at: Rect,
        world: &GraphWorld<'_>,
        asks: &mut Vec<Ask>,
    ) {
        let Some(mut naming) = self.naming.take() else {
            return;
        };
        let field = wm_ui::text_field(("node-group-name", naming.key), &mut naming.text)
            .label(&tr!("node-group-name"))
            .show_at(scene, at, world.theme);
        // It takes the keyboard once, when the click that opened it is
        // over, with all of the name selected.
        let clicking =
            scene.input(|input| input.pointer.any_down() || input.pointer.any_released());
        if !clicking && !naming.open {
            naming.open = true;
            field.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(scene.ctx(), field.id) {
                let all = egui::text::CCursorRange::select_all_str(&naming.text);
                state.cursor.set_char_range(Some(all));
                state.store(scene.ctx(), field.id);
            }
        }
        if !field.lost_focus() {
            self.naming = Some(naming);
            return;
        }
        if !scene.input(|input| input.key_pressed(egui::Key::Escape)) {
            let renamed = world.truth.rename_group(naming.key, &naming.text);
            asks.extend(renamed.map(Ask::Keep));
        }
    }
}

/// Draws a group and answers its title, its eye and its corners. Returns
/// how far the graph was dragged with it.
pub(super) fn show(
    scene: &mut Ui,
    key: NodeKey,
    reach: f32,
    own: &mut NodesUi,
    world: &GraphWorld<'_>,
    asks: &mut Vec<Ask>,
) -> Vec2 {
    let (seen, theme) = (world.seen, world.theme);
    let Some(rect) = own.frame(seen, key) else {
        return Vec2::ZERO;
    };
    let density = Density::of(scene);
    let picked = own.picked == Some(Picked::Node(key));
    let edge = match picked {
        true => theme.selected_stroke(),
        // Like the wires, as it lies on the ground.
        false => Stroke::new(theme.hairline().width, theme.border_strong_on(theme.void)),
    };
    let corner = theme.corner(wm_ui::Radius::Md);
    let face = theme.panel.gamma_multiply(FACE);
    let painter = scene.painter();
    painter.rect(rect, corner, face, edge, StrokeKind::Inside);

    let head = rect.with_max_y(rect.top() + 2.0 * GAP + density.control_height());
    let name = seen.name(key);
    let id = scene.scope_id().with(("node", key));
    let body = scene.interact(head, id, Sense::click_and_drag());
    body.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, picked, name.as_str())
    });
    let pan = own.carry(scene, &body, key, &name, world, asks);
    if body.double_clicked() {
        own.naming = Some(Naming {
            key,
            text: name.clone(),
            open: false,
        });
    }

    let mut line = head.shrink2(vec2(PAD, GAP));
    let mut within = own.inside(seen, key);
    within.retain(|key| seen.can_skip(*key));
    if !within.is_empty() {
        let skipped = within.iter().all(|key| seen.skipped(*key));
        line = eye(scene, line, &within, skipped, (key, &name), world, asks);
    }
    if own.naming.as_ref().is_some_and(|naming| naming.key == key) {
        own.name_field(scene, line, world, asks);
    } else {
        let font = theme.text_font(TextRole::Body);
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, theme.text);
        job.wrap = egui::text::TextWrapping::truncate_at_width(line.width().max(1.0));
        let galley = scene.painter().layout_job(job);
        let at = Align2::LEFT_CENTER.anchor_size(line.left_center(), galley.size());
        scene.painter().galley(at.min, galley, theme.text);
    }

    for (at, sides) in [
        (rect.left_top(), [false, false]),
        (rect.right_top(), [true, false]),
        (rect.left_bottom(), [false, true]),
        (rect.right_bottom(), [true, true]),
    ] {
        let hit = Rect::from_center_size(at, Vec2::ZERO).expand(reach.min(GRIP));
        let id = scene.scope_id().with(("node-corner", key, sides));
        let grip = scene.interact(hit, id, Sense::drag());
        if grip.hovered() || grip.dragged() {
            scene.ctx().set_cursor_icon(match sides[0] == sides[1] {
                true => CursorIcon::ResizeNwSe,
                false => CursorIcon::ResizeNeSw,
            });
        }
        if picked || grip.hovered() || grip.dragged() {
            let mark = Rect::from_center_size(at, Vec2::splat(MARK));
            let edge = theme.selected_stroke();
            let none = egui::CornerRadius::ZERO;
            (scene.painter()).rect(mark, none, theme.panel, edge, StrokeKind::Middle);
        }
        if grip.dragged_by(PointerButton::Primary)
            && let Some(by) = grip.total_drag_delta()
        {
            own.picked = Some(Picked::Node(key));
            own.hold = Some(Hold::Corner(key, sides, by.round()));
        }
        if grip.drag_stopped()
            && let Some(Hold::Corner(held, _, by)) = own.hold
            && held == key
        {
            let now = own.frame(seen, key).unwrap_or(rect);
            own.hold = None;
            if by != Vec2::ZERO {
                let size = [now.width(), now.height() / own.tall()];
                let ops = Nodes::group_at(key, own.kept(now.min), size);
                let label = tr!("node-resize", name = name.as_str());
                asks.push(Ask::Keep(world.truth.change(label, ops)));
            }
        }
    }
    pan
}

/// The eye at the end of a title `line`: `keys` do their work or are
/// skipped. Returns the line without it.
pub(super) fn eye(
    scene: &mut Ui,
    line: Rect,
    keys: &[NodeKey],
    skipped: bool,
    (key, name): (NodeKey, &str),
    world: &GraphWorld<'_>,
    asks: &mut Vec<Ask>,
) -> Rect {
    let side = Density::of(scene).icon_button();
    let (rest, place) = line.split_left_right_at_x(line.right() - side);
    let place = Align2::CENTER_CENTER.anchor_size(place.center(), Vec2::splat(side));
    let (icon, hint) = match skipped {
        true => (Icon::EyeOff, tr!("node-use", name = name)),
        false => (Icon::Eye, tr!("node-skip", name = name)),
    };
    if wm_ui::icon_button(("node-skip", key), icon, &hint)
        .show_at(scene, place, world.theme)
        .clicked()
    {
        asks.push(Ask::Keep(world.truth.skip(keys, !skipped, name)));
    }
    rest
}

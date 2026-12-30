//! One node: its title, its sockets and its own controls.

use egui::StrokeKind;
use sue_model::BlendMode;

use super::*;
use crate::nodes::Knob;

/// The room around what is in a node, and between its rows.
pub(super) const PAD: f32 = 8.0;
pub(super) const GAP: f32 = 4.0;
/// A gradient has its sets beside it.
const WIDE: f32 = 560.0;
/// The part of a row its name takes.
const NAMED: f32 = 78.0;

/// What a Merge calls its inputs.
fn input_name(input: &str) -> String {
    match input {
        "top" => tr!("node-top"),
        "bottom" => tr!("node-bottom"),
        _ => tr!("mask"),
    }
}

/// How a value is shown.
struct Shown {
    name: String,
    unit: &'static str,
    decimals: usize,
    /// The least of a bar that goes by proportion.
    log: Option<f64>,
}

fn shown(kind: Kind, knob: &Knob) -> Shown {
    let make = |name, unit, decimals, log| Shown {
        name,
        unit,
        decimals,
        log,
    };
    match (kind, knob.name) {
        (_, "opacity") => make(tr!("opacity"), "%", 0, None),
        (_, "radius") => make(tr!("radius"), "px", 1, None),
        (_, "strength") => make(tr!("strength"), "%", 0, None),
        (_, "threshold") => make(tr!("threshold"), "%", 0, None),
        (_, "x") => make("X".to_owned(), "px", 1, None),
        (_, "y") => make("Y".to_owned(), "px", 1, None),
        (_, "scale") => make(tr!("scale"), "%", 1, Some(1.0)),
        (_, "turn") => make(tr!("angle"), "\u{b0}", 1, None),
        (_, "near") => make(tr!("node-near"), "", 2, None),
        (_, "far") => make(tr!("node-far"), "", 2, None),
        (_, name) => make(name.to_owned(), "", 1, None),
    }
}

/// The form of a correction keeps which channel or range it shows, which
/// is no part of the correction.
fn same_correction(a: &Filter, b: &Filter) -> bool {
    a.to_text() == b.to_text()
}

struct Rows<'a, 'b> {
    ui: &'a mut Ui,
    own: &'a mut NodesUi,
    world: &'a GraphWorld<'b>,
    asks: &'a mut Vec<Ask>,
    key: NodeKey,
}

impl Rows<'_, '_> {
    /// Room for a row, and its name at the left of it.
    fn named(&mut self, name: &str) -> Rect {
        let theme = self.world.theme;
        let row = self.line();
        let (left, right) = row.split_left_right_at_x(row.left() + NAMED);
        self.text(
            left.with_max_x(left.right() - GAP),
            name,
            theme.text_muted(),
        );
        right
    }

    fn line(&mut self) -> Rect {
        let height = Density::of(self.ui).control_height();
        let width = self.ui.available_width();
        self.ui.allocate_space(vec2(width, height)).1
    }

    fn text(&self, rect: Rect, text: &str, ink: egui::Color32) {
        let font = self.world.theme.text_font(TextRole::Body);
        let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width().max(1.0));
        let galley = self.ui.painter().layout_job(job);
        let at = Align2::LEFT_CENTER.anchor_size(rect.left_center(), galley.size());
        self.ui.painter().galley(at.min, galley, ink);
    }

    /// The new choice out of a list.
    fn choose(&mut self, salt: &str, name: &str, now: usize, options: &[String]) -> Option<usize> {
        let theme = self.world.theme;
        let mut chosen = now;
        let rect = self.line();
        wm_ui::input::dropdown_wheel_on_focus(self.ui, |ui| {
            let response = wm_ui::dropdown((salt, self.key), &mut chosen, options)
                .label(name)
                .show_at(ui, rect, theme);
            wm_ui::tooltip(response, &Tip::new(name), theme);
        });
        (chosen != now).then_some(chosen)
    }

    fn knob(&mut self, kind: Kind, knob: Knob) {
        let theme = self.world.theme;
        let look = shown(kind, &knob);
        let now = self.world.seen.value(self.key, &knob, self.world.time);
        let mut value = now;
        let salt = (knob.name, self.key);
        match knob.name {
            // As far as one likes: a number, and for the angle a dial.
            "x" | "y" | "turn" => {
                let mut rect = self.named(&look.name);
                if knob.name == "turn" {
                    let side = wm_ui::dial_side(Density::of(self.ui));
                    // The dial is taller than a row.
                    self.ui
                        .allocate_space(Vec2::DOWN * (side - rect.height() - GAP));
                    let dial = Rect::from_min_size(rect.min, Vec2::splat(side));
                    wm_ui::angle_dial(("node-dial", self.key), &mut value)
                        .label(&look.name)
                        .range(knob.low..=knob.high)
                        .decimals(1)
                        .wheel(false)
                        .default_value(knob.initial)
                        .show_at(self.ui, dial, theme);
                    rect.min.x = dial.right() + PAD;
                }
                let response = wm_ui::number_field(salt, &mut value)
                    .label(&look.name)
                    .range(knob.low..=knob.high)
                    .decimals(look.decimals)
                    .step(1.0)
                    .suffix(look.unit)
                    .default_value(knob.initial)
                    .show_at(self.ui, rect, theme);
                wm_ui::tooltip(response, &Tip::new(&look.name), theme);
            }
            _ => {
                let rect = self.line();
                let mut slider = wm_ui::slider(salt, &mut value, knob.low..=knob.high)
                    .label(&look.name)
                    .label_width(NAMED)
                    .decimals(look.decimals)
                    .suffix(look.unit)
                    .default_value(knob.initial);
                if look.log.is_some() {
                    slider = slider.logarithmic();
                }
                let response = slider.show_at(self.ui, rect, theme);
                wm_ui::tooltip(response, &Tip::new(&look.name), theme);
            }
        }
        if value != now {
            let change = Change::Value(knob, value);
            let key = self.key;
            self.own.held = Some(Held { key, change });
        }
    }

    fn layer(&mut self) {
        let (arena, picture) = (self.world.arena, self.world.picture);
        let mut layers = doc::layers(arena, picture);
        layers.reverse();
        let mut names: Vec<String> = (layers.iter())
            .map(|layer| {
                let deep = doc::folders_around(arena, layer.id).len();
                format!("{}{}", "    ".repeat(deep), layer.name)
            })
            .collect();
        let now = self.world.seen.layer(self.key);
        let now = layers.iter().position(|layer| Some(layer.id) == now);
        if now.is_none() {
            names.push(self.missing());
        }
        let name = Kind::Layer.label();
        let picked = self.choose("node-layer", &name, now.unwrap_or(layers.len()), &names);
        if let Some(layer) = picked.and_then(|at| layers.get(at)) {
            let edit = self.world.truth.set_layer(self.key, layer.id);
            self.asks.push(Ask::Keep(edit));
        }
    }

    /// The name of the file. A click on it chooses another one.
    fn file(&mut self) {
        let name = self.world.seen.name(self.key);
        let label = Kind::Picture.label();
        let salt = ("node-file", self.key);
        let width = self.ui.available_width();
        let theme = self.world.theme;
        if wm_ui::picker_box(self.ui, salt, &name, &label, false, width, theme).clicked() {
            self.own.picked = Some(Picked::Node(self.key));
            self.asks.push(Ask::File(ForFile::Node(self.key)));
        }
    }

    /// What a list shows for something that is gone.
    fn missing(&self) -> String {
        let problem = self.world.seen.problem(self.key);
        problem.map(|problem| problem.text()).unwrap_or_default()
    }

    fn camera(&mut self) {
        let all = cameras(self.world.arena, self.world.picture);
        let now = self.world.seen.camera(self.key);
        let now = all.iter().position(|camera| Some(camera.id) == now);
        if all.len() > 1 || now.is_none() {
            let mut names: Vec<String> = all.iter().map(|camera| camera.name.clone()).collect();
            if now.is_none() {
                names.push(self.missing());
            }
            let now = now.unwrap_or(all.len());
            let picked = self.choose("node-camera", &tr!("node-camera"), now, &names);
            if let Some(camera) = picked.and_then(|at| all.get(at)) {
                let edit = self.world.truth.set_camera(self.key, camera.id);
                self.asks.push(Ask::Keep(edit));
            }
        }
        let names = Pass::ALL.map(Pass::label);
        let now = self.world.seen.pass(self.key);
        let now = Pass::ALL.iter().position(|pass| *pass == now).unwrap_or(0);
        if let Some(at) = self.choose("node-pass", &Kind::World.label(), now, &names) {
            let edit = self.world.truth.set_pass(self.key, Pass::ALL[at]);
            self.asks.push(Ask::Keep(edit));
        }
    }

    fn merge(&mut self) {
        for input in Kind::Merge.inputs() {
            let row = self.line();
            self.text(row, &input_name(input), self.world.theme.text);
        }
        let names: Vec<String> = BlendMode::ALL
            .iter()
            .map(|mode| sue_lang::translate("model", mode.label()))
            .collect();
        let now = self.world.seen.blend(self.key);
        let now = BlendMode::ALL.iter().position(|mode| *mode == now);
        let name = tr!("blending-mode");
        if let Some(at) = self.choose("node-blend", &name, now.unwrap_or(0), &names) {
            let edit = self.world.truth.set_blend(self.key, BlendMode::ALL[at]);
            self.asks.push(Ask::Keep(edit));
        }
    }

    fn mask(&mut self) {
        let theme = self.world.theme;
        let alpha = self.world.seen.by_alpha(self.key);
        let ways = [tr!("node-pass-depth"), tr!("node-by-alpha")];
        let rect = self.line();
        let answer = wm_ui::segmented(("node-by", self.key), &ways, Some(usize::from(alpha)))
            .full_width()
            .show_at(self.ui, rect, theme);
        if let Some(at) = answer.picked
            && (at == 1) != alpha
        {
            let edit = self.world.truth.set_by_alpha(self.key, at == 1);
            self.asks.push(Ask::Keep(edit));
        }
        if !alpha {
            for knob in Kind::Mask.knobs() {
                self.knob(Kind::Mask, *knob);
            }
        }
        let inverted = self.world.seen.inverted(self.key);
        let salt = ("node-invert", self.key);
        if wm_ui::checkbox(salt, &tr!("node-invert"), inverted)
            .show(self.ui, theme)
            .clicked()
        {
            let edit = self.world.truth.set_inverted(self.key, !inverted);
            self.asks.push(Ask::Keep(edit));
        }
    }

    fn problem(&mut self) {
        let Some(problem) = self.world.seen.problem(self.key) else {
            return;
        };
        let theme = self.world.theme;
        let font = theme.text_font(TextRole::Caption);
        let side = theme.line_height(TextRole::Caption);
        let width = self.ui.available_width();
        let ink = theme.text;
        let galley = (self.ui.painter()).layout(problem.text(), font, ink, width - side - GAP);
        let height = galley.size().y.max(side);
        let (_, rect) = self.ui.allocate_space(vec2(width, height));
        let sign = Rect::from_min_size(rect.min, Vec2::splat(side));
        sue_wm::icons::paint(self.ui.painter(), sign, Icon::Warning, ink);
        let at = pos2(sign.right() + GAP, rect.top());
        self.ui.painter().galley(at, galley, ink);
    }
}

impl SuePaint {
    /// Draws a node and what is in it. Returns how far a drag with the
    /// middle button moves the whole graph.
    #[expect(clippy::too_many_arguments, reason = "one node of the window")]
    pub(super) fn node_card(
        &mut self,
        scene: &mut Ui,
        key: NodeKey,
        reach: f32,
        own: &mut NodesUi,
        world: &GraphWorld<'_>,
        cx: &AppletContext<'_>,
        asks: &mut Vec<Ask>,
    ) -> Vec2 {
        let (seen, theme) = (world.seen, world.theme);
        let Some(node) = seen.graph().node(key) else {
            return Vec2::ZERO;
        };
        let kind = Kind::of(node);
        let filter = (kind == Some(Kind::Color)).then(|| seen.filter(key, world.time));
        let width = filter.as_ref().map_or(WIDTH, width_of);
        let row = Density::of(scene).control_height();
        let name = match kind {
            Some(kind) => kind.label(),
            // A newer Sue made it.
            None => node.node_type.clone(),
        };

        // The node itself: a drag moves it, a click picks it.
        let place = own
            .rect(seen, key)
            .with_max_x(own.place(seen, key).x + width);
        let ground = scene.painter().add(Shape::Noop);
        let id = scene.scope_id().with(("node", key));
        let body = scene.interact(place, id, Sense::click_and_drag());
        let picked = own.picked == Some(Picked::Node(key));
        body.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, picked, name.as_str())
        });
        let mut pan = Vec2::ZERO;
        if body.clicked() || body.drag_started_by(PointerButton::Primary) {
            own.picked = Some(Picked::Node(key));
            if let Some(pane) = own.pane {
                scene.memory_mut(|memory| memory.request_focus(pane));
            }
        }
        if body.dragged_by(PointerButton::Primary) {
            if body.drag_started() {
                own.hold = Some(Hold::Node(key, Vec2::ZERO));
            }
            if let (Some(Hold::Node(held, by)), Some(moved)) =
                (&mut own.hold, body.total_drag_delta())
                && *held == key
            {
                *by = moved.round();
            }
            scene.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if body.dragged_by(PointerButton::Middle) {
            pan = body.drag_delta();
            scene.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
        if body.drag_stopped()
            && let Some(Hold::Node(held, by)) = own.hold
            && held == key
        {
            own.hold = None;
            if by != Vec2::ZERO {
                let label = tr!("node-move", name = name.as_str());
                let to = own.kept(own.laid(node.position) + by);
                let to = GraphOp::Move(key, to);
                asks.push(Ask::Keep(world.truth.change(label, vec![to])));
            }
        }

        let across = width - PAD * 2.0;
        let inner = Rect::from_min_size(
            place.min + Vec2::splat(PAD),
            vec2(across, f32::from(u16::MAX)),
        );
        let mut ui = scene.new_child(
            UiBuilder::new()
                .id_salt(("node-rows", key))
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        let mut rows = Rows {
            ui: &mut ui,
            own,
            world,
            asks,
            key,
        };
        let mut title = rows.line();
        if let Some(time) = world.time.filter(|_| seen.can_key(key)) {
            let keyed = seen.keys(key).contains(&time);
            let side = Density::of(rows.ui).icon_button();
            let (left, button) = title.split_left_right_at_x(title.right() - side);
            title = left;
            let button = Align2::CENTER_CENTER.anchor_size(button.center(), Vec2::splat(side));
            let hint = match keyed {
                true => tr!("delete-keyframe"),
                false => tr!("add-keyframe"),
            };
            let add = crate::panels::timeline::icon("keyframe-add");
            if wm_ui::icon_button(("node-key", key), add, &hint)
                .selected(keyed)
                .show_at(rows.ui, button, theme)
                .clicked()
            {
                let edit = match keyed {
                    true => world.truth.unkey(key, time),
                    false => Some(world.truth.key_here(key, time, world.ease)),
                };
                rows.asks.extend(edit.map(Ask::Keep));
            }
        }
        rows.text(title, &name, theme.text);
        match kind {
            Some(Kind::Layer) => rows.layer(),
            Some(Kind::World) => rows.camera(),
            Some(Kind::Picture) => rows.file(),
            Some(Kind::Merge) => rows.merge(),
            Some(Kind::Mask) => rows.mask(),
            _ => {}
        }
        if let Some(stored) = filter {
            self.node_correction(&mut rows, stored, cx);
        }
        if let Some(kind) = kind.filter(|kind| *kind != Kind::Mask) {
            for knob in kind.knobs() {
                rows.knob(kind, *knob);
            }
        }
        rows.problem();
        let bottom = ui.min_rect().bottom() + PAD;
        let rect = Rect::from_min_max(place.min, pos2(place.right(), bottom));
        own.sizes.insert(key, rect.size());
        let edge = match own.picked == Some(Picked::Node(key)) {
            true => theme.selected_stroke(),
            false => theme.hairline(),
        };
        let corner = theme.corner(wm_ui::Radius::Md);
        let face =
            egui::epaint::RectShape::new(rect, corner, theme.panel, edge, StrokeKind::Inside);
        scene.painter().set(ground, face);

        if let Some(kind) = kind {
            let inputs = (0..kind.inputs().len()).map(Some);
            let output = (kind != Kind::Output).then_some(None);
            for input in inputs.chain(output) {
                let socket = Socket {
                    key,
                    kind,
                    input,
                    at: socket(rect, kind, input, row),
                    name: &name,
                };
                socket.show(scene, reach.min((row + GAP) / 2.0), own, world);
            }
        }
        pan
    }

    /// Which correction a Color node makes, and its settings.
    fn node_correction(&mut self, rows: &mut Rows<'_, '_>, stored: Filter, cx: &AppletContext<'_>) {
        let (world, key) = (rows.world, rows.key);
        let kinds = crate::commands::layer::corrections(self.main, self.sub);
        let names = kinds.map(|kind| kind.label());
        let of = |filter: &Filter| std::mem::discriminant(&filter.upgraded());
        let now = kinds.iter().position(|kind| of(kind) == of(&stored));
        let picked = rows.choose(
            "node-correction",
            &tr!("correction"),
            now.unwrap_or(0),
            &names,
        );
        if let Some(at) = picked {
            let filter = kinds[at].upgraded();
            let mut edit = world.truth.set_filter(key, &filter, world.time, world.ease);
            // A wider form pushes what follows to the right.
            let links = world.truth.graph().links();
            let next: Vec<NodeKey> = (links.filter(|link| link.from == key))
                .map(|link| link.to)
                .collect();
            let right = rows.own.place(world.truth, key).x + width_of(&filter);
            let moves = match width_of(&filter) > width_of(&stored) {
                true => rows.own.make_room(world.truth, right, &next),
                false => Vec::new(),
            };
            if !moves.is_empty() {
                edit = edit.then(world.truth.change(filter.label(), moves));
            }
            rows.asks.push(Ask::Keep(edit));
            return;
        }
        let known = rows.own.forms.get(&key);
        let known = known.filter(|form| same_correction(form, &stored));
        let mut form = known.copied().unwrap_or(stored);
        let salt = ("node-correction-form", key);
        rows.ui.push_id(salt, |ui| {
            self.correction_rows(ui, &mut form, cx, world.theme)
        });
        rows.own.forms.insert(key, form);
        if !same_correction(&form, &stored) {
            let change = Change::Filter(Box::new(form));
            rows.own.held = Some(Held { key, change });
        }
    }
}

/// How wide a Color node is. The gradients have their list beside them.
fn width_of(filter: &Filter) -> f32 {
    match filter {
        Filter::Gradient { .. } | Filter::GradientMap { .. } => WIDE,
        _ => WIDTH,
    }
}

/// Where a wire begins or ends.
struct Socket<'a> {
    key: NodeKey,
    kind: Kind,
    /// Which input, or the output.
    input: Option<usize>,
    at: Pos2,
    name: &'a str,
}

impl Socket<'_> {
    /// Draws it. A drag begins a wire, or takes the one that is there off.
    fn show(&self, scene: &Ui, reach: f32, own: &mut NodesUi, world: &GraphWorld<'_>) {
        let theme = world.theme;
        let graph = world.seen.graph();
        let input = self.input.map(|index| self.kind.inputs()[index]);
        let fed = input.and_then(|input| graph.input_link(self.key, input));
        let on = match input {
            Some(_) => fed.is_some(),
            None => graph.links().any(|link| link.from == self.key),
        };
        let hit = Rect::from_center_size(self.at, Vec2::ZERO).expand(reach);
        let id = scene.scope_id().with(("node-socket", self.key, self.input));
        let response = scene.interact(hit, id, Sense::click_and_drag());
        response.widget_info(|| {
            let what = match (self.input, input) {
                (None, _) => tr!("node-output"),
                (_, Some("image") | None) => tr!("node-input"),
                (_, Some(input)) => input_name(input),
            };
            let label = tr!("node-socket", socket = what, name = self.name);
            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        let hot = response.hovered() || response.dragged();
        if hot {
            scene.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if response.drag_started_by(PointerButton::Primary) {
            own.hold = Some(match (input, fed) {
                (None, _) => Hold::Wire(End::Output(self.key), None),
                (Some(input), None) => Hold::Wire(End::Input(self.key, input), None),
                (Some(input), Some(fed)) => {
                    Hold::Wire(End::Output(fed.from), Some((self.key, input)))
                }
            });
        }
        let ink = match hot {
            true => theme.border_active,
            false => theme.border_strong_on(theme.void),
        };
        let fill = if on { ink } else { theme.panel };
        scene.painter().circle(
            self.at,
            if hot { 6.0 } else { 5.0 },
            fill,
            Stroke::new(Theme::STRONG_STROKE, ink),
        );
    }
}

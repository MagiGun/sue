//! World Space keeps its camera layer active while the artist places a
//! drawing or a model. Edit source opens the member's own layer.

mod attachment;
mod browser;
pub(crate) mod lighting;
pub(crate) mod shots;

use egui::{Response, Ui, vec2};
use sue_core::{Arena, EntityId};
use sue_model::picture;
use sue_wm::Theme;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, Space, Tip};

use super::three::{Slid, slide};
use crate::anim;
use crate::studio::SuePaint;
use crate::three::{self, Placement, world};

/// Run by the studio after the panel releases its borrow of the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    AddPlane,
    AddObject(usize),
    Attach(EntityId),
    Edit(EntityId),
    Draw(EntityId),
    Cel(EntityId, CelAction),
    Frame(EntityId),
    Back,
    Arrange(Mode),
    PlaneFacing(EntityId, Option<bool>),
    Align(EntityId),
    KeyMember(EntityId),
    KeyFigure(EntityId),
    Poses(EntityId),
    StepPose(EntityId, bool),
    Bind(EntityId, world::Parent, bool),
    Release(EntityId),
    Shot(shots::Request),
    Lighting(lighting::Request),
    Detach(EntityId),
    Place(EntityId, Placement),
    Facing(bool),
    Key,
    Home,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CelAction {
    Animate,
    New,
    Duplicate,
    Previous,
    Next,
    Draw,
    Flat,
}

/// Both the inspector and the stage follow the plane's own row, even
/// while the camera is selected or a different timeline row has focus.
pub(crate) struct CelInfo {
    pub(crate) title: String,
    pub(crate) drawing: bool,
    pub(crate) editable: bool,
    pub(crate) previous: bool,
    pub(crate) next: bool,
}

impl CelInfo {
    pub(crate) fn of(
        arena: &Arena,
        picture: EntityId,
        member: EntityId,
        frame: u32,
    ) -> Option<Self> {
        if !anim::is_animation_folder(arena, member) {
            return None;
        }
        let held = world::cels::held(arena, picture, member, frame);
        let title = match held {
            Some(cel) => {
                let name = arena
                    .get_by_id(cel)
                    .map_or("", sue_core::Entity::name)
                    .trim();
                let mut chars = name.chars();
                let mut short: String = chars.by_ref().take(16).collect();
                if chars.next().is_some() {
                    short.push('…');
                } else if short.is_empty() {
                    let index = anim::cels(arena, picture, member)
                        .iter()
                        .position(|&id| id == cel)
                        .unwrap_or_default();
                    short = (index + 1).to_string();
                }
                tr!("world-cel-current", name = short, frame = frame + 1)
            }
            None => tr!("world-cel-blank", frame = frame + 1),
        };
        let editable = anim::timeline(arena, picture)
            .and_then(|s| s.tracks.get(anim::track_of(s, member)?))
            .is_some_and(|row| anim::editing::range::editable(arena, row));
        Some(Self {
            title,
            drawing: held.is_some(),
            editable,
            previous: world::cels::step(arena, picture, member, frame, false).is_some(),
            next: world::cels::step(arena, picture, member, frame, true).is_some(),
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Mode {
    #[default]
    Move,
    Depth,
    Turn,
    Scale,
}

impl Mode {
    pub(crate) fn label(self) -> String {
        match self {
            Self::Move => tr!("world-arrange-move"),
            Self::Depth => tr!("world-arrange-depth"),
            Self::Turn => tr!("world-arrange-turn"),
            Self::Scale => tr!("world-arrange-scale"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Previous {
    pub(crate) world: EntityId,
    pub(crate) frame: u32,
    pub(crate) key: Option<sue_core::Time>,
    pub(crate) camera: three::View3D,
    pub(crate) window: crate::view::View,
    pub(crate) flat: Option<EntityId>,
}

#[derive(Debug, Default)]
pub(crate) struct WorldTools {
    pub(crate) mode: Mode,
    pub(crate) back: Option<Previous>,
    pub(crate) projected: Option<EntityId>,
    pub(crate) ink_map: Option<(EntityId, world::render::Drawing)>,
    pub(crate) selected: Option<EntityId>,
    /// Last native source selection, used only if it still belongs to this root.
    pub(crate) last_live: Option<EntityId>,
    pub(crate) hide_guide: bool,
    pub(crate) pending: Option<Action>,
    draft: Option<(EntityId, Placement)>,
    menu: Option<egui::Id>,
    attachment: Option<attachment::Pick>,
    pub(crate) shots: shots::Library,
    lighting: lighting::Editor,
    browser: browser::Browser,
}

impl SuePaint {
    pub(crate) fn world_properties(
        &mut self,
        ui: &mut Ui,
        world: EntityId,
        arena: &Arena,
        theme: &Theme,
    ) {
        let Some(picture) = self.picture() else {
            return;
        };
        let time = self.timeline_time_3d(arena);
        let key = self.camera_time_3d(arena, world);
        let frame = self.world_frame();
        let light = self
            .extras
            .world
            .lighting
            .open
            .then(|| lighting::State::of(self, arena, world))
            .flatten();
        let tools = &mut self.extras.world;
        let facing = world::facing(arena, world);
        let locked = |id| {
            std::iter::once(id)
                .chain(crate::doc::folders_around(arena, id))
                .any(|id| arena.get_by_id(id).is_ok_and(picture::is_locked))
        };
        ui.push_id(("world", world), |ui| {
            ui::section(ui, theme, &tr!("world-model-name"), |ui| {
                ui.add_enabled_ui(!locked(world), |ui| {
                    tools.creation(ui, theme, arena, picture, world);
                    let [key, home] = buttons(
                        ui,
                        theme,
                        [
                            (
                                "key",
                                Icon::KeyframeAdd,
                                tr!("world-panel-key"),
                                tr!("world-panel-key-help"),
                            ),
                            (
                                "home",
                                Icon::Home,
                                tr!("world-panel-home"),
                                tr!("world-panel-home-help"),
                            ),
                        ],
                    );
                    if key.clicked() {
                        tools.pending = Some(Action::Key);
                    }
                    if home.clicked() {
                        tools.pending = Some(Action::Home);
                    }
                    tools.plane_mode(ui, theme, facing);
                    tools.shot_controls(ui, theme, arena, world, time.map(|_| frame));
                });
                if let Some(request) = tools.lighting.show(ui, theme, light) {
                    tools.pending = Some(Action::Lighting(request));
                }
            });
            let mut members = world::members(arena, picture, world);
            members.reverse();
            if members.is_empty() {
                tools.selected = None;
                tools.draft = None;
                return;
            }
            ui.add_space(theme.space(Space::P8));
            ui::section(ui, theme, &tr!("world-panel-layers"), |ui| {
                tools.browse(ui, theme, arena, world, &members);
                let id = tools.pick_member(ui, theme, arena, &members);
                if tools.lighting.open
                    && let Some(state) = light
                    && let Some(request) = state.member_controls(ui, theme, arena, id)
                {
                    tools.pending = Some(Action::Lighting(request));
                }
                let Ok(entity) = arena.get_by_id(id) else {
                    return;
                };
                let model = three::is_3d(arena, id);
                let live = world::is_live_plane(arena, id);
                let cel = CelInfo::of(arena, picture, id, frame);
                let has_source = cel.as_ref().is_none_or(|info| info.drawing);
                if let Some(info) = &cel {
                    ui.label(super::small_text(theme)(&info.title));
                }
                if locked(world) || locked(id) {
                    tools.draft = None;
                    ui.label(super::small_text(theme)(&tr!("script-locked")));
                    return;
                }
                if !model {
                    if let Some(info) = &cel {
                        tools.cel_controls(ui, theme, id, info);
                    } else if !live
                        && world::cels::can_convert(arena, picture, world, id)
                        && buttons(
                            ui,
                            theme,
                            [(
                                "animate-plane",
                                Icon::AnimationFolder,
                                tr!("world-cel-animate"),
                                tr!("world-cel-animate-help"),
                            )],
                        )[0]
                        .clicked()
                    {
                        tools.pending = Some(Action::Cel(id, CelAction::Animate));
                    }
                    let fit = (
                        "fit",
                        Icon::Reset,
                        tr!("world-fit-plane"),
                        tr!("world-fit-plane-help"),
                    );
                    let can_fit =
                        !world::has_parent(arena, id) && world::children(arena, id).is_empty();
                    let fit = if live {
                        let [fit] = buttons_enabled(ui, theme, [fit], [can_fit]);
                        fit
                    } else {
                        let [draw, fit] = buttons_enabled(
                            ui,
                            theme,
                            [
                                (
                                    "proj",
                                    Icon::Draw,
                                    tr!("world-draw-here"),
                                    tr!("world-draw-here-help"),
                                ),
                                fit,
                            ],
                            [has_source, can_fit],
                        );
                        if draw.clicked() {
                            tools.pending = Some(Action::Draw(id));
                        }
                        fit
                    };
                    if fit.clicked() {
                        tools.pending = Some(Action::Frame(id));
                    }
                    if tools
                        .back
                        .is_some_and(|p| p.world == world && p.frame == frame && p.key == key)
                        && buttons(
                            ui,
                            theme,
                            [(
                                "back",
                                Icon::Home,
                                tr!("world-last-view"),
                                tr!("world-last-view-help"),
                            )],
                        )[0]
                        .clicked()
                    {
                        tools.pending = Some(Action::Back);
                    }
                }
                let active = time.is_some()
                    && crate::anim::motion::keyframes_on(entity)
                    && crate::anim::motion::placement_keyed(arena, id);
                let key_label = if active {
                    tr!("world-update-key")
                } else {
                    tr!("world-key-member")
                };
                if buttons(
                    ui,
                    theme,
                    [(
                        "key-member",
                        Icon::KeyframeAdd,
                        key_label,
                        tr!("world-key-member-help"),
                    )],
                )[0]
                .clicked()
                {
                    tools.pending = Some(Action::KeyMember(id));
                }
                if model && crate::figure::of_layer(arena, id).is_some() {
                    let writable = crate::anim::motion::figure::editable(arena, id);
                    let [key_pose, library] = buttons_enabled(
                        ui,
                        theme,
                        [
                            (
                                "key-figure",
                                Icon::KeyframeAdd,
                                tr!("key-figure"),
                                tr!("figure-key-help"),
                            ),
                            (
                                "pose-library",
                                Icon::MaterialPose,
                                tr!("pose-lib-title"),
                                tr!("figure-key-library"),
                            ),
                        ],
                        [writable, writable],
                    );
                    if library.clicked() {
                        self.pending_command = Some("figure.library");
                    }
                    if key_pose.clicked() {
                        tools.pending = Some(Action::KeyFigure(id));
                    }
                    if let Some(time) = time
                        && let Some(command) =
                            super::three::timing::show(ui, theme, arena, id, time, frame)
                    {
                        self.pending_command = Some(command);
                    }
                }
                if !model {
                    let modes = [None, Some(false), Some(true)];
                    let labels = [
                        tr!("world-follow-default"),
                        tr!("world-original-angle"),
                        tr!("world-always-face"),
                    ];
                    let original = world::plane_facing(arena, id);
                    let mut chosen = modes
                        .iter()
                        .position(|&v| v == original)
                        .unwrap_or_default();
                    ui::input::dropdown_wheel_on_focus(ui, |ui| {
                        ui::dropdown("face-plane", &mut chosen, &labels)
                            .label(&tr!("world-one-plane"))
                            .width(ui.available_width())
                            .show(ui, theme)
                    });
                    if modes[chosen] != original {
                        tools.pending = Some(Action::PlaneFacing(id, modes[chosen]));
                    }
                    if buttons(
                        ui,
                        theme,
                        [(
                            "align-plane",
                            Icon::ToolRotateView,
                            tr!("world-align-now"),
                            tr!("world-align-now-help"),
                        )],
                    )[0]
                    .clicked()
                    {
                        tools.pending = Some(Action::Align(id));
                    }
                }
                let help = if live {
                    tr!("world-live-edit-help")
                } else if model {
                    tr!("world-panel-edit-model")
                } else {
                    tr!("world-panel-edit-plane")
                };
                let [edit, detach] = buttons_enabled(
                    ui,
                    theme,
                    [
                        (
                            "edit",
                            browser::Kind::of(arena, id).icon(),
                            tr!("world-panel-edit"),
                            help,
                        ),
                        (
                            "detach",
                            Icon::LayerTransferDown,
                            tr!("world-panel-detach"),
                            tr!("world-panel-detach-help"),
                        ),
                    ],
                    [
                        has_source,
                        !world::has_parent(arena, id) && world::children(arena, id).is_empty(),
                    ],
                );
                if edit.clicked() {
                    tools.pending = Some(Action::Edit(id));
                }
                if detach.clicked() {
                    tools.pending = Some(Action::Detach(id));
                }
                ui.push_id(id, |ui| {
                    tools.attachment(ui, theme, arena, id, &members);
                    let at = time
                        .and_then(|t| crate::anim::motion::placement_at(arena, id, t))
                        .unwrap_or_else(|| Placement::of(entity));
                    tools.placement(
                        ui,
                        theme,
                        id,
                        at,
                        model || !world::faces_camera(arena, world, id),
                    );
                });
            });
        });
        ui.add_space(theme.space(Space::P8));
    }
}

impl WorldTools {
    fn cel_controls(&mut self, ui: &mut Ui, theme: &Theme, member: EntityId, info: &CelInfo) {
        let [new, duplicate] = buttons_enabled(
            ui,
            theme,
            [
                (
                    "new-cel",
                    Icon::Plus,
                    tr!("world-cel-new"),
                    tr!("world-cel-new-help"),
                ),
                (
                    "duplicate-cel",
                    Icon::Duplicate,
                    tr!("world-cel-duplicate"),
                    tr!("world-cel-duplicate-help"),
                ),
            ],
            [info.editable, info.editable && info.drawing],
        );
        let [prev, next] = buttons_enabled(
            ui,
            theme,
            [
                (
                    "previous-cel",
                    Icon::ChevronLeft,
                    tr!("world-cel-previous"),
                    tr!("world-cel-previous-help"),
                ),
                (
                    "next-cel",
                    Icon::ChevronRight,
                    tr!("world-cel-next"),
                    tr!("world-cel-next-help"),
                ),
            ],
            [info.previous, info.next],
        );
        for (button, action) in [
            (new, CelAction::New),
            (duplicate, CelAction::Duplicate),
            (prev, CelAction::Previous),
            (next, CelAction::Next),
        ] {
            if button.clicked() {
                self.pending = Some(Action::Cel(member, action));
            }
        }
    }

    /// The compositor can draw each intermediate placement without
    /// turning the motion of the slider into a string of undo steps.
    pub(crate) fn preview(&self) -> Option<(EntityId, Placement)> {
        self.draft.filter(|(id, _)| Some(*id) == self.selected)
    }

    fn creation(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        picture: EntityId,
        world: EntityId,
    ) {
        let [new] = buttons(
            ui,
            theme,
            [(
                "new",
                Icon::Draw,
                tr!("world-panel-new"),
                tr!("world-panel-new-help"),
            )],
        );
        if new.clicked() {
            self.pending = Some(Action::AddPlane);
        }
        let [object, layer] = buttons(
            ui,
            theme,
            [
                (
                    "object",
                    Icon::Cube,
                    tr!("world-panel-object"),
                    tr!("world-panel-object-help"),
                ),
                (
                    "layer",
                    Icon::Layers,
                    tr!("world-panel-attach"),
                    tr!("world-live-attach-help"),
                ),
            ],
        );
        self.choices(object, theme, |ui| {
            let buildings = [
                tr!("world-model-house"),
                tr!("world-model-tower"),
                tr!("drawing-figure"),
            ];
            let kinds = buildings
                .into_iter()
                .enumerate()
                .map(|(i, name)| (three::SHAPES.len() + i, name))
                .chain(
                    three::SHAPES
                        .iter()
                        .enumerate()
                        .map(|(i, name)| (i, crate::localize(name))),
                );
            for (kind, name) in kinds {
                if ui::list_row(kind, &name).show(ui, theme).response.clicked() {
                    return Some(Action::AddObject(kind));
                }
            }
            None
        });
        self.choices(layer, theme, |ui| {
            let mut empty = true;
            for id in picture::layers(arena, picture).into_iter().rev() {
                if !world::can_attach(arena, picture, world, id) {
                    continue;
                }
                let Ok(entity) = arena.get_by_id(id) else {
                    continue;
                };
                empty = false;
                let icon = browser::Kind::of(arena, id).icon();
                if ui::list_row(id, entity.name())
                    .icon(icon)
                    .show(ui, theme)
                    .response
                    .clicked()
                {
                    return Some(Action::Attach(id));
                }
            }
            if empty {
                ui.label(tr!("world-live-empty"));
            }
            ui.label(super::small_text(theme)(&tr!(
                "file-import-3d-data-brings-models"
            )));
            None
        });
    }

    /// Opening a list never adds anything. Only activating a row does.
    pub(crate) fn choices(
        &mut self,
        button: Response,
        theme: &Theme,
        rows: impl FnOnce(&mut Ui) -> Option<Action>,
    ) {
        let id = button.id.with("choices");
        if button.clicked() {
            self.menu = (self.menu != Some(id)).then_some(id);
        }
        if self.menu != Some(id) {
            return;
        }
        let mut open = button.enabled();
        let picked = ui::popover(&button.ctx, id, button.rect, &mut open, theme, |ui| {
            let screen = ui.ctx().content_rect();
            ui.set_width((theme.space(Space::P48) * 5.).min(screen.width() * 0.85));
            ui::ScrollView::vertical(id)
                .max_height(screen.height() * 0.55)
                .auto_shrink(false, true)
                .show(ui, theme, rows)
                .inner
        })
        .flatten();
        if !open || picked.is_some() {
            self.menu = None;
        }
        if let Some(action) = picked {
            self.pending = Some(action);
        }
    }

    fn plane_mode(&mut self, ui: &mut Ui, theme: &Theme, facing: bool) {
        let title = tr!("world-panel-planes");
        ui::heading(ui, &title, theme);
        let names = [tr!("world-panel-fixed"), tr!("world-panel-facing")];
        let mut chosen = usize::from(facing);
        let strip = ui::segmented("mode", &names, Some(chosen));
        let size = strip.size(ui.painter(), theme, Density::of(ui));
        let response = if size.x <= ui.available_width() {
            let rect = ui.allocate_space(vec2(ui.available_width(), size.y)).1;
            let answer = strip.show_at(ui, rect, theme);
            chosen = answer.picked.unwrap_or(chosen);
            answer.response
        } else {
            ui::input::dropdown_wheel_on_focus(ui, |ui| {
                ui::dropdown("mode-list", &mut chosen, &names)
                    .label(&title)
                    .width(ui.available_width())
                    .show(ui, theme)
            })
        };
        let _ = ui::tooltip(
            response,
            &Tip::new(&title).help(&tr!("world-panel-mode-help")),
            theme,
        );
        if chosen != usize::from(facing) {
            self.pending = Some(Action::Facing(chosen == 1));
        }
    }

    fn pick_member(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &Arena,
        members: &[EntityId],
    ) -> EntityId {
        self.pick_member_at(ui, theme, arena, members, None)
    }

    pub(crate) fn pick_member_at(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        arena: &sue_core::Arena,
        members: &[EntityId],
        at: Option<egui::Rect>,
    ) -> EntityId {
        self.selected = self.selected.map(|id| world::member(arena, id));
        let mut chosen = members
            .iter()
            .position(|id| Some(*id) == self.selected)
            .unwrap_or(0);
        let names: Vec<_> = members
            .iter()
            .enumerate()
            .map(|(i, &id)| {
                let name = arena.get_by_id(id).map_or("", sue_core::Entity::name);
                tr!("scene-layer-name", number = i + 1, name = name)
            })
            .collect();
        let title = tr!("world-panel-layers");
        let response = ui::input::dropdown_wheel_on_focus(ui, |ui| {
            let control = ui::dropdown(("member", at.is_some()), &mut chosen, &names).label(&title);
            if let Some(rect) = at {
                control.show_at(ui, rect, theme)
            } else {
                control.width(ui.available_width()).show(ui, theme)
            }
        });
        let _ = ui::tooltip(response, &Tip::new(&title).help(&names[chosen]), theme);
        let id = members[chosen];
        if self.selected != Some(id) {
            self.draft = None;
            self.selected = Some(id);
        }
        id
    }

    fn placement(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        id: EntityId,
        original: Placement,
        rotate: bool,
    ) {
        let mut at = self.preview().map_or(original, |(_, at)| at);
        let mut slid = Slid::default();
        for (axis, name) in [
            tr!("position-x"),
            tr!("position-y"),
            tr!("world-panel-depth"),
        ]
        .iter()
        .enumerate()
        {
            let span = original.position[axis].abs().ceil().max(10.);
            slid |= slide(
                ui,
                theme,
                ("position", axis),
                name,
                &mut at.position[axis],
                -span..=span,
                "",
                2,
            );
        }
        let mut percent = at.scale * 100.;
        let range = Placement::SCALES;
        let scale = slide(
            ui,
            theme,
            "scale",
            &tr!("scale"),
            &mut percent,
            *range.start() * 100.0..=*range.end() * 100.0,
            &tr!("percent"),
            1,
        );
        if scale.changed {
            at.scale = percent / 100.;
        }
        slid |= scale;
        if rotate {
            for (axis, name) in [tr!("turn-round"), tr!("turn-lean"), tr!("turn-tilt")]
                .iter()
                .enumerate()
            {
                let span = (original.turn[axis].abs() + 180.).max(360.);
                slid |= slide(
                    ui,
                    theme,
                    ("turn", axis),
                    name,
                    &mut at.turn[axis],
                    -span..=span,
                    &tr!("deg"),
                    1,
                );
            }
        }
        let [reset] = buttons(
            ui,
            theme,
            [(
                "reset",
                Icon::Reset,
                tr!("world-panel-reset"),
                tr!("world-panel-reset-help"),
            )],
        );
        if reset.clicked() {
            at = Placement::default();
        }
        let released = slid.released || !ui.input(|i| i.pointer.any_down());
        self.update_placement(id, original, at, released);
    }

    fn update_placement(
        &mut self,
        id: EntityId,
        original: Placement,
        at: Placement,
        released: bool,
    ) {
        self.draft = (at != original && self.pending.is_none()).then_some((id, at));
        if released && let Some((id, at)) = self.draft.take() {
            self.pending = Some(Action::Place(id, at));
        }
    }
}

/// Keep button labels visible by omitting icons first, then stacking
/// the buttons on slim docks or at touch sizes.
fn buttons<const N: usize>(
    ui: &mut Ui,
    theme: &Theme,
    specs: [(&str, Icon, String, String); N],
) -> [Response; N] {
    buttons_enabled(ui, theme, specs, [true; N])
}

fn buttons_enabled<const N: usize>(
    ui: &mut Ui,
    theme: &Theme,
    specs: [(&str, Icon, String, String); N],
    enabled: [bool; N],
) -> [Response; N] {
    let density = Density::of(ui);
    let room = ui.available_width();
    let cell = (room - ui.spacing().item_spacing.x * N.saturating_sub(1) as f32) / N as f32;
    let across = specs.iter().all(|(salt, _, title, _)| {
        ui::button(*salt, title)
            .size(ui.painter(), theme, density)
            .x
            <= cell
    });
    let width = if across { cell } else { room };
    let icons = specs.iter().all(|(salt, icon, title, _)| {
        ui::button(*salt, title)
            .icon(*icon)
            .size(ui.painter(), theme, density)
            .x
            <= width
    });
    let draw = |ui: &mut Ui| {
        std::array::from_fn(|i| {
            let (salt, icon, title, help) = &specs[i];
            let mut button = ui::button(*salt, title).enabled(enabled[i]);
            if icons {
                button = button.icon(*icon);
            }
            let rect = ui.allocate_space(vec2(width, density.control_height())).1;
            ui::tooltip(
                button.show_at(ui, rect, theme),
                &Tip::new(title).help(help),
                theme,
            )
        })
    };
    if across && N > 1 {
        ui.horizontal(draw).inner
    } else {
        draw(ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cel_controls_follow_the_plane_and_allow_a_new_drawing_on_a_blank() {
        use crate::doc;
        use sue_core::ReversibleTransaction;

        let mut arena = Arena::new();
        let (mut edit, picture) = doc::create(&doc::NewPicture {
            width: 32,
            height: 24,
            paper: None,
            ..Default::default()
        })
        .unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, world) = world::create(&arena, picture, None).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, plane) = world::add_plane(&arena, picture, world).unwrap();
        edit.apply(&mut arena).unwrap();
        assert!(CelInfo::of(&arena, picture, plane, 0).is_none());
        let (mut edit, folder, track) =
            world::cels::convert(&arena, picture, world, plane).unwrap();
        edit.apply(&mut arena).unwrap();
        let (mut edit, _, _) = world::cels::new_cel(&arena, picture, world, folder, 8).unwrap();
        edit.apply(&mut arena).unwrap();
        let sequence = anim::timeline(&arena, picture).unwrap();
        let gap = anim::assign(sequence, track, 5, None, picture, 24);
        anim::set(picture, gap, "Blank").apply(&mut arena).unwrap();
        let info = |frame| CelInfo::of(&arena, picture, folder, frame).unwrap();
        let first = info(0);
        assert!(first.drawing && !first.previous && first.next);
        assert!(info(4).drawing);
        let gap = info(6);
        assert!(!gap.drawing && gap.editable && gap.previous && gap.next);
        let last = info(8);
        assert!(last.drawing && last.previous && !last.next);
    }

    #[test]
    fn drag_previews_one_layer_and_commits_only_the_final_placement() {
        let layer = EntityId::new();
        let mut tools = WorldTools {
            selected: Some(layer),
            ..WorldTools::default()
        };
        let base = Placement::default();
        let mut at = base;
        at.position[2] = -1.;
        tools.update_placement(layer, base, at, false);
        assert_eq!(tools.preview(), Some((layer, at)));
        assert_eq!(tools.pending, None);
        tools.selected = Some(EntityId::new());
        assert_eq!(tools.preview(), None);
        tools.selected = Some(layer);
        tools.update_placement(layer, base, base, true);
        assert_eq!(tools.preview(), None);
        assert_eq!(tools.pending, None);
        tools.update_placement(layer, base, at, false);
        at.position[2] = -2.;
        tools.update_placement(layer, base, at, true);
        assert_eq!(tools.preview(), None);
        assert_eq!(tools.pending, Some(Action::Place(layer, at)));
    }

    #[test]
    fn narrow_camera_buttons_fit_and_keep_touch_targets() {
        let context = egui::Context::default();
        let mut rice = sue_rice::RiceSchema::new();
        sue_wm::register_rice(&mut rice).unwrap();
        let theme = Theme::from_rice(&rice);
        theme.apply(&context, None, None);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                vec2(144., 220.),
            )),
            ..Default::default()
        };
        let output = context.run_ui(input, |ui| {
            Density::Touch.scope(ui, |ui| {
                let [key, home] = buttons(
                    ui,
                    &theme,
                    [
                        (
                            "key",
                            Icon::KeyframeAdd,
                            tr!("world-panel-key"),
                            String::new(),
                        ),
                        ("home", Icon::Home, tr!("world-panel-home"), String::new()),
                    ],
                );
                for rect in [key.rect, home.rect] {
                    assert!(rect.left() >= 0. && rect.right() <= 144.);
                    assert!(rect.height() >= Density::Touch.min_hit());
                }
                assert!(!key.rect.intersects(home.rect));
            });
        });
        output.drop_without_applying_deltas();
    }
}

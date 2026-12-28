//! Navigation for the Object tool on 3D layers. The search and fold
//! state belong to the palette. Only starred sections survive a restart.

use std::collections::BTreeSet;
use std::path::Path;

use egui::Ui;
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, RowAction, Space, Tip};
use sue_wm::{AppletContext, Theme};

use crate::figure::{Body, Build, Kind, SLIDERS, Slider};

const FILE: &str = "3d_favorites.txt";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Group {
    Pose,
    Body,
    Camera,
    Lighting,
    Effects,
    Parts,
    Face,
    Materials,
}

impl Group {
    pub(crate) const ALL: [Self; 8] = [
        Self::Pose,
        Self::Body,
        Self::Camera,
        Self::Lighting,
        Self::Effects,
        Self::Parts,
        Self::Face,
        Self::Materials,
    ];

    // Language-independent names in the palette settings file.
    fn key(self) -> &'static str {
        match self {
            Self::Pose => "pose",
            Self::Body => "body",
            Self::Camera => "camera",
            Self::Lighting => "lighting",
            Self::Effects => "effects",
            Self::Parts => "parts",
            Self::Face => "face",
            Self::Materials => "materials",
        }
    }

    fn title(self, kind: Option<Kind>) -> String {
        match self {
            Self::Pose if matches!(kind, Some(Kind::Body | Kind::Hand)) => tr!("property-3d-pose"),
            Self::Pose => tr!("pose"),
            Self::Body if kind == Some(Kind::Body) => tr!("pose-lib-body"),
            Self::Body => tr!("model-3d"),
            Self::Camera => tr!("property-3d-camera"),
            Self::Lighting => tr!("property-3d-lighting"),
            Self::Effects => tr!("property-3d-effects"),
            Self::Parts if kind == Some(Kind::Hand) => tr!("hand-shape"),
            Self::Parts => tr!("body-shape-details"),
            Self::Face => tr!("face-shape"),
            Self::Materials => tr!("model-materials"),
        }
    }

    fn available(self, kind: Option<Kind>, imported: bool) -> bool {
        match self {
            Self::Pose | Self::Body => kind.is_some(),
            Self::Parts => matches!(kind, Some(Kind::Body | Kind::Hand | Kind::Head)),
            Self::Face => matches!(kind, Some(Kind::Body | Kind::Head)),
            Self::Materials => imported,
            Self::Camera | Self::Lighting | Self::Effects => true,
        }
    }

    /// Include the labels of the controls and presets, even if their
    /// sections are folded. Only built when there is a query.
    fn matches(self, query: &str, body: Option<&Body>, model: Option<&sue_core::Entity>) -> bool {
        let found = |name: &str| name.to_lowercase().contains(query);
        let kind = body.map(|b| b.kind);
        if query.is_empty() || found(&self.title(kind)) {
            return true;
        }
        let any = |names: &[String]| names.iter().any(|name| found(name));
        match self {
            Self::Pose => body.is_some_and(|body| {
                any(&[
                    tr!("joint"),
                    tr!("joint-angle-limits"),
                    tr!("pin-joint"),
                    tr!("bend"),
                    tr!("twist"),
                    tr!("swing"),
                    tr!("reset-part"),
                    tr!("property-3d-reset-joint"),
                    tr!("pose-lib-title"),
                    tr!("pose-lib-clip"),
                    tr!("choose-a-pose"),
                    tr!("flip-pose"),
                    tr!("reset-pose"),
                    tr!("register-pose-as-material"),
                ]) || (body.kind == Kind::Body && found(&tr!("pose-scanner")))
                    || (body.kind != Kind::Head && found(&tr!("hand-scanner-camera")))
                    || (body.eyes().is_some()
                        && any(&[tr!("gaze"), tr!("gaze-across"), tr!("gaze-up")]))
                    || (matches!(body.kind, Kind::Body | Kind::Hand)
                        && any(&[
                            tr!("hand-setup"),
                            tr!("finger-spread"),
                            tr!("hand-scanner"),
                            tr!("lock-thumb"),
                            tr!("lock-index"),
                            tr!("lock-middle"),
                            tr!("lock-ring"),
                            tr!("lock-little"),
                        ]))
                    || body
                        .presets()
                        .iter()
                        .any(|name| found(&crate::localize(name)))
                    || body
                        .joints()
                        .iter()
                        .any(|joint| found(&crate::localize(joint.name)))
            }),
            Self::Body => {
                any(&[tr!("model-3d"), tr!("import-3d-file")])
                    || (kind == Some(Kind::Body)
                        && (any(&[
                            tr!("body-type"),
                            tr!("body-shape"),
                            tr!("body-part"),
                            tr!("height-2"),
                            tr!("head-to-body-ratio"),
                            tr!("adjust-head-to-body-ratio-with-height"),
                            tr!("muscle"),
                            tr!("thin"),
                            tr!("fat"),
                            tr!("initialize-body-shape"),
                            tr!("register-body-shape"),
                        ]) || Build::ALL
                            .iter()
                            .any(|build| found(&crate::localize(build.name())))))
            }
            Self::Camera => {
                any(&[
                    tr!("scene-layers"),
                    tr!("scene-move"),
                    tr!("scene-select"),
                    tr!("scene-object"),
                    tr!("scene-copy-camera"),
                    tr!("scene-copy-light"),
                    tr!("scene-snapshot"),
                    tr!("section-object-3d"),
                    tr!("object-angle"),
                    tr!("choose-an-angle"),
                    tr!("choose-a-view"),
                    tr!("reset-angle"),
                    tr!("turn-round"),
                    tr!("turn-lean"),
                    tr!("turn-tilt"),
                    tr!("position-x"),
                    tr!("position-y"),
                    tr!("position-z"),
                    tr!("put-on-ground"),
                    tr!("reset-position"),
                    tr!("object-scale"),
                    tr!("reset-scale"),
                    tr!("drag-move"),
                    tr!("drag-rotate"),
                    tr!("drag-slide"),
                    tr!("drag-orbit"),
                    tr!("drag-pan"),
                    tr!("drag-zoom"),
                    tr!("pose-camera-bar"),
                    tr!("camera-angle"),
                    tr!("camera-height"),
                    tr!("distance"),
                    tr!("perspective"),
                    tr!("manga-perspective"),
                    tr!("manga-strength"),
                    tr!("camera-ruler"),
                    tr!("views-3d-title"),
                ]) || crate::three::ANGLES
                    .iter()
                    .any(|(name, _)| found(&crate::localize(name)))
                    || crate::three::CAMERAS
                        .iter()
                        .any(|(name, ..)| found(&crate::localize(name)))
            }
            Self::Lighting => any(&[
                tr!("light-source"),
                tr!("light-key-add"),
                tr!("light-key-reset"),
                tr!("light-key-remove"),
                tr!("light-height"),
                tr!("light-intensity"),
                tr!("ambient-light"),
                tr!("light-follows-camera"),
                tr!("cast-shadows"),
                tr!("shadow-on-the-floor"),
                tr!("fog"),
                tr!("fog-height"),
            ]),
            Self::Effects => {
                any(&[
                    tr!("outline"),
                    tr!("draw-as"),
                    tr!("outline-width"),
                    tr!("fold-lines-at"),
                    tr!("line-color"),
                    tr!("line-opacity"),
                    tr!("lt-3d-settings"),
                ]) || crate::three::STYLES
                    .iter()
                    .any(|name| found(&crate::localize(name)))
            }
            Self::Parts | Self::Face => body.is_some_and(|body| {
                let face = self == Self::Face;
                let options = if face {
                    found(&tr!("expression"))
                        || crate::figure::EXPRESSIONS
                            .iter()
                            .any(|(name, _)| found(&crate::localize(name)))
                } else {
                    found(&tr!("show-guide-lines"))
                        || (body.kind == Kind::Hand && found(&tr!("height-2")))
                        || (body.kind == Kind::Body
                            && any(&[tr!("keep-on-the-ground"), tr!("anatomical-detail")]))
                };
                options
                    || SLIDERS.iter().any(|slider| {
                        shows_slider(body, slider, face) && slider_matches(slider, query)
                    })
            }),
            Self::Materials => {
                any(&[
                    tr!("model-look"),
                    tr!("model-own-colors"),
                    tr!("joint-angle-limits"),
                    tr!("model-material-slot"),
                    tr!("model-material-color"),
                    tr!("model-material-reset"),
                    tr!("model-material-metallic"),
                    tr!("model-material-gloss"),
                    tr!("model-paint-mode"),
                    tr!("brush-size"),
                    tr!("hardness"),
                    tr!("opacity"),
                    tr!("model-paint-erase"),
                    tr!("model-textures-menu"),
                ]) || model.is_some_and(|model| {
                    crate::model3d::Look::of(model)
                        .morphs
                        .iter()
                        .any(|(name, _)| found(name))
                })
            }
        }
    }
}

fn shows_slider(body: &Body, slider: &Slider, face: bool) -> bool {
    slider.suits(body.kind)
        && slider.of_face() == face
        && (slider.key != "bust" || body.build == Build::Female)
}

fn slider_matches(slider: &Slider, query: &str) -> bool {
    query.is_empty()
        || [slider.name, slider.group]
            .iter()
            .any(|name| crate::localize(name).to_lowercase().contains(query))
}

#[derive(Debug, Default)]
pub(crate) struct Sections {
    search: String,
    query: String,
    favorites_only: bool,
    favorites: BTreeSet<Group>,
    changed: bool,
    open: BTreeSet<Group>,
    // Filtering must not overwrite the user's normal folds.
    results: BTreeSet<Group>,
    context: Option<(sue_core::EntityId, Option<usize>, bool)>,
    automatic: Option<Group>,
    reveal: Option<Group>,
    visible: usize,
}

impl Sections {
    pub(crate) fn load(&mut self, folder: Option<&Path>) {
        if let Some(text) = crate::extras::read(folder, FILE) {
            self.favorites = Self::parse(&text);
        }
    }

    fn parse(text: &str) -> BTreeSet<Group> {
        text.lines()
            .filter_map(|line| Group::ALL.into_iter().find(|group| group.key() == line))
            .collect()
    }

    fn text(&self) -> String {
        self.favorites
            .iter()
            .map(|group| group.key())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(crate) fn save_if_changed(&mut self, cx: &mut AppletContext<'_>) {
        if std::mem::take(&mut self.changed)
            && let Err(error) =
                crate::extras::write(crate::colorsets::folder(cx).as_deref(), FILE, &self.text())
        {
            cx.fail(tr!(
                "cannot-keep-the-palettes-settings",
                error = crate::why(&error)
            ));
        }
    }

    fn expanded(&mut self) -> &mut BTreeSet<Group> {
        if self.favorites_only || !self.query.is_empty() {
            &mut self.results
        } else {
            &mut self.open
        }
    }

    fn filter(&mut self) {
        self.query = self.search.trim().to_lowercase();
        self.results = Group::ALL.into_iter().collect();
    }

    pub(crate) fn toolbar(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        ui.horizontal(|ui| {
            let gap = theme.space(Space::P2);
            ui.spacing_mut().item_spacing.x = gap;
            let side = Density::of(ui).icon_button();
            let width = (ui.available_width() - 2. * (side + gap)).max(1.);
            let search = tr!("property-3d-search");
            let mut changed = ui::search_field("property-3d-search", &mut self.search)
                .hint(&search)
                .label(&search)
                .width(width)
                .show(ui, theme)
                .changed();
            if ui::icon_button(
                "property-3d-favorites",
                Icon::Star,
                &tr!("property-3d-favorites"),
            )
            .selected(self.favorites_only)
            .show(ui, theme)
            .clicked()
            {
                self.favorites_only = !self.favorites_only;
                changed = true;
            }
            if changed {
                self.filter();
            }
            let expanded = self.expanded();
            let all = expanded.len() == Group::ALL.len();
            let (icon, name) = if all {
                (Icon::ChevronUp, tr!("property-3d-collapse"))
            } else {
                (Icon::ChevronDown, tr!("property-3d-expand"))
            };
            if ui::icon_button("property-3d-all", icon, &name)
                .show(ui, theme)
                .clicked()
            {
                if all {
                    expanded.clear();
                } else {
                    expanded.extend(Group::ALL);
                }
                if !self.favorites_only && self.query.is_empty() {
                    self.automatic = None;
                }
                changed = true;
            }
            changed
        })
        .inner
    }

    /// The user has explicitly changed a setting in this section. Hiding
    /// the camera handles can leave camera mode on the following frame.
    pub(crate) fn keep_camera_open(&mut self) {
        if self.automatic == Some(Group::Camera) {
            self.automatic = None;
        }
    }

    pub(crate) fn begin(&mut self, layer: sue_core::EntityId, joint: Option<usize>, camera: bool) {
        self.visible = 0;
        let context = (layer, joint, camera);
        if self.context != Some(context) {
            // Only refold sections opened by following the canvas.
            // A manually opened section stays open through mode changes.
            if let Some(group) = self.automatic.take() {
                self.open.remove(&group);
            }
            let active = if camera {
                Some(Group::Camera)
            } else {
                joint.map(|_| Group::Pose)
            };
            self.automatic = active.filter(|group| self.open.insert(*group));
            if !self.favorites_only && self.query.is_empty() {
                self.reveal = self.automatic;
            }
            self.context = Some(context);
        }
    }

    pub(crate) fn header(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        group: Group,
        body: Option<&Body>,
        model: Option<&sue_core::Entity>,
    ) -> bool {
        let kind = body.map(|b| b.kind);
        if !group.available(kind, model.is_some_and(crate::model3d::is_imported))
            || (self.favorites_only && !self.favorites.contains(&group))
            || !group.matches(&self.query, body, model)
        {
            return false;
        }
        self.visible += 1;
        let title = group.title(kind);
        let favorite = self.favorites.contains(&group);
        let label = if favorite {
            tr!("property-3d-remove", name = title.as_str())
        } else {
            tr!("property-3d-add", name = title.as_str())
        };
        let actions = [RowAction::new(Icon::Star, &label).on(favorite)];
        let mut open = self.expanded().contains(&group);
        let row = ui::tree_row(("property-3d", group), &title)
            .expanded(open)
            .row(|row| row.actions(&actions))
            .show(ui, theme);
        if self.reveal == Some(group) {
            row.response.scroll_to_me(Some(egui::Align::Min));
            self.reveal = None;
        }
        if row.action.is_some() {
            if favorite {
                self.favorites.remove(&group);
            } else {
                self.favorites.insert(group);
            }
            self.changed = true;
        } else if row.toggled || row.response.clicked() {
            if self.automatic == Some(group) && !self.favorites_only && self.query.is_empty() {
                self.automatic = None;
            }
            open = !open;
            if open {
                self.expanded().insert(group);
            } else {
                self.expanded().remove(&group);
            }
        }
        let _ = ui::tooltip(row.response, &Tip::new(&title), theme);
        open
    }

    pub(crate) fn slider_visible(&self, slider: &Slider, body: &Body, face: bool) -> bool {
        let group = if face { Group::Face } else { Group::Parts };
        shows_slider(body, slider, face)
            && (self.query.is_empty()
                || group
                    .title(Some(body.kind))
                    .to_lowercase()
                    .contains(&self.query)
                || slider_matches(slider, &self.query))
    }

    pub(crate) fn show_empty(&self, ui: &mut Ui) {
        if self.visible == 0 {
            ui.label(if self.favorites_only {
                tr!("property-3d-empty-favorites")
            } else {
                tr!("property-3d-empty")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn favorite_keys_round_trip_without_search_or_localized_names() {
        let favorites = BTreeSet::from([Group::Pose, Group::Camera, Group::Effects]);
        let sections = Sections {
            favorites: favorites.clone(),
            search: "Head".to_owned(),
            favorites_only: true,
            ..Sections::default()
        };
        assert_eq!(sections.text(), "pose\ncamera\neffects");
        assert_eq!(Sections::parse(&sections.text()), favorites);
        assert_eq!(
            Sections::parse("pose\npose\nunknown"),
            BTreeSet::from([Group::Pose])
        );
    }

    #[test]
    fn search_uses_the_current_figure_and_preserves_the_normal_folds() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let body = Body::default();
        let hand = Body {
            kind: Kind::Hand,
            ..Body::default()
        };
        assert!(Group::Face.matches("nose length", Some(&body), None));
        assert!(!Group::Face.available(Some(Kind::Hand), false));
        assert!(Group::Pose.matches("finger spread", Some(&hand), None));
        assert!(Group::Parts.matches("veins", Some(&hand), None));
        assert!(!Group::Parts.matches("waist", Some(&hand), None));
        assert!(Group::Lighting.matches("shadow", None, None));
        assert!(Group::Camera.matches("manga", None, None));
        assert!(!Group::Body.available(None, true));
        assert!(Group::Materials.available(None, true));
        let mut sections = Sections {
            search: "  NoSe LENGTH ".into(),
            open: BTreeSet::from([Group::Lighting]),
            ..Sections::default()
        };
        sections.filter();
        assert!(sections.expanded().contains(&Group::Face));
        let found = SLIDERS
            .iter()
            .filter(|slider| sections.slider_visible(slider, &body, true))
            .map(|slider| slider.key)
            .collect::<Vec<_>>();
        assert_eq!(found, ["nose_length"]);
        sections.search.clear();
        sections.filter();
        assert_eq!(*sections.expanded(), BTreeSet::from([Group::Lighting]));
    }

    #[test]
    fn selecting_a_joint_or_camera_reveals_it_once_then_respects_the_fold() {
        let mut sections = Sections::default();
        let layer = sue_core::EntityId::from_u128(1);
        sections.begin(layer, None, false);
        assert!(sections.open.is_empty());
        sections.begin(layer, Some(5), false);
        assert!(sections.open.remove(&Group::Pose));
        sections.begin(layer, Some(5), false);
        assert!(sections.open.is_empty());
        sections.begin(layer, Some(5), true);
        assert_eq!(sections.open, BTreeSet::from([Group::Camera]));
        sections.keep_camera_open();
        sections.begin(layer, Some(5), false);
        assert!(sections.open.contains(&Group::Camera));
    }
}

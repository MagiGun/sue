//! Sue Paint as an applet: what it tells the shell and answers it.

use std::path::Path;

use egui::{Ui, vec2};
use sue_core::txn::{Batch, SpawnEntity};
use sue_core::{CHILD, ComponentKind, Entity, EntityId, PixelFormat, Relation, Value};
use sue_model::class;
use sue_model::picture;
use sue_rice::{RiceDeclaration, RiceParameter};
use sue_wm::{
    AppletContext, AppletId, AppletManifest, AppletRole, Choice, FilePick, PaletteEntry,
    SettingsPage, ShellRequest, SueApplet,
};

use super::{
    BRUSHES, FONTS, ID, KEYS_SECTION, SuePaint, canvas_import, has_extension, me_id, opens,
    shortcut_table, to_rgba,
};
use crate::dialogs::{Dialog, NewDialog, PressureDialog};
use crate::doc::{self, NewPicture};
use crate::three::world;

const WORLD_SIZE: [u32; 2] = [1280, 720];

impl SuePaint {
    /// START can run before Paint has ever drawn a frame. Load the saved
    /// workspace first so it cannot hide the camera controls on first use.
    fn world_workspace(&mut self, cx: &AppletContext<'_>, timeline: bool) {
        use crate::dock::Palette;

        self.load_extras(cx);
        let form = cx.view.form_factor;
        if self.laid_for != Some(form) {
            self.lay_out_for(form);
        }
        if form == sue_platform::FormFactor::Desktop {
            if timeline {
                self.show_palette(Palette::Timeline);
            }
        } else {
            // Simple Mode and compact Studio Mode share this sheet.
            self.sheet = Some(crate::phone::Sheet::Desktop(Palette::ToolProperty));
        }
    }

    /// A drawing plane ready for the pen, with a camera and four seconds
    /// of tracks. Always start with a fresh picture, even from a busy START.
    fn start_world(&mut self, cx: &mut AppletContext<'_>) {
        use crate::panels::timeline::forms::TimelineForm;
        use crate::panels::tool_property::world::Action;

        let [width, height] = WORLD_SIZE;
        let spec = NewPicture {
            name: tr!("world-model-name"),
            width,
            height,
            ..NewPicture::default()
        };
        let before = self.picture();
        self.make_picture(cx, &spec);
        let Some(picture) = self.picture().filter(|id| Some(*id) != before) else {
            return;
        };
        let Some(plane) = self.layer() else { return };
        self.world_workspace(cx, true);
        self.run("layer.new.world", cx);
        if !self
            .layer()
            .is_some_and(|id| world::is_world(cx.arena(), id))
        {
            return;
        }
        self.world_action(cx, Action::Attach(plane));
        let mut form = TimelineForm::new_timeline(cx.arena(), picture);
        form.length = form.rate.timecode_base() * 4;
        form.end = form.length;
        self.timeline_form_ok(cx, &form);
    }
}

impl SueApplet for SuePaint {
    fn manifest(&self) -> AppletManifest {
        let mut manifest = AppletManifest::new(
            ID,
            "Sue Paint",
            AppletRole::Studio,
            sue_wm::icons::Icon::AppPaint,
        )
        .localized("paint");
        manifest.summary = tr!("applet-summary").to_owned();
        manifest.order = 25;
        manifest
    }

    fn rice_declarations(&self) -> Vec<RiceDeclaration> {
        let int = |value, min, max| RiceParameter::IntRange {
            value,
            min: Some(min),
            max: Some(max),
        };
        let mut declarations = vec![
            RiceDeclaration::new(
                crate::materials::LOCATION_KEY,
                RiceParameter::Text {
                    value: String::new(),
                },
                "Where Sue Paint keeps its materials and brush tips (empty: its own folder)",
            ),
            RiceDeclaration::new(
                crate::clip_io::SAVE_FORMAT_KEY,
                RiceParameter::EnumChoice {
                    value: "sue".to_owned(),
                    options: vec!["clip".to_owned(), "sue".to_owned()],
                },
                "How Save keeps a picture: a Clip Studio Paint .clip file, or a Sue project",
            ),
            RiceDeclaration::new(
                crate::simple::MODE_KEY,
                RiceParameter::EnumChoice {
                    value: "simple".to_owned(),
                    options: vec!["simple".to_owned(), "studio".to_owned()],
                },
                "Sue Paint on phones and tablets: Simple Mode or Studio Mode",
            ),
            RiceDeclaration::new(
                crate::dialogs::PEN_PRESSURE,
                RiceParameter::Text {
                    value: crate::dialogs::DEFAULT_PEN_PRESSURE.to_owned(),
                },
                "Pen pressure curve for every tool, as pressure,output points (File, Pen Pressure Settings draws it)",
            ),
        ];
        // File, Preferences: what Sue Paint honors of Clip Studio's.
        let choice = |value: &str, options: &[&str]| RiceParameter::EnumChoice {
            value: value.to_owned(),
            options: options.iter().map(|option| (*option).to_owned()).collect(),
        };
        declarations.extend([
            RiceDeclaration::new(
                "sue_paint.shift_line",
                RiceParameter::Bool { value: true },
                "Shift and drag draws a straight line; Shift and a click draws one from the end of the last stroke (Preferences, Tools)",
            )
            .labeled("Shift for straight lines"),
            RiceDeclaration::new(
                "sue_paint.two_finger_tap",
                choice("undo", &["undo", "none"]),
                "What a quick tap of two fingers on the canvas does (Preferences, Touch gestures)",
            )
            .labeled("Two-finger tap"),
            RiceDeclaration::new(
                "sue_paint.three_finger_tap",
                choice("redo", &["redo", "none"]),
                "What a quick tap of three fingers on the canvas does (Preferences, Touch gestures)",
            )
            .labeled("Three-finger tap"),
            RiceDeclaration::new(
                "sue_paint.brush_cursor",
                choice("brush", &["brush", "crosshair", "dot"]),
                "The pointer over the canvas while painting: the brush's outline, a crosshair or a dot (Preferences, Cursor)",
            )
            .labeled("Brush cursor"),
            RiceDeclaration::new(
                crate::comic::VERTICAL,
                int(20, 0, 500),
                "Space between left and right panels in pixels (Preferences, Layer/Frame)",
            )
            .labeled("Vertical gutter"),
            RiceDeclaration::new(
                crate::comic::HORIZONTAL,
                int(40, 0, 500),
                "Space between upper and lower panels in pixels (Preferences, Layer/Frame)",
            )
            .labeled("Horizontal gutter"),
            RiceDeclaration::new(
                "sue_paint.selection_layer_opacity",
                int(50, 0, 100),
                "Opacity of a new selection layer (%; Preferences, Layer/Frame)",
            )
            .labeled("Opacity of selection layers"),
            RiceDeclaration::new(
                crate::canvas::engine::SMART_HOLD,
                RiceParameter::Bool { value: true },
                "Holding the pen still at the end of a stroke makes the figure it was meant to be",
            )
            .labeled("Hold to create figures"),
            RiceDeclaration::new(
                crate::canvas::engine::SMART_HOLD_SECONDS,
                RiceParameter::FloatRange {
                    value: 0.7,
                    min: Some(0.1),
                    max: Some(5.0),
                },
                "How long the pen is held before the figure is made (seconds; Preferences, Tools, Smart Shape)",
            )
            .labeled("Length of long-press"),
            RiceDeclaration::new(
                "sue_paint.rotate_step",
                int(15, 1, 90),
                "How far Rotate Left and Rotate Right turn the view (degrees; Preferences, Canvas)",
            )
            .labeled("Rotation step"),
            RiceDeclaration::new(
                crate::layout_style::KEY,
                RiceParameter::EnumChoice {
                    value: crate::layout_style::CLASSIC.to_owned(),
                    options: crate::layout_style::STYLES
                        .iter()
                        .map(|style| style.id.to_owned())
                        .collect(),
                },
                "How Sue Paint's workspace is designed: which palettes there are and where they sit (Window, Layout Style)",
            )
            .labeled("Layout Style"),
            RiceDeclaration::new(
                crate::extras::REMEMBER_LAYOUT,
                RiceParameter::Bool { value: true },
                "Sue Paint opens with its palettes where they were left (Window, Workspace)",
            )
            .labeled("Remember the palette layout"),
            RiceDeclaration::new(
                crate::panels::TOOL_COLOR_ICON,
                RiceParameter::Bool { value: true },
                "The Tool palette shows the main and sub colors under its tools (Tool palette menu, Show Color Icon)",
            )
            .labeled("Tool color icon"),
        ]);
        declarations.extend(crate::studio_mode::CUSTOM_DEFAULTS.iter().enumerate().map(
            |(index, command)| {
                RiceDeclaration::new(
                    crate::studio_mode::custom_key(index),
                    RiceParameter::Text {
                        value: (*command).to_owned(),
                    },
                    format!("The command Studio Mode's key T{} runs", index + 1),
                )
            },
        ));
        declarations.extend(crate::studio_mode::declarations());
        declarations.extend(Self::asset_declarations());
        declarations.extend(sue_wm::shortcuts::declarations(
            KEYS_SECTION,
            shortcut_table(),
        ));
        declarations
    }

    fn settings_page(&self) -> Option<SettingsPage> {
        let mut page = crate::prefs::page(&self.manifest().title());
        // Each Auto Action can be given a key too.
        if let Some(keys) = page.keys.as_mut() {
            keys.groups.push(self.auto.auto_key_group());
        }
        Some(page)
    }

    fn live_keymap(&self, catalog: &sue_wm::Catalog) -> Option<sue_wm::KeyMap> {
        let mut keys = crate::prefs::keymap(&self.manifest().title());
        let group = if self.auto.loaded {
            self.auto.auto_key_group()
        } else {
            // Settings can open on Sue START before the palettes load.
            let folder = catalog
                .folders
                .get("paint")
                .map(std::path::PathBuf::as_path);
            let mut saved = crate::extras::AutoActions::default();
            saved.load(crate::extras::read(folder, crate::extras::AUTO_FILE).as_deref());
            saved.auto_key_group()
        };
        keys.groups.push(group);
        Some(keys)
    }

    fn setting_choices(&self) -> Vec<(String, Vec<Choice>)> {
        let mut choices = crate::prefs::choices();
        choices.push((
            crate::layout_style::KEY.to_owned(),
            crate::layout_style::choices(),
        ));
        choices
    }

    fn page_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        self.load_recent(cx);
        self.load_extras(cx);
        self.frame(ui, cx);
        self.finish_revert(&cx.world.arena);
    }

    fn bar_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        self.follow_language(cx);
        let theme = cx.theme.clone();
        let rect = self.companion_bar(ui, ui.max_rect(), &theme);
        if cx.view.form_factor != sue_platform::FormFactor::Desktop
            && !crate::simple::studio_mode(cx)
        {
            if let Some(command) = self.simple_bar(ui, rect, cx, &theme) {
                self.run(&command, cx);
            }
            return;
        }
        if cx.view.form_factor != sue_platform::FormFactor::Desktop {
            self.studio_bar(ui, rect, cx, &theme);
            return;
        }
        self.desktop_menus(ui, rect, cx, &theme);
    }

    /// The pictures of Sue Paint's projects, `.clip` and `.psd` files on
    /// Sue START's cards.
    fn thumbnail(&self) -> Option<sue_wm::files::Thumbnailer> {
        Some(crate::hub::thumbnailer())
    }

    fn keepsakes(&mut self, cx: &mut AppletContext<'_>) -> Vec<sue_wm::keepsakes::Keepsake> {
        self.make_keepsakes(cx)
    }

    fn open_copies(&self) -> Option<sue_wm::keepsakes::OpenCopies> {
        Some(crate::keepsakes::open_copies)
    }

    /// A layered picture is a canvas as it is; a flat picture becomes one
    /// when it is handed over (see `take_entity`).
    fn accepts(&self, entity: &Entity) -> bool {
        picture::is_picture(entity) || sue_io::is_flat_picture(entity)
    }

    fn focus(&self) -> Option<EntityId> {
        self.picture()
    }

    fn shows_shared(&self) -> bool {
        self.cuts.open
    }

    fn see_shared(&mut self, pages: Option<sue_wm::shared::Pages>) {
        self.cuts.see(pages);
    }

    fn last_brush_import(&self) -> Option<&sue_wm::BrushImport> {
        self.files.review.last_brush_import.as_ref()
    }

    fn active_item(&self) -> Option<EntityId> {
        self.layer()
    }

    fn set_active_item(&mut self, arena: &sue_core::Arena, id: EntityId) -> bool {
        let Some(doc) = self.doc() else {
            return false;
        };
        if doc.playing.is_some()
            || self.captures_keys()
            || self.holds_preview()
            || self.world_stroke_active()
            || !doc::layers(arena, doc.picture)
                .iter()
                .any(|layer| layer.id == id)
        {
            return false;
        }
        self.pick_layers(arena, &[id], crate::select::Op::Replace);
        self.layer() == Some(id)
    }

    fn playhead(&self, arena: &sue_core::Arena) -> Option<sue_wm::PlaybackCursor> {
        let doc = self.doc()?;
        crate::anim::timeline(arena, doc.picture)?;
        Some(sue_wm::PlaybackCursor {
            frame: doc.frame,
            playing: doc.playing.is_some(),
            enabled: self.timeline_on,
        })
    }

    fn set_playhead(&mut self, arena: &sue_core::Arena, frame: u32) -> bool {
        let Some(picture) = self.picture() else {
            return false;
        };
        if !self.timeline_on
            || self.captures_keys()
            || self.holds_preview()
            || self.world_stroke_active()
            || crate::anim::timeline(arena, picture).is_none()
            || frame >= crate::anim::length(arena, picture)
        {
            return false;
        }
        self.go_to_frame(arena, i64::from(frame));
        self.timeline_view.reveal_current();
        self.doc()
            .is_some_and(|doc| doc.frame == frame && doc.playing.is_none())
    }

    /// Each canvas has its own history; the pages of a story share the
    /// story's, as a comic's pages share their Page Manager.
    fn history_scope(&self, arena: &sue_core::Arena) -> Option<EntityId> {
        self.history_scope_of(arena, self.picture()?)
    }

    fn history_scope_of(&self, arena: &sue_core::Arena, picture: EntityId) -> Option<EntityId> {
        Some(crate::story::story_of(arena, picture).unwrap_or(picture))
    }

    fn apply_project_edit(
        &mut self,
        arena: &mut sue_core::Arena,
        scope: &str,
        edit: crate::doc::Edit,
    ) -> Option<Result<(), String>> {
        (scope == "color.project").then(|| self.project_colors.apply(arena, edit))
    }

    fn project_saving(
        &mut self,
        arena: &sue_core::Arena,
        document: Option<EntityId>,
        cursor: &dyn Fn(EntityId) -> sue_core::NodeId,
    ) {
        self.project_colors.start_save();
        self.capture_project_marks(arena, document, cursor);
    }

    fn project_save_finished(
        &mut self,
        arena: &sue_core::Arena,
        path: Option<&Path>,
        cursor: &dyn Fn(EntityId) -> sue_core::NodeId,
    ) {
        self.project_colors.finish_save(path.is_some());
        self.finish_project_marks(arena, path, cursor);
    }

    fn project_replaced(&mut self, arena: &sue_core::Arena, path: Option<&Path>) {
        self.companion_unlink();
        self.history_tips.clear();
        self.files.close();
        // Two saves of the same comic commonly reuse all picture and layer
        // ids. Cached tiles, selections and hidden tabs belong to the old save.
        self.docs.clear();
        self.closed.clear();
        self.replaced.clear();
        self.active = 0;
        self.leave_trace();
        self.page_view = None;
        self.gesture = None;
        self.bvh_target = None;
        self.scans = Default::default();
        self.hand_scan = None;
        self.clear_figure_preview();
        self.three_draft = None;
        self.pose_before = None;
        self.view3d_before = None;
        self.pending_pose = None;
        self.pending_view3d = None;
        self.pending_place = None;
        self.pending_shape = None;
        self.pending_look = None;
        self.extras.strokes = Default::default();
        self.pen_stream.clear();
        self.project_colors.replaced(arena, path.is_some());
        if matches!(&self.dialog, Some(Dialog::Color(dialog)) if dialog.edits_project_color()) {
            self.dialog = None;
        }
        // Loading a project can reuse ids from the previous file. Its
        // histories start over, and no old external file is a Save target.
        self.files.project_marks.clear();
        self.files.reverted = None;
        self.files.written.clear();
        self.files.reset_import_review();
        self.save_ask = None;
        self.saved_at.clear();
        self.save_targets.clear();
        self.clip_paths.clear();
        self.files.clip_stamps.clear();
        self.clean.clear();
        self.stroke_marks = Default::default();
        if path.is_some() {
            for (_, entity) in arena
                .iter()
                .filter(|(_, entity)| picture::is_picture(entity))
            {
                self.saved_at.insert(entity.id(), sue_core::NodeId::ROOT);
                self.stroke_marks.saved_now(entity.id(), arena);
            }
        }
    }

    /// Picture files come to Sue Paint as they are, wherever they are
    /// opened (the Sue menu, a drop, the Hub): it reads
    /// their layers where they have any, and opens each as a canvas. So
    /// do brush files, which become sub tools. The active canvas takes
    /// the other supported imports, including sound for its timeline.
    fn opens_file(&self, path: &Path) -> bool {
        opens(path)
            || has_extension(path, &["cmc"])
            || has_extension(path, BRUSHES)
            || has_extension(path, FONTS)
            || has_extension(path, crate::colorsets::PALETTES)
            || has_extension(path, &[crate::materials::pack::EXTENSION])
            || (self.present && self.picture().is_some() && canvas_import(path).is_some())
            || self.is_our_review(path)
    }

    fn reserved_keys(&self) -> Vec<sue_rice::Keybind> {
        // Every chord of the studio's shortcuts wins while it is open (Tab
        // hides the palettes, / is the Zoom tool, Ctrl+0 fits the picture).
        self.bound.chords(shortcut_table())
    }

    /// The notices sit on the canvas's view, never on the palettes, the
    /// canvas's status strip or the timeline docked under it (an
    /// export's progress would hide the frames being exported); with no
    /// canvas open, on the empty view that says so.
    fn notice_room(&self) -> Option<egui::Rect> {
        self.viewport.is_positive().then_some(self.viewport)
    }

    fn unsaved(&self, arena: &sue_core::Arena) -> Vec<(String, String)> {
        // Reordered tabs still share the original view's clean mark.
        let mut seen = std::collections::HashSet::new();
        let colors = self
            .project_colors
            .dirty()
            .then(|| (super::swatches::SAVE_KEY.to_owned(), tr!("project-colors")));
        colors
            .into_iter()
            .chain(
                self.docs
                    .iter()
                    .filter(|doc| !doc.secondary && seen.insert(doc.picture))
                    .filter(|doc| {
                        let (_, _, version) = doc.compositor.display();
                        self.stroke_marks.pending(doc.picture)
                            || self
                                .clean
                                .get(&doc.picture)
                                .is_some_and(|clean| *clean != version)
                    })
                    .filter_map(|doc| {
                        let name = arena.get_by_id(doc.picture).ok()?.name().to_owned();
                        Some((doc.picture.to_string(), name))
                    }),
            )
            .collect()
    }

    fn save_unsaved(&mut self, key: &str, cx: &mut AppletContext<'_>) {
        self.engine_before_edit(cx);
        if key == super::swatches::SAVE_KEY {
            // Project colors have no individual file target. A canvas
            // may ordinarily save to PNG or CLIP, neither saves a palette.
            cx.request(ShellRequest::Command("file.save".to_owned()));
            return;
        }
        // That picture to the front, then File, Save as for its tab.
        if let Some(index) = self
            .docs
            .iter()
            .position(|doc| doc.picture.to_string() == key)
        {
            self.switch_canvas(index);
        }
        self.run("file.save", cx);
        // Asked when Sue closes: the next question comes after it.
        self.settle_later(cx);
    }

    fn window_title(&self, arena: &sue_core::Arena) -> Option<String> {
        let with_project = |title: String| {
            if self.project_colors.dirty() {
                format!("{title}, {}", tr!("project-colors-unsaved"))
            } else {
                title
            }
        };
        let Some(doc) = self.docs.get(self.active) else {
            return Some(with_project(tr!("paint-window-title-empty")));
        };
        let picture = arena.get_by_id(doc.picture).ok()?;
        let [width, height] = sue_model::picture::size(picture)?;
        let dpi = picture
            .property(sue_model::picture::DPI)
            .and_then(Value::as_f64)
            .unwrap_or(72.0);
        let version = self
            .docs
            .iter()
            .find(|view| !view.secondary && view.picture == doc.picture)?
            .compositor
            .display()
            .2;
        let unsaved = self.stroke_marks.pending(doc.picture)
            || self
                .clean
                .get(&doc.picture)
                .is_some_and(|clean| *clean != version);
        if let Some(place) = self.endless_place() {
            return Some(with_project(tr!(
                "paint-window-title-endless",
                name = self
                    .save_title(doc.picture)
                    .unwrap_or_else(|| picture.name().to_owned()),
                unsaved = if unsaved { "*" } else { "" },
                zoom = crate::canvas::endless::place::zoom_text(place.depth())
            )));
        }
        // Clip Studio names the color profile in use; Sue Paint's one is
        // View, Color Profile, Preview (the picture as printed), and the
        // plate of it on show.
        let profile = if self.proof_on {
            tr!("paint-window-title-profile", profile = self.shown_profile())
        } else {
            String::new()
        };
        Some(with_project(tr!(
            "paint-window-title",
            name = self
                .save_title(doc.picture)
                .unwrap_or_else(|| picture.name().to_owned()),
            unsaved = if unsaved { "*" } else { "" },
            width = width.to_string(),
            height = height.to_string(),
            dpi = format!("{dpi:.0}"),
            zoom = format!("{:.1}", doc.view.zoom * 100.0),
            profile = profile
        )))
    }

    fn take_entity(&mut self, purpose: &str, entity: EntityId, cx: &mut AppletContext<'_>) {
        if !matches!(purpose, "open" | "adopt") {
            return;
        }
        self.engine_before_edit(cx);
        if cx.arena().get_by_id(entity).is_ok_and(picture::is_picture) {
            // A layered picture opens as it is.
            let first = self.picture().is_none();
            self.activate(&cx.world.arena, entity);
            // A project's default raster may be a World Space plane. Start
            // in the saved scene instead of showing that plane in isolation.
            if first && self.world_for_selection(cx.arena()).is_some() {
                self.world_workspace(cx, crate::anim::timeline(cx.arena(), entity).is_some());
                self.enter_world(cx);
            }
            if first
                && self.story_here(&cx.world.arena).is_some()
                && cx
                    .arena()
                    .get_by_id(entity)
                    .is_ok_and(|e| e.property("sue.paint.clip_import").is_some())
            {
                self.open_page_manager(cx);
                if let Some(view) = &mut self.page_view {
                    view.docked = true;
                }
            }
            cx.request(ShellRequest::Open(me_id()));
            return;
        }
        // Pixels that are a canvas's layer already (a flat picture Sue
        // Paint took before still reads as one) open that canvas.
        let canvas = cx
            .arena()
            .relations()
            .parent(entity, CHILD)
            .filter(|&parent| cx.arena().get_by_id(parent).is_ok_and(picture::is_picture));
        if let Some(canvas) = canvas {
            self.activate(&cx.world.arena, canvas);
            cx.request(ShellRequest::Open(me_id()));
            return;
        }
        // Any other picture becomes a layered picture whose layer is that
        // very entity, and Sue Paint opens on it.
        let name = cx.arena().get_by_id(entity).map_or_else(
            |_| tr!("picture"),
            |found| {
                Path::new(found.name()).file_stem().map_or_else(
                    || found.name().to_owned(),
                    |stem| stem.to_string_lossy().into_owned(),
                )
            },
        );
        // Gray and float pixels cannot be painted on as they are. The
        // canvas gets a copy it can paint on, and the picture itself stays as it
        // was: nothing of it is lost, and Save asks where to write.
        let copy = cx.arena().get_by_id(entity).ok().and_then(|found| {
            let raster = found.component(ComponentKind::RasterTile2D)?.as_raster()?;
            (raster.format() != PixelFormat::Rgba8).then(|| {
                let source = found.meta(sue_io::meta::SOURCE).map(str::to_owned);
                (to_rgba(raster), source)
            })
        });
        if let Some((rgba, source)) = copy {
            let (width, height) = (rgba.width(), rgba.height());
            if width > doc::MAX_SIDE || height > doc::MAX_SIDE {
                cx.fail(tr!(
                    "picture-must-most-pixels-side",
                    MAX_SIDE = doc::MAX_SIDE
                ));
                return;
            }
            let mut image = Entity::empty(name.clone(), class::IMAGE)
                .with_property(picture::WIDTH, i64::from(width))
                .with_property(picture::HEIGHT, i64::from(height))
                .with_property(picture::DPI, 72.0);
            if rgba.is_deep() {
                image = image.with_property(picture::DEPTH, 16_i64);
            }
            if let Some(source) = source {
                image = image.with_meta(sue_io::meta::SOURCE, source);
            }
            let picture_id = image.id();
            let layer = Entity::new(name.clone(), rgba).with_class(class::LAYER);
            let layer_id = layer.id();
            let edit = Batch::new(tr!("open-in-sue-paint", name = name.as_str()))
                .then(SpawnEntity::new(image))
                .then(
                    SpawnEntity::new(layer).with_relation(
                        Relation::new(picture_id, CHILD, layer_id)
                            .ordered(sue_core::OrderKey::default()),
                    ),
                );
            self.start_work(cx, |paint, cx| {
                if Self::apply(cx, edit) {
                    paint.activate(&cx.world.arena, picture_id);
                    paint.saved_at.insert(picture_id, cx.history.cursor());
                    cx.request(ShellRequest::Open(me_id()));
                }
            });
            return;
        }
        match doc::adopt(cx.arena(), entity, &name) {
            Ok((edit, picture)) => self.start_work(cx, |paint, cx| {
                if Self::apply(cx, edit) {
                    paint.activate(&cx.world.arena, picture);
                    paint.came_from_picture(cx, entity, picture);
                    cx.request(ShellRequest::Open(me_id()));
                }
            }),
            Err(error) => cx.fail(error),
        }
    }

    fn picked(&mut self, pick: &FilePick, path: &Path, cx: &mut AppletContext<'_>) {
        self.engine_before_edit(cx);
        if matches!(
            pick.purpose.as_str(),
            "open" | "import" | "layer" | "place-image"
        ) && cx.view.page.as_ref().map(AppletId::as_str) != Some(ID)
        {
            cx.request(ShellRequest::Open(me_id()));
        }
        let recorded = cx.history.len();
        let unkeyed = self.unkeyed_cels(&cx.world.arena);
        self.take_picked(pick, path, cx);
        // A picture that came in as a layer of an animation folder
        // shows on its timeline at once.
        self.cel_new_layers(cx, unkeyed.as_deref(), recorded);
    }

    fn start_sample(&self) -> Option<sue_wm::StartSample> {
        Some(crate::starter::EXAMPLES[0].sample())
    }

    fn start_samples(&self) -> Vec<sue_wm::StartSample> {
        crate::starter::EXAMPLES
            .iter()
            .map(crate::starter::Example::sample)
            .collect()
    }

    fn templates(&self) -> Vec<sue_wm::FileTemplate> {
        use sue_wm::icons::Icon;
        let mut templates: Vec<sue_wm::FileTemplate> = crate::dialogs::new_presets()
            .for_target(crate::dialogs::NEW_PRESET_TARGET)
            // The sizes for pixel art stand in the New dialog only.
            .filter(|preset| preset.values.get(crate::dialogs::PIXEL).is_none())
            .map(|preset| {
                // Short labels fit the wheel's wedges.
                let (label, icon) = match preset.name.as_str() {
                    name if name == tr!("print-a4-350-dpi") => (tr!("print-a4"), Some(Icon::Print)),
                    name if name == tr!("screen-full-hd") => (tr!("full-hd"), Some(Icon::Picture)),
                    name if name == tr!("transparent-sprite") => {
                        (tr!("sprite"), Some(Icon::ViewGridSmall))
                    }
                    name if name == tr!("webtoon-800-x-12800") => {
                        (tr!("webtoon"), Some(Icon::DocWebtoon))
                    }
                    name if name == tr!("square-post") => {
                        (name.to_owned(), Some(Icon::MaterialImage))
                    }
                    name if name == tr!("illustration") => {
                        (name.to_owned(), Some(Icon::DocIllustration))
                    }
                    name if name == tr!("profile-picture") => {
                        (name.to_owned(), Some(Icon::DocPortrait))
                    }
                    name if name == tr!("banner") => (name.to_owned(), Some(Icon::Aspect)),
                    name if name == tr!("wallpaper") => (name.to_owned(), Some(Icon::Fullscreen)),
                    name if name == tr!("phone-wallpaper") => (name.to_owned(), Some(Icon::Page)),
                    name => (name.to_owned(), None),
                };
                let mut template = sue_wm::FileTemplate::new(tr!("picture"), label, &preset.name);
                template.icon = icon;
                template.touch_default = preset.name == tr!("illustration");
                let dimension = |key: &str| preset.values.get(key)?.as_i64()?.try_into().ok();
                template.canvas = dimension("width")
                    .zip(dimension("height"))
                    .map(|(w, h)| [w, h]);
                template
            })
            .collect();
        // Keep the still-picture shortcut and make the animation form
        // directly reachable beside the other quick canvas choices.
        let mut animation =
            sue_wm::FileTemplate::new(tr!("picture"), tr!("animation"), "animation");
        animation.canvas = Some([1920, 1080]);
        animation.icon = Some(Icon::DocAnimation);
        templates.insert(3.min(templates.len()), animation);
        let mut world = sue_wm::FileTemplate::new(tr!("picture"), tr!("world-model-name"), "world");
        world.canvas = Some(WORLD_SIZE);
        world.icon = Some(Icon::Cube);
        templates.insert(1.min(templates.len()), world);
        let mut endless =
            sue_wm::FileTemplate::new(tr!("picture"), tr!("endless-canvas"), "endless");
        endless.canvas = Some(crate::canvas::endless::place::SIZE);
        endless.detail = Some(tr!("endless-canvas-size"));
        endless.icon = Some(Icon::DocEndless);
        templates.insert(1.min(templates.len()), endless);
        templates.push(sue_wm::FileTemplate::new(
            tr!("picture"),
            tr!("custom-ellipsis"),
            "custom",
        ));
        templates
    }

    fn create(&mut self, key: &str, cx: &mut AppletContext<'_>) {
        self.engine_before_edit(cx);
        if let Some(example) = crate::starter::example(key) {
            if !example.open(self, cx) {
                return;
            }
        } else if key == "world" {
            self.start_work(cx, Self::start_world);
        } else if key == "endless" {
            self.new_endless(cx);
        } else if key == "animation" {
            let mut dialog = NewDialog::new(&NewPicture::default());
            dialog.choose(crate::dialogs::Project::Animation);
            self.dialog = Some(Dialog::New(dialog));
        } else if key == "custom" {
            self.dialog = Some(Dialog::New(self.new_dialog()));
        } else {
            let library = crate::dialogs::new_presets();
            let Some(preset) = library.get(crate::dialogs::NEW_PRESET_TARGET, key) else {
                return;
            };
            let mut dialog = NewDialog::new(&NewPicture::default());
            dialog.apply_preset(preset);
            let mut spec = dialog.spec();
            spec.name = preset.name.clone();
            self.start_work(cx, |paint, cx| paint.make_picture(cx, &spec));
        }
        // Then into Sue Paint.
        cx.request(ShellRequest::Open(me_id()));
    }

    fn tick(&mut self, cx: &mut AppletContext<'_>) -> sue_wm::Tick {
        if cx.view.page.as_ref().map(AppletId::as_str) != Some(ID) {
            self.shown = false;
            // A tap sent at START must never undo a drawing on return.
            self.companion_unlink();
            self.pause_storyboard(cx);
            // An edit still being worked out is kept when it is there.
            if self.has_later() {
                self.poll_later(cx);
            } else {
                self.settle(cx);
            }
        }
        // The command palette shows the keys Settings has, read again
        // only when the settings changed.
        let revision = cx.rice().revision();
        if self.palette_keys.0 != Some(revision) {
            let keys = crate::commands::registry()
                .palette(cx.rice())
                .into_iter()
                .map(|entry| (entry.command, entry.hint))
                .collect();
            self.palette_keys = (Some(revision), keys);
        }
        // Batch Convert Pictures goes on while its dialog is closed and
        // Sue Paint is not shown.
        self.poll_batch(cx);
        // So do the exports running in the background: each says how it
        // went when it ends.
        self.poll_exports(cx);
        let queue = self.poll_queue(cx);
        sue_wm::Tick {
            wake: (self
                .files
                .batch
                .as_ref()
                .is_some_and(sue_wm::job_list::JobList::busy)
                || self.exports.busy()
                || self.has_later()
                || queue)
                .then(|| cx.view.now + std::time::Duration::from_millis(100)),
            ..sue_wm::Tick::default()
        }
    }

    fn holds_preview(&self) -> bool {
        self.dragging_3d()
            || self.quick_shown.is_some()
            || self.gpu_preview.is_some()
            || self.later_shows_preview()
            || self.is_sweeping()
            || matches!(
                &self.dialog,
                Some(crate::dialogs::Dialog::Filter(filter)) if filter.dirty
            )
    }

    fn settle(&mut self, cx: &mut AppletContext<'_>) {
        Self::settle(self, cx);
    }

    fn finish_edits(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_later(cx);
    }

    fn before_input(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        self.guard_later(ctx, egui::LayerId::background(), cx);
    }

    fn before_history(&mut self, cx: &mut AppletContext<'_>, redo: bool) -> bool {
        if self.endless_give_up(cx) {
            // What was under way is what there was to take back.
            return true;
        }
        self.finish_sweeping(cx);
        self.engine_before_edit(cx);
        self.settle_transform(cx);
        self.step_open(cx, redo)
    }

    fn before_leaving_history(&mut self, cx: &mut AppletContext<'_>) {
        self.finish_sweeping(cx);
        self.keep_left_behind(cx);
    }

    fn captures_keys(&self) -> bool {
        // A dialog, a stroke or words being typed own the keys, so the
        // global undo cannot pull pixels from under a preview, a pen or a
        // caret.
        self.dialog.is_some()
            || self.finding_tool_setting()
            || self.gesture.is_some()
            || self.dragging_3d()
            || self.typing.is_some()
            || self.files.dialog_open()
    }

    fn commands(&self) -> Vec<PaletteEntry> {
        // The palette says where in the menus each one is, in the
        // language in use now, with the keys Settings has (the default
        // keys until the first tick has read them).
        let mut entries = crate::commands::registry().palette(&sue_rice::RiceSchema::new());
        let places = crate::menus::places(&crate::menus::menus());
        for entry in &mut entries {
            if let Some(place) = places.get(&entry.command) {
                entry.group.clone_from(place);
            }
            if let Some(hint) = self.palette_keys.1.get(&entry.command) {
                entry.hint.clone_from(hint);
            }
        }
        entries
    }

    fn command_keys(&self, name: &str) -> Option<String> {
        let (command, _) = crate::commands::registry().find(name)?;
        Some(match self.palette_keys.1.get(name) {
            Some(keys) => keys.clone(),
            // The first tick has not read the settings yet.
            None => command
                .default_chords()
                .first()
                .map(|chord| chord.to_string())
                .unwrap_or_default(),
        })
    }

    fn command_ready(&self, name: &str, facts: &sue_wm::Facts<'_>) -> bool {
        self.state(name, facts).enabled
    }

    fn command(&mut self, name: &str, cx: &mut AppletContext<'_>) -> bool {
        if !crate::commands::registry().has(name) {
            return false;
        }
        if cx.view.page.as_ref().map(AppletId::as_str) != Some(ID) {
            cx.request(ShellRequest::Open(me_id()));
        }
        self.sync_docs(&cx.world.arena);
        self.run(name, cx);
        true
    }

    fn navigate(&mut self, target: &str) -> bool {
        if let Some(title) = target.strip_prefix("menu/") {
            return self.menubar.open(&self.menus, title);
        }
        match target {
            "back" if self.new_canvas.category.is_some() => {
                self.new_canvas.category = None;
                true
            }
            "dialog/new" => {
                self.dialog = Some(Dialog::New(NewDialog::new(&NewPicture::default())));
                true
            }
            "dialog/pages" => {
                // The Page Manager is a view of the canvas area now.
                self.dialog = None;
                self.page_view = Some(crate::pages::PageView::default());
                true
            }
            "dialog/binding" => {
                self.dialog = Some(Dialog::Pages(crate::dialogs::PagesDialog::at(0)));
                true
            }
            "dialog/pressure" => {
                // A sample of someone's drawing, so the pad shows lines.
                let mut pressure = PressureDialog::new(self.pen_curve);
                let line: Vec<(egui::Vec2, f32)> = (0..120)
                    .map(|step| {
                        let t = step as f32 / 119.0;
                        let force = (t * std::f32::consts::PI).sin() * 0.55 + 0.05;
                        (vec2(20.0 + t * 480.0, 75.0 + (t * 9.0).sin() * 40.0), force)
                    })
                    .collect();
                pressure.raw = line.iter().map(|(_, force)| *force).collect();
                pressure.lines.push(line);
                self.dialog = Some(Dialog::Pressure(pressure));
                true
            }
            detail if detail.starts_with("detail/") => self.detail_navigate(detail),
            bar if bar.starts_with("bar/") => self.bar_navigate(bar),
            extras if extras.starts_with("extras/") => self.extras_navigate(extras),
            page if page.starts_with("new-canvas") => self.new_canvas.navigate(page),
            // A palette's menu: `dock/menu/<palette key>`; `dock/menu` alone
            // closes it.
            menu if menu.starts_with("dock/menu") => {
                use sue_wm::dock::DockPanel;
                let key = menu.strip_prefix("dock/menu/").unwrap_or("");
                self.dock.menu = crate::dock::Palette::named(key);
                self.dock.popped = None;
                if let Some(palette) = self.dock.menu {
                    self.dock.choose(palette);
                }
                true
            }
            // A palette floating over the canvas, `dock/float/<palette
            // key>`, and rolled up to its header, `dock/roll/<key>`.
            float if float.starts_with("dock/float/") => {
                use sue_wm::dock::DockPanel;
                let Some(palette) = crate::dock::Palette::named(&float["dock/float/".len()..])
                else {
                    return false;
                };
                self.dock.float(palette, egui::pos2(480.0, 160.0));
                true
            }
            // A palette docked by the same moves a drop makes:
            // `dock/put/<key>/<place>`, the place `left`, `left-wide` (a
            // column two tool buttons wide), `top`, `bottom`,
            // `above/<key>` or `tab/<key>`.
            put if put.starts_with("dock/put/") => {
                use sue_wm::dock::{DockPanel, Side, Target};
                let mut parts = put["dock/put/".len()..].splitn(3, '/');
                let (Some(palette), Some(place)) = (
                    parts.next().and_then(crate::dock::Palette::named),
                    parts.next(),
                ) else {
                    return false;
                };
                let anchor = parts.next().and_then(crate::dock::Palette::named);
                let target = match (place, anchor) {
                    ("left" | "left-wide", _) => Target::Column {
                        side: Side::Left,
                        beside: None,
                    },
                    ("top", _) => Target::Top,
                    ("bottom", _) => Target::Bottom,
                    ("above", Some(anchor)) => Target::Beside {
                        anchor,
                        after: false,
                    },
                    ("tab", Some(anchor)) => Target::Join {
                        anchor,
                        before: false,
                    },
                    _ => return false,
                };
                self.dock.put(palette, target);
                if place == "bottom" {
                    self.dock.row_folded = [false; 2];
                }
                if place == "left-wide" {
                    let wide = 2.0 * sue_wm::ui::TOOL_BUTTON + sue_wm::ui::Space::P8.pt();
                    let at = self.dock.left.len().saturating_sub(1);
                    self.dock.set_column_width(Side::Left, at, wide);
                }
                true
            }
            roll if roll.starts_with("dock/roll/") => {
                use sue_wm::dock::DockPanel;
                let Some(palette) = crate::dock::Palette::named(&roll["dock/roll/".len()..]) else {
                    return false;
                };
                self.roll(palette, true);
                true
            }
            // A palette's tab: `tab/<palette>/<index>`.
            tab if tab.starts_with("tab/") => {
                let mut parts = tab["tab/".len()..].split('/');
                let (Some(palette), Some(Ok(index))) =
                    (parts.next(), parts.next().map(str::parse::<u8>))
                else {
                    return false;
                };
                // In the dock every tab is a palette of its own: it shows.
                use crate::dock::Palette;
                let own = match (palette, index) {
                    ("tool", 1) => Some(Palette::ToolProperty),
                    ("tool", 2) => Some(Palette::BrushGrid),
                    ("layer", 1) => Some(Palette::LayerProperty),
                    ("layer", 2) => Some(Palette::History),
                    ("layer", 3) => Some(Palette::Cels),
                    ("navigator", 1) => Some(Palette::SubView),
                    ("color", 1) => Some(Palette::ColorSlider),
                    ("color", 2) => Some(Palette::Intermediate),
                    ("color", 3) => Some(Palette::Approximate),
                    ("color", 4) => Some(Palette::Ramp),
                    _ => None,
                };
                if let Some(own) = own.filter(|_| self.sheet.is_none()) {
                    self.show_palette(own);
                    return true;
                }
                match palette {
                    "tool" => self.tool_tab = index,
                    "layer" => self.layer_tab = index,
                    "navigator" => self.nav_tab = index,
                    "color" => self.color_tab = index,
                    _ => return false,
                }
                true
            }
            "sheet/more" => {
                self.sheet = Some(crate::phone::Sheet::More);
                true
            }
            "sheet/pens" => {
                self.sheet = Some(crate::phone::Sheet::Pens);
                true
            }
            "sheet/close" => {
                self.sheet = None;
                self.touch.hide_keys();
                true
            }
            "sheet/palettes" => {
                self.sheet = Some(crate::phone::Sheet::Palettes);
                true
            }
            "sheet/menu" => {
                self.sheet = Some(crate::phone::Sheet::Menu);
                true
            }
            "keys/open" => {
                self.touch.bar = crate::studio_mode::KeyBar::Pinned;
                true
            }
            "keys/peek" => {
                self.touch.bar = crate::studio_mode::KeyBar::Peek;
                true
            }
            "keys/left" => {
                self.touch.edge = crate::studio_mode::Edge::Left;
                true
            }
            "keys/right" => {
                self.touch.edge = crate::studio_mode::Edge::Right;
                true
            }
            "sheet/tools" => {
                self.sheet = Some(crate::phone::Sheet::Tools);
                true
            }
            "sheet/color" => {
                self.sheet = Some(crate::phone::Sheet::Color);
                true
            }
            "sheet/tool-settings" => {
                self.sheet = Some(crate::phone::Sheet::ToolSettings);
                true
            }
            "sheet/layers" => {
                self.sheet = Some(crate::phone::Sheet::Layers);
                true
            }
            // Export Timelapse in a wide shape (the snapshot tour).
            "dialog/timelapse-wide" => {
                if let Some(Dialog::Timelapse(dialog)) = self.dialog.as_mut() {
                    dialog.export.aspect = crate::timelapse::Aspect::Wide;
                }
                true
            }
            // Add to Queue in an export dialog (the snapshot tour).
            "dialog/add-to-queue" => {
                self.dialog = None;
                self.anim_ui.pending.queue = true;
                true
            }
            "dialog/close" => {
                self.dialog = None;
                self.save_ask = None;
                self.page_view = None;
                self.tool_palettes.naming = None;
                self.files.close();
                self.menubar.close();
                true
            }
            _ => false,
        }
    }

    /// A canvas in a window of its own (see `canvas/window.rs`).
    fn view_ui(&mut self, view: &str, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        self.canvas_window_ui(view, ui, cx);
    }

    /// The window of a canvas closed: the canvas goes back in the tabs.
    fn view_closed(&mut self, view: &str, cx: &mut AppletContext<'_>) {
        self.canvas_window_closed(view, cx);
    }
}

impl SuePaint {
    /// Carries out a file the system's dialog picked for Sue Paint.
    fn take_picked(&mut self, pick: &FilePick, path: &Path, cx: &mut AppletContext<'_>) {
        if pick.purpose == "comic-pages" {
            self.start_comic(cx, pick.chosen(path));
            return;
        }
        // Several pictures chosen at once: as layers of this canvas they
        // ask what they become; opened, each is a canvas.
        if !pick.also.is_empty() && matches!(pick.purpose.as_str(), "open" | "layer") {
            let files = pick.chosen(path);
            if files.iter().any(|file| has_extension(file, &["cmc"])) {
                cx.fail(tr!("open-comic-one"));
            } else if files.iter().any(|file| has_extension(file, &["sue"])) {
                cx.fail(tr!("open-one-project"));
            } else if pick.purpose == "layer" {
                self.ask_import_many(cx, files);
            } else {
                for file in &files {
                    self.open_picked(cx, file, false);
                }
            }
            return;
        }
        if self.bar_picked(&pick.purpose, path, cx)
            || self.auto_picked(&pick.purpose, path, cx)
            || self.bank_picked(&pick.purpose, path, cx)
        {
            return;
        }
        // Batch Convert Pictures' files and output folder.
        if self.batch_picked(cx, &pick.purpose, path) {
            return;
        }
        match pick.purpose.as_str() {
            super::notes::SEND => self.send_review(cx, path),
            // The runtime hands over the one project file asked for in
            // `opens_file`: a review copy, wherever it was let go.
            "import" if has_extension(path, &["sue"]) => {
                self.take_canvas_drop(path);
                self.take_review(cx, path);
            }
            "photoshop-copy" => self.photoshop_picked(cx, path),
            "press-profile" => self.pick_press_profile(path, cx),
            "new-from-movie" => self.new_from_movie(path, cx),
            "open" if has_extension(path, &[crate::materials::pack::EXTENSION]) => {
                self.review_material_pack(cx, path)
            }
            "open" => self.open_picked(cx, path, false),
            // A picture dropped on a canvas becomes its layer.
            "import" if has_extension(path, &["cmc"]) => {
                self.take_canvas_drop(path);
                self.start_comic(cx, vec![path.to_path_buf()]);
            }
            "import" if self.take_canvas_drop(path) => {
                // Several dropped together ask what they become.
                if self.dropped_together() {
                    self.add_to_import_many(cx, path);
                } else if let Some(at) = self.chrome.landing {
                    self.open_dropped_at(cx, path, at);
                } else {
                    let at = self.placement_point(cx, None, self.viewport);
                    self.open_picked_at(cx, path, true, at);
                }
            }
            "place-image" => {
                let at = self.placement_point(cx, None, self.viewport);
                if pick.also.is_empty() {
                    self.open_picked_at(cx, path, true, at);
                } else {
                    self.ask_place_many(cx, pick.chosen(path), at);
                }
            }
            // A file opened anywhere in Sue that Sue Paint takes itself
            // (see `opens_file`).
            "import" => self.take_file(cx, path),
            "layer" => {
                let at = self.placement_point(cx, None, self.viewport);
                self.open_picked_at(cx, path, true, at);
            }
            "import-layers" if pick.also.is_empty() => self.open_picked(cx, path, true),
            "import-layers" => self.import_layers(cx, pick.chosen(path)),
            "file-object" => self.make_file_object(cx, path),
            "batch-import" => self.batch_import(cx, path),
            "workspace-import" | "workspace-export" => {
                self.workspace_file_picked(cx, path, pick.purpose == "workspace-import");
            }
            "story-text" => self.import_text(cx, path),
            "story-script-import" | "story-script-export" => {
                self.story_script_picked(cx, &pick.purpose, path)
            }
            "brush-import" => self.import_brushes(cx, path),
            "add-font" => self.add_fonts(cx, &pick.chosen(path)),
            "material-import" => self.review_material_pack(cx, path),
            "material-export" => self.write_material_pack(cx, path),
            "brush-export" => self.write_brush_set(cx, path),
            "tool-layout" => self.import_tool_layout(cx, path),
            "batch" => self.export_canvases(cx, path),
            "import-vector" | "import-movie" | "import-pattern" => {
                self.import_file(cx, pick.purpose.as_str(), path)
            }
            "export" => {
                if let Some(bytes) = self.pending_export.take() {
                    self.write_export(cx, path, &bytes, false);
                }
            }
            "endless-view" => self.endless_export_picked(cx, path),
            "endless-movie" => self.zoom_movie_picked(cx, path),
            "save-as"
                if pick
                    .project_document
                    .is_some_and(|id| Some(id) != self.picture()) =>
            {
                cx.fail(sue_lang::text("wm", "that-is-gone"));
            }
            "save-as" => self.save_as_to(cx, path),
            "duplicate-clip" => self.duplicate_clip_to(cx, path),
            "story-pages" => self.export_pages(cx, path),
            "story-fanzine" => self.export_fanzine(cx, path),
            "book-pdf" => self.export_book(cx, path, false),
            "book-epub" => self.export_book(cx, path, true),
            "anim-gif" => self.export_animation(cx, path, true),
            "anim-movie" => self.export_movie(cx, path),
            "anim-cuts" => self.cuts_folder(cx, path),
            "webtoon" => self.export_webtoon(cx, path),
            "vectors" => self.export_vectors(cx, path),
            "model-textures" => self.export_model_textures(cx, path),
            "layer-comps" => self.export_comps(cx, path),
            "exposure-sheet-out" => self.export_exposure_sheet(cx, path, pick),
            "light-table-file" => self.light_table_file(cx, path),
            "figure-bvh" => self.bvh_picked(cx, path),
            "pose-scanner" => self.scan(cx, path, false),
            "hand-scanner" => self.scan(cx, path, true),
            "exposure-sheet-in" => self.import_exposure_sheet(cx, path),
            "sprite-sheet-in" => self.sheet_picked(cx, path),
            "anim-sprites" => self.export_sheet(cx, path),
            "anim-cels" => self.export_cels(cx, path, pick.folders),
            "timelapse" => self.export_timelapse(cx, path),
            "anim-sequence" => self.export_animation(cx, path, false),
            "subview" => self.add_reference(path, cx),
            "model3d" => self.import_3d(cx, path),
            "node-picture" => self.read_node_picture(cx, path),
            "anim-audio" => self.import_audio(cx, path),
            "anim-sound" => self.write_audio(cx, path),
            "anim-motion-read" => self.import_motion(cx, path),
            "anim-motion-write" => self.export_motion(cx, path),
            "anim-board-pdf" => self.write_board(cx, path, false),
            "anim-board-movie" => self.write_board(cx, path, true),
            "anim-cut-write" => self.write_cut(cx, path),
            "anim-cut-read" => self.read_cut(cx, path),
            "colorset-import" => self.import_color_set(cx, path),
            "colorset-export" => self.export_color_set(cx, path),
            _ => {}
        }
    }
}

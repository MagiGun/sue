//! Sue Paint's dialogs: New (a canvas from presets, paper sizes and
//! units), the filter dialogs with a live preview, and the shortcut list.
//! One file per family; this one holds the open dialog, what it ends
//! with, the host that draws it, and the pieces the families share.
//!
//! The host is Sue's one dialog host (`sue_wm::ui::Dialog`): a title,
//! the body, and a footer whose buttons stand in Sue's one order. A
//! dialog is as tall as what it holds, up to the screen (it scrolls past
//! that), and as wide as its [`Width`] says, never wider than the screen.
//! Each dialog says what it needs in [`Dialog::look`]; there is no table
//! of fixed sizes.

mod actor_timing;
mod anim;
pub(crate) mod assets;
mod avatar;
mod between;
mod brush_install;
mod canvas;
mod color;
mod color_pins;
mod colorize;
mod command_bar;
mod comps;
mod fill;
pub(crate) mod filter;
mod frame;
mod frame_rate;
pub mod hand_scanner;
mod limb;
mod lines_tones;
mod material_pack;
mod modifiers;
mod new;
mod pattern;
pub(crate) mod poses;
mod preflight;
pub(crate) use preflight::Preflight;
mod pressure;
mod recover_lettering;
mod register;
mod scene_snapshot;
mod settings;
mod shading;
mod story;
mod text;
mod timelapse;
mod timeline_fx;
mod views;
pub(crate) mod webtoon;

use egui::{Response, Ui, vec2};
use sue_core::EntityId;
use sue_wm::ui::{Answer, Density, DialogHost, Space, TextRole, Tip, tooltip};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest, Theme};

use crate::canvas::endless::places::PlacesDialog;
use crate::filters::Filter;
use crate::studio::SuePaint;

pub(crate) use anim::AnimDialog;
use anim::{onion_ui, timeline_ui};
use canvas::{
    canvas_properties_ui, canvas_ui, convert_ui, grid_ui, perspective_ui, print_ui, proof_ui,
    resolution_ui, shape_3d_ui,
};
use colorize::colorize_ui;
use fill::{gamut_ui, select_by_ui};
use frame::frame_ui;
use lines_tones::lines_tones_ui;
use modifiers::modifiers_ui;
use pressure::pressure_ui;
pub(crate) use register::RegisterForm;
use settings::{shortcuts_ui, workspace_ui};
use story::{page_settings_ui, story_info_ui};
use text::text_ui;

pub(crate) use crate::gradient_bar::GradientLibrary;
pub(crate) use canvas::radios;
pub(crate) use canvas::{
    CanvasDialog, CanvasProperties, ConvertDialog, PerspectiveDialog, ResolutionDialog,
};
pub(crate) use color::{ColorDialog, ColorTarget, cmyk_of, rgb_of_cmyk};
pub(crate) use colorize::ColorizeDialog;
pub(crate) use command_bar::{BarDialog, BarTarget};
pub(crate) use comps::CompsDialog;
pub(crate) use fill::{AdvancedFill, target_label};
pub(crate) use filter::FilterDialog;
pub(crate) use lines_tones::LinesTonesDialog;
pub(crate) use modifiers::ModifiersDialog;
#[cfg(test)]
pub(crate) use new::SIZES;
pub(crate) use new::{CanvasPreset, NEW_PRESET_TARGET, NewDialog, PIXEL, Project, new_presets};
pub(crate) use pressure::{DEFAULT_PEN_PRESSURE, PEN_PRESSURE, PressureDialog};
#[cfg(test)]
pub(crate) use settings::GESTURES;
pub(crate) use story::{PageSettings, PagesDialog, StoryEditor, StoryInfo};
pub(crate) use timelapse::TimelapseDialog;

/// An open dialog.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant, reason = "one dialog is open at a time")]
pub(crate) enum Dialog {
    /// Edit, Advanced Fill (its settings live on the studio).
    AdvancedFill,
    AutoPreview(Box<crate::panels::auto_action::preview::Preview>),
    New(NewDialog),
    Filter(FilterDialog),
    Shortcuts,
    Pressure(PressureDialog),
    Pages(PagesDialog),
    /// Export All Pages (Clip Studio Paint EX).
    ExportPages(Box<crate::pages::batch::ExportPages>),
    /// Fanzine Printing Data: the pages of a story for a printer.
    Fanzine(Box<crate::pages::fanzine::Fanzine>),
    /// Layer Comps (Clip Studio Paint EX).
    Comps(CompsDialog),
    /// The views kept of an endless canvas.
    Places(PlacesDialog),
    /// The exposure sheet (Clip Studio Paint EX).
    Exposure,
    Frame(crate::comic::FrameSpec),
    /// Several pictures came in at once: what they become.
    ImportMany(crate::studio::import_many::ImportMany),
    /// OpenEXR with light above white: how much of it to keep.
    OpenExr(Box<crate::studio::OpenExrQuestion>),
    BrushInstall(Box<crate::brush_rows::share::Package>),
    MaterialPack(Box<material_pack::Review>),
    /// Review all selected files, including selections hidden by a search.
    RemoveMaterials(crate::materials::removal::Removal),
    RecoverLettering(Box<crate::clip_io::lettering::Preview>),
    Canvas(CanvasDialog),
    Resolution(ResolutionDialog),
    /// The Text tool's words: the text layer they go to (new if `None`).
    Text(Option<EntityId>, crate::lettering::Lettering),
    /// A correction layer's settings, shown live: the layer, the
    /// correction, its setting when the dialog opened, and whether the
    /// layer was just made (Cancel takes it away again).
    Correction(EntityId, Filter, String, bool),
    /// Create Perspective Ruler: how many vanishing points, and whether
    /// the ruler gets a new layer of its own.
    Perspective(PerspectiveDialog),
    /// Onion Skin Settings.
    Onion(crate::anim::Onion),
    /// Export Timelapse: the video's size, length and shape, and its
    /// preview.
    Timelapse(Box<TimelapseDialog>),
    /// Register Material, Image: its name, tags, place and settings.
    Material(register::RegisterForm),
    /// A repeating tile, new or reopened from Layer Property.
    Pattern(pattern::PatternDialog),
    /// Register Material, Template: its name.
    Template(String),
    /// View, Webtoon Display Settings.
    WebtoonDisplay(assets::WebtoonDisplay),
    /// Expand with round corners (0), Shrink (1), Blur the border of (2),
    /// Outline (3) or Expand with square corners (4) the selection, by
    /// pixels.
    SelectBy(u8, f32),
    /// Select Color Gamut: the tolerance and whether it looks at every
    /// layer.
    Gamut(f32, bool),
    /// Export Webtoon, including a scrollable reader and file boundaries.
    Webtoon(Box<webtoon::Webtoon>),
    /// Edit Timeline: frames a second and length in frames.
    Timeline(sue_core::Rate, u32),
    /// New 3D Layer: which of Sue Paint's shapes.
    Shape3D(usize),
    /// Register Workspace: its name, and whether it keeps the order of the
    /// tools.
    Workspace(String, bool),
    WorkspaceImport(crate::extras::transfer::Preview),
    /// Manage Workspaces.
    Workspaces,
    /// A page to read: its title and paragraphs.
    Message(String, Vec<String>),
    /// A whole-book report at the pages' original sizes.
    Preflight(Box<preflight::Preflight>),
    /// Print Settings, or Print when set, with optional paper checks.
    Print(
        crate::print::PrintSettings,
        bool,
        Option<Box<preflight::Preflight>>,
    ),
    /// Modifier Key Settings: what the keys, the wheel and the buttons do
    /// on the canvas.
    Modifiers(Box<ModifiersDialog>),
    /// Command Bar Settings, or Quick Access Settings.
    CommandBar(BarDialog),
    /// Canvas Properties.
    CanvasProperties(CanvasProperties),
    /// Color Profile Preview Settings: which profile.
    Proof(crate::studio::proof::ProofSettings),
    /// Change Page Settings.
    PageSettings(PageSettings),
    /// Change Story Information.
    StoryInfo(StoryInfo),
    /// Proofreading drafts, until OK keeps them as one edit.
    StoryEditor(Box<StoryEditor>),
    /// Convert Layer: the layer and what it becomes.
    Convert(ConvertDialog),
    /// File, Manage Fonts: Sue's shared font list.
    Fonts(sue_wm::fonts::FontManager),
    /// Convert to Lines and Tones: its settings and live preview.
    LinesTones(LinesTonesDialog),
    /// Depth-sorted image of selected models, reviewed before committing.
    SceneSnapshot(scene_snapshot::Review),
    /// Preview gestures, partial poses, mirrors or a frame in a motion clip.
    Poses(Box<poses::Library>),
    /// Orbit the selected object from four independent viewpoints.
    Views(Box<views::Inspector>),
    /// Export the view of an endless canvas: how large.
    ViewExport(crate::canvas::endless::export::ViewExport),
    /// A movie of the flight from one place of an endless canvas to
    /// another.
    ZoomMovie(crate::canvas::endless::movie::ZoomMovie),
    /// View, Grid Settings: the picture and its grid as set so far.
    Grid(EntityId, crate::grid::Grid),
    /// Layer, Ruler/Frame, Divide Frame Border Equally.
    DivideFrame(crate::comic::DivideSpec),
    /// Color Settings, Edit Color Sets, and the names of sets and colors.
    Color(ColorDialog),
    /// New Layer, Tone: Simple Tone Settings.
    SimpleTone(crate::panels::SimpleTone),
    /// A dialog of the timeline (New Timeline, the animation exports,
    /// Audio Clip Settings and the rest).
    Anim(Box<AnimDialog>),
    /// Edit, Colorize: the line art, the hint layer and the blur.
    Colorize(ColorizeDialog),
    Shade(Box<shading::Review>),
    /// Paint regions on successive cels using editable color hints.
    ColorPins(Box<color_pins::Review>),
    /// Pose a two-part 2D character rig.
    Limb(Box<limb::Review>),
    /// Bind drawing layers to a 2D performance rig.
    Avatar(Box<avatar::Review>),
    /// Animate an ordered list of image effects.
    TimelineFx(Box<timeline_fx::Form>),
    /// Keep movement or drawing exposure on a local timing grid.
    ActorTiming(Box<actor_timing::Form>),
    /// Review vector strokes or raster guides before inserting drawings.
    Between(between::Drawings),
    Companion,
    /// The Hand Scanner: the camera poses the 3D hand (its camera,
    /// tracker and the pose to go back to live on the studio).
    HandScanner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Open,
    /// The body has shown a validation error. The host's OK and Enter
    /// must leave the form in place, while Cancel still dismisses it.
    Invalid,
    Cancel,
    Ok,
}

/// How wide a dialog is. Its height follows what it holds.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Width {
    /// A question with a field or two.
    Narrow,
    /// A form of a few rows.
    Form,
    /// A form with a picture, a list or two columns.
    Wide,
    /// Room for the New dialog's seven kinds of work, as named tabs.
    Kinds,
    /// Two whole forms side by side, each with its labels and fields.
    Forms,
    /// As wide as a shared component asks.
    Points(f32),
}

impl Width {
    /// The width in points, in steps of the spacing scale: 320, 400,
    /// 520, 624 and 880.
    fn points(self, theme: &Theme) -> f32 {
        let unit = theme.space(Space::P8);
        match self {
            Self::Narrow => unit * 40.0,
            Self::Form => unit * 50.0,
            Self::Wide => unit * 65.0,
            Self::Kinds => unit * 78.0,
            Self::Forms => unit * 110.0,
            Self::Points(points) => points,
        }
    }
}

/// The dialogs whose bodies fill the room they are given, before the
/// screen clamps them: 3D Preview for Binding's book, Modifier Key
/// Settings' rows, and Command Bar Settings' columns (its width, and the
/// room for its lists in units of the largest spacing step).
const BINDING_SIZE: egui::Vec2 = vec2(820.0, 560.0);
const MODIFIERS_SIZE: egui::Vec2 = vec2(600.0, 540.0);
const COMMAND_BAR_SIZE: egui::Vec2 = vec2(780.0, 540.0);
const COMMAND_BAR_ROOM: f32 = 13.0;
/// A unit of [`Look::room`], in steps of 8 points: 40.
const ROOM_UNIT: f32 = 5.0;
/// What a dialog's title and frame took of the fixed sizes dialogs had
/// before the host sized them by what they hold.
const TITLE_ROOM: f32 = 64.0;

/// The buttons in a dialog's footer.
#[derive(Clone, Debug, Default, PartialEq)]
struct Footer {
    accept: Option<String>,
    /// Another way to accept (Add to Queue).
    alternate: Option<String>,
    cancel: Option<String>,
    extra: Option<String>,
    /// Accepting destroys something: focus starts on Cancel.
    danger: bool,
}

impl Footer {
    /// OK and Cancel.
    fn ok_cancel() -> Self {
        Self {
            accept: Some(tr!("ok")),
            cancel: Some(tr!("cancel")),
            ..Self::default()
        }
    }

    /// `label` accepts, alone (Escape and the close button still cancel).
    fn accept_only(label: String) -> Self {
        Self {
            accept: Some(label),
            ..Self::default()
        }
    }

    /// `label` accepts and destroys something; Cancel keeps it.
    fn destroy_cancel(label: String) -> Self {
        Self {
            accept: Some(label),
            cancel: Some(tr!("cancel")),
            danger: true,
            ..Self::default()
        }
    }

    /// Close alone, for a dialog whose changes are made as they happen.
    fn close() -> Self {
        Self {
            cancel: Some(tr!("close")),
            ..Self::default()
        }
    }

    /// None: the body has its own buttons.
    fn none() -> Self {
        Self::default()
    }

    /// The same footer with an extra action at the leading edge.
    fn with_extra(mut self, label: String) -> Self {
        self.extra = Some(label);
        self
    }

    fn is_empty(&self) -> bool {
        self.accept.is_none()
            && self.alternate.is_none()
            && self.cancel.is_none()
            && self.extra.is_none()
    }
}

/// What the host needs to know of a dialog before it draws the body.
struct Look {
    title: String,
    width: Width,
    footer: Footer,
    /// Enter belongs to the body (a text box of several lines, a pad).
    enter_is_the_bodys: bool,
    /// For a body that lays out a list in the room it has: how tall the
    /// room is meant to be. The dialog still follows what it draws.
    room: Option<f32>,
    /// For a body that fills whatever height it is given (a list over a
    /// sample): the height it gets, in points.
    fixed: Option<f32>,
}

impl Look {
    fn new(title: String, width: Width, footer: Footer) -> Self {
        Self {
            title,
            width,
            footer,
            enter_is_the_bodys: false,
            room: None,
            fixed: None,
        }
    }

    /// Gives the body exactly `points` of height.
    fn fixed(mut self, points: f32) -> Self {
        self.fixed = Some(points);
        self
    }

    fn enter_is_the_bodys(mut self) -> Self {
        self.enter_is_the_bodys = true;
        self
    }

    /// `units` of 40 points.
    fn room(mut self, units: f32) -> Self {
        self.room = Some(units);
        self
    }
}

impl Dialog {
    /// The dialog's title, width and footer.
    #[expect(clippy::too_many_lines, reason = "one arm per dialog")]
    fn look(&self) -> Look {
        use Width::{Form, Narrow, Wide};
        let ok = Footer::ok_cancel;
        match self {
            Dialog::New(new) => Look::new(
                tr!("new-2"),
                if new.project.is_comic() || new.project == Project::Animation {
                    Width::Forms
                } else {
                    Width::Kinds
                },
                if new.project == Project::Endless {
                    ok()
                } else {
                    ok().with_extra(tr!("register-preset"))
                },
            ),
            // The gallery keeps one title (and so one window) whatever look
            // is picked.
            Dialog::Filter(FilterDialog {
                filter: Filter::Quick { effect, .. },
                ..
            }) => Look::new(
                if *effect {
                    tr!("quick-effects")
                } else {
                    tr!("quick-filters")
                },
                Wide,
                Footer::none(),
            ),
            Dialog::Filter(filter) => Look::new(
                filter.filter.label(),
                Width::Points(filter::dialog_size(&filter.filter).x),
                Footer::none(),
            ),
            Dialog::Shortcuts => Look::new(tr!("keyboard-shortcuts"), Wide, Footer::none())
                .room(14.0)
                .enter_is_the_bodys(),
            // 3D Preview for Binding: the book fills what it is given and
            // has its own Close.
            Dialog::Pages(_) => Look::new(
                tr!("binding-preview-3d"),
                Width::Points(BINDING_SIZE.x),
                Footer::none(),
            )
            .fixed(BINDING_SIZE.y)
            .enter_is_the_bodys(),
            Dialog::Comps(_) => Look::new(tr!("layer-comps"), Form, Footer::close()),
            Dialog::Places(_) => Look::new(tr!("places"), Form, Footer::close()),
            // A virtual sheet fills its viewport. Give it a definite initial
            // height so its content cannot grow the dialog on every pass.
            Dialog::Exposure => {
                Look::new(tr!("exposure-sheet"), Width::Points(780.), Footer::none())
                    .fixed(560.)
                    .enter_is_the_bodys()
            }
            Dialog::Frame(_) => Look::new(tr!("new-frame-border-folder"), Form, ok()),
            Dialog::RemoveMaterials(_) => Look::new(
                tr!("delete-material"),
                Form,
                Footer::destroy_cancel(tr!("delete")),
            )
            .enter_is_the_bodys(),
            Dialog::MaterialPack(_) => Look::new(
                tr!("pack-review"),
                Form,
                Footer {
                    accept: Some(tr!("pack-add")),
                    ..Footer::ok_cancel()
                },
            )
            .enter_is_the_bodys(),
            Dialog::BrushInstall(_) => Look::new(
                tr!("brush-share-title"),
                Form,
                Footer {
                    accept: Some(tr!("brush-share-install")),
                    ..Footer::ok_cancel()
                },
            ),
            Dialog::RecoverLettering(changes) => Look::new(
                tr!("lettering-original"),
                Form,
                if changes.changes.is_empty() {
                    Footer::close()
                } else {
                    Footer {
                        accept: Some(tr!("lettering-original-apply")),
                        ..Footer::ok_cancel()
                    }
                },
            ),
            Dialog::ImportMany(_) => Look::new(tr!("import-pictures-title"), Form, ok()),
            Dialog::OpenExr(_) => Look::new(tr!("exr-title"), Form, ok()),
            Dialog::Canvas(canvas) if canvas.drawn.is_some() => {
                Look::new(tr!("change-canvas-height"), Narrow, ok())
            }
            Dialog::Canvas(_) => Look::new(tr!("change-canvas-size"), Narrow, ok()),
            Dialog::Resolution(_) => Look::new(tr!("change-image-resolution"), Narrow, ok()),
            Dialog::Text(..) => Look::new(tr!("text"), Wide, ok()).enter_is_the_bodys(),
            Dialog::Perspective(_) => Look::new(tr!("create-perspective-ruler"), Narrow, ok()),
            Dialog::Onion(_) => Look::new(tr!("onion-skin-settings"), Form, ok()),
            Dialog::Timelapse(_) => Look::new(tr!("export-timelapse"), Form, ok()),
            Dialog::Material(_) => Look::new(tr!("register-material"), Form, ok()),
            Dialog::Pattern(form) => Look::new(form.title(), Form, ok()),
            Dialog::Template(_) => Look::new(tr!("register-template"), Form, ok()),
            Dialog::WebtoonDisplay(_) => Look::new(tr!("webtoon-display-settings"), Form, ok()),
            Dialog::ExportPages(_) => Look::new(tr!("export-all-pages"), Form, ok()),
            Dialog::Fanzine(_) => Look::new(tr!("fanzine-title"), Form, ok()),
            // Its two kinds of corners need more room.
            Dialog::SelectBy(0 | 4, _) => Look::new(tr!("expand-selected-area-2"), Form, ok()),
            Dialog::SelectBy(kind, _) => Look::new(
                match kind {
                    1 => tr!("shrink-selected-area-2"),
                    3 => tr!("outline-selection"),
                    _ => tr!("blur-border"),
                },
                Narrow,
                ok(),
            ),
            Dialog::Gamut(..) => Look::new(tr!("select-color-gamut"), Form, ok()),
            Dialog::Webtoon(_) => Look::new(tr!("export-webtoon"), Width::Points(720.0), ok()),
            Dialog::Timeline(..) => Look::new(tr!("change-frame-rate"), Narrow, ok()),
            Dialog::Shape3D(_) => Look::new(tr!("new-3d-layer"), Narrow, ok()),
            Dialog::Workspace(..) => Look::new(tr!("register-workspace"), Form, ok()),
            Dialog::WorkspaceImport(_) => Look::new(
                tr!("workspace-import-title"),
                Form,
                Footer {
                    accept: Some(tr!("import")),
                    ..ok()
                },
            ),
            Dialog::Workspaces => Look::new(tr!("manage-workspaces"), Form, Footer::none()),
            Dialog::Message(title, _) => Look::new(title.clone(), Wide, Footer::close()).room(11.5),
            Dialog::Preflight(_) => Look::new(
                tr!("preflight-title"),
                Width::Points(704.0),
                Footer::accept_only(tr!("close")),
            ),
            Dialog::Print(_, true, _) => Look::new(tr!("print"), Width::Points(688.0), ok()),
            Dialog::Print(_, false, _) => {
                Look::new(tr!("print-settings"), Width::Points(688.0), ok())
            }
            // Its rows fill the dialog down to Reset and the note.
            Dialog::Modifiers(_) => Look::new(
                tr!("modifier-key-settings"),
                Width::Points(MODIFIERS_SIZE.x),
                ok(),
            )
            .fixed(MODIFIERS_SIZE.y),
            Dialog::AdvancedFill => Look::new(tr!("advanced-fill"), Wide, ok()),
            Dialog::AutoPreview(preview) => Look::new(
                tr!("auto-preview-title"),
                Wide,
                Footer {
                    accept: preview.apply_caption(),
                    alternate: None,
                    cancel: Some(tr!("cancel")),
                    extra: preview.can_save().then(|| tr!("auto-preview-save")),
                    danger: false,
                },
            ),
            Dialog::CommandBar(bar) => Look::new(
                bar.title(),
                Width::Points(COMMAND_BAR_SIZE.x),
                Footer::none(),
            )
            .room(COMMAND_BAR_ROOM)
            .enter_is_the_bodys(),
            Dialog::CanvasProperties(_) => Look::new(tr!("canvas-properties"), Form, ok()),
            Dialog::Proof(_) => Look::new(tr!("color-profile-preview-settings"), Form, ok()),
            Dialog::PageSettings(_) => Look::new(tr!("change-page-settings"), Form, ok()),
            Dialog::StoryInfo(_) => Look::new(tr!("change-story-information"), Form, ok()),
            Dialog::StoryEditor(_) => Look::new(tr!("story-editor"), Width::Forms, ok())
                .room(9.5)
                .enter_is_the_bodys(),
            Dialog::Convert(_) => Look::new(tr!("convert-layer"), Form, ok()),
            Dialog::LinesTones(dialog) if dialog.is_3d() => {
                Look::new(tr!("lt-3d-title"), Width::Forms, ok())
            }
            Dialog::LinesTones(_) => Look::new(tr!("convert-to-lines-and-tones"), Wide, ok()),
            Dialog::Views(inspector) => Look::new(
                tr!("views-3d-title"),
                Width::Points(820.0),
                inspector.footer(),
            )
            .fixed(548.0),
            Dialog::Poses(library) => {
                Look::new(library.title(), Width::Points(860.), library.footer()).fixed(522.)
            }
            Dialog::SceneSnapshot(review) => {
                Look::new(tr!("scene-snapshot"), Form, review.footer())
            }
            Dialog::ViewExport(_) => Look::new(
                tr!("endless-export"),
                Narrow,
                Footer {
                    accept: Some(tr!("export")),
                    ..ok()
                },
            ),
            Dialog::ZoomMovie(_) => Look::new(
                tr!("zoom-movie"),
                Narrow,
                Footer {
                    accept: Some(tr!("export")),
                    ..ok()
                },
            ),
            Dialog::Grid(..) => Look::new(tr!("grid-settings"), Narrow, ok()),
            // These draw their own buttons.
            Dialog::DivideFrame(_) => {
                Look::new(tr!("divide-frame-border-equally"), Form, Footer::none())
            }
            Dialog::Color(color) => {
                let (title, size) = color.title_and_size();
                let footer = match color {
                    // Its changes are made as they happen: Close keeps
                    // the name typed too.
                    ColorDialog::EditSets(..) => Footer::accept_only(tr!("close")),
                    ColorDialog::DeleteSet(..) => Footer::destroy_cancel(tr!("delete")),
                    _ => ok(),
                };
                let look = Look::new(title, Width::Points(size.x), footer);
                // Edit Color Sets lays its list out in the room it is
                // given: it gets its old height, less the title.
                if matches!(color, ColorDialog::EditSets(..)) {
                    look.fixed(size.y - TITLE_ROOM)
                } else {
                    look
                }
            }
            Dialog::SimpleTone(_) => Look::new(
                tr!("simple-tone-settings"),
                Width::Points(crate::panels::SIMPLE_TONE_SIZE.x),
                Footer::ok_cancel(),
            ),
            Dialog::Anim(dialog) => Look::new(
                dialog.title(),
                Width::Points(dialog.size().x),
                match &**dialog {
                    AnimDialog::StopTimelapse(..) => Footer::none(),
                    AnimDialog::CutExport(_) => Footer {
                        accept: Some(tr!("export")),
                        ..Footer::ok_cancel()
                    },
                    AnimDialog::CutReview(review) if review.changes() => Footer {
                        accept: Some(tr!("cut-apply")),
                        ..Footer::ok_cancel()
                    },
                    AnimDialog::CutReview(_) => Footer::close(),
                    AnimDialog::Cuts(_) => Footer {
                        accept: Some(tr!("add-to-queue")),
                        ..Footer::ok_cancel()
                    },
                    AnimDialog::CutsReplace(_) => Footer::destroy_cancel(tr!("cuts-queue-replace")),
                    AnimDialog::GoToFrame(_) => Footer {
                        accept: Some(tr!("go-to-frame-go")),
                        ..Footer::ok_cancel()
                    },
                    AnimDialog::Movie(..)
                    | AnimDialog::Sequence(_)
                    | AnimDialog::Animated(_)
                    | AnimDialog::Sprites(..) => Footer {
                        accept: Some(tr!("export")),
                        alternate: crate::studio::queue::offered().then(|| tr!("add-to-queue")),
                        ..Footer::ok_cancel()
                    },
                    _ => ok(),
                },
            ),
            Dialog::Fonts(_) => Look::new(
                tr!("manage-fonts"),
                Width::Points(sue_wm::fonts::MANAGE_WIDTH),
                Footer::none(),
            )
            .enter_is_the_bodys(),
            Dialog::Companion => {
                Look::new(tr!("companion-title"), Form, Footer::close()).enter_is_the_bodys()
            }
            Dialog::Between(review) => {
                Look::new(tr!("between-title"), Width::Points(820.), review.footer()).fixed(520.)
            }
            Dialog::ActorTiming(_) => Look::new(
                tr!("actor-timing-title"),
                Width::Points(530.),
                Footer::ok_cancel(),
            )
            .fixed(412.),
            Dialog::TimelineFx(_) => Look::new(
                tr!("timeline-fx-title"),
                Width::Points(610.),
                Footer::ok_cancel(),
            )
            .fixed(562.),
            Dialog::Avatar(review) => {
                Look::new(tr!("avatar-rig"), Width::Points(900.), review.footer())
                    .fixed(584.)
                    .enter_is_the_bodys()
            }
            Dialog::Limb(review) => {
                Look::new(tr!("limb-title"), Width::Points(840.), review.footer()).fixed(560.)
            }
            Dialog::ColorPins(review) => Look::new(
                tr!("color-pins-title"),
                Width::Points(884.),
                review.footer(),
            )
            .fixed(606.),
            Dialog::Shade(review) => Look::new(tr!("shade-title"), Form, review.footer()),
            Dialog::Colorize(_) => Look::new(tr!("colorize"), Form, Footer::none()),
            Dialog::HandScanner => Look::new(tr!("hand-scanner-title"), Wide, ok()),
            // Its body draws its own OK and Cancel, by its preview.
            Dialog::Correction(_, filter, ..) => Look::new(
                filter.label(),
                Width::Points(filter::correction_size(filter).x),
                Footer::none(),
            ),
            Dialog::Pressure(_) => Look::new(
                tr!("adjust-pen-pressure"),
                Wide,
                ok().with_extra(tr!("reset-to-default")),
            )
            .enter_is_the_bodys(),
        }
    }
}

impl SuePaint {
    /// Draws the open dialog, if any, over the studio.
    pub(crate) fn dialog_ui(
        &mut self,
        ctx: &egui::Context,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        self.save_ask_ui(ctx, cx, theme);
        self.check_storyboard_owner(cx);
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let look = dialog.look();
        let width = look.width.points(theme);
        let room = vec2(
            width,
            look.room.map_or(f32::INFINITY, |units| {
                units * ROOM_UNIT * theme.space(Space::P8)
            }),
        );
        let mut change_keys = false;
        // A window of its own where the system gives Sue more than one,
        // as Clip Studio Paint's dialogs: it can be moved anywhere,
        // outside Sue's window too.
        let mut host = sue_wm::ui::Dialog::new(
            ("sue-paint-dialog", look.title.as_str()),
            &look.title,
            theme,
        )
        // Keep tablet calibration in reach of the main tablet stream.
        // Show cel settings over the canvas, even when a separate export
        // window would come up behind the working window.
        .host(
            if matches!(dialog, Dialog::Pressure(_) | Dialog::Avatar(_) | Dialog::Limb(_) | Dialog::Between(_) | Dialog::ColorPins(_) | Dialog::TimelineFx(_) | Dialog::ActorTiming(_))
                || matches!(&dialog, Dialog::Anim(anim) if matches!(**anim, AnimDialog::Cels(_) | AnimDialog::GoToFrame(_) | AnimDialog::Camera(_)))
            {
                DialogHost::Embedded
            } else {
                DialogHost::Window
            },
        )
        .width(width)
        // Moved by its title bar and sized from its edges; it opens where
        // it was last left, at the size it was made.
        .resizable();
        if let Some(label) = &look.footer.accept {
            host = host.accept(label.clone());
        }
        if let Dialog::Between(review) = &dialog {
            host = host.accept_enabled(review.can_apply());
        }
        if let Dialog::ActorTiming(form) = &dialog {
            host = host.accept_enabled(form.can_apply());
        }
        if let Dialog::Avatar(review) = &dialog {
            host = host.accept_enabled(review.can_apply());
        }
        if let Dialog::Limb(review) = &dialog {
            host = host.accept_enabled(review.can_apply());
        }
        if let Dialog::ColorPins(review) = &dialog {
            host = host.accept_enabled(review.can_apply());
        }
        if let Dialog::Anim(anim) = &dialog {
            match anim.as_ref() {
                AnimDialog::GoToFrame(form) => host = host.accept_enabled(form.valid()),
                AnimDialog::Camera(form) => host = host.accept_enabled(form.valid()),
                _ => {}
            }
        }
        if let Dialog::MaterialPack(review) = &dialog {
            host = host.accept_enabled(review.has_selection());
        }
        if let Some(label) = &look.footer.alternate {
            host = host.alternate(label.clone());
        }
        if let Some(label) = &look.footer.extra {
            host = host.extra(label.clone());
        }
        if let Some(label) = &look.footer.cancel {
            host = host.cancel_as(label.clone());
        }
        if let Some(points) = look.fixed {
            // Never taller than the window less the dialog's own frame.
            let screen = ctx.content_rect();
            let room = screen.height() - theme.space(Space::P48) * 4.0;
            let height = if matches!(
                dialog,
                Dialog::Poses(_)
                    | Dialog::Views(_)
                    | Dialog::Avatar(_)
                    | Dialog::Limb(_)
                    | Dialog::ActorTiming(_)
                    | Dialog::TimelineFx(_)
                    | Dialog::Between(_)
                    | Dialog::ColorPins(_)
                    | Dialog::Exposure
            ) && screen.width().min(screen.height()) < 640.
            {
                // Keep both the gallery and the confirmation row in reach
                // when the phone turns sideways. Ask the host for its actual
                // touch margins and footer height, including wrapped buttons.
                (screen.height() - host.chrome_height(ctx) - theme.space(Space::P16)).min(740.)
            } else {
                points.min(room)
            };
            host = host.height(height.max(theme.space(Space::P48)));
        }
        if look.enter_is_the_bodys {
            host = host.enter_is_the_bodys();
        }
        if look.footer.danger {
            host = host.danger();
        }
        if matches!(dialog, Dialog::Canvas(_)) {
            // Change Canvas Size's box is dragged on the canvas while it
            // is open: the canvas stays in reach.
            host = host.modeless();
        }
        if look.footer.is_empty() {
            host = host.own_buttons();
        }
        let shown = host.show(ctx, |ui| {
            self.dialog_body(ui, &mut dialog, cx, theme, room, &mut change_keys)
        });
        let mut outcome = shown.inner;
        match shown.answer {
            Some(Answer::Accept | Answer::Alternate) if outcome == Outcome::Invalid => {}
            Some(answer @ (Answer::Accept | Answer::Alternate)) => {
                // Read by the export whose file is picked next.
                self.anim_ui.pending.queue = answer == Answer::Alternate;
                outcome = Outcome::Ok;
            }
            Some(Answer::Cancel) => outcome = Outcome::Cancel,
            Some(Answer::Extra) => {
                self.dialog_extra(cx, &mut dialog);
                outcome = Outcome::Open;
            }
            None => {}
        }
        // A dialog whose body has its own buttons still takes Enter as
        // OK when nothing holds the keys.
        if outcome == Outcome::Open
            && shown.answer.is_none()
            && look.footer.is_empty()
            && !look.enter_is_the_bodys
            && !ctx.text_edit_focused()
            && ctx.memory(|memory| memory.focused().is_none())
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
        {
            outcome = Outcome::Ok;
        }
        if change_keys {
            cx.request(sue_wm::ShellRequest::OpenSettings(Some(
                "keymaps".to_owned(),
            )));
        }
        match outcome {
            Outcome::Open | Outcome::Invalid => self.keep_open(ctx, cx, dialog),
            Outcome::Ok => self.dialog_ok(cx, dialog),
            Outcome::Cancel => self.dialog_cancel(cx, dialog),
        }
        self.sync_storyboard_sound(cx);
    }

    /// The open dialog's body: one function per kind of dialog, each
    /// answering whether the dialog stays open, is kept or is cancelled.
    /// `room` is the width the body has and, for a body that lays out a
    /// list, the height meant for it.
    fn dialog_body(
        &mut self,
        ui: &mut Ui,
        dialog: &mut Dialog,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
        room: egui::Vec2,
        change_keys: &mut bool,
    ) -> Outcome {
        match dialog {
            Dialog::New(new) => self.new_dialog_ui(ui, new, cx, theme),
            Dialog::AdvancedFill => self.advanced_fill_dialog_ui(ui, theme),
            Dialog::AutoPreview(preview) => {
                preview.show(ui, theme, &cx.world.arena);
                Outcome::Open
            }
            Dialog::Filter(filter) => self.filter_dialog_ui(ui, filter, cx, theme),
            Dialog::Pressure(pressure) => pressure_ui(ui, pressure, theme),
            Dialog::Pages(preview) => self.binding_ui(ui, preview, cx, theme),
            Dialog::Comps(comps) => self.comps_ui(ui, comps, cx, theme),
            Dialog::Places(places) => self.places_ui(ui, places, cx, theme),
            Dialog::Exposure => self.exposure_ui(ui, cx, theme),
            Dialog::Frame(frame) => frame_ui(ui, frame, theme),
            Dialog::RemoveMaterials(entries) => material_pack::review_removal(ui, theme, entries),
            Dialog::MaterialPack(review) => review.body(ui, theme),
            Dialog::BrushInstall(package) => brush_install::body(ui, package, theme),
            Dialog::RecoverLettering(preview) => recover_lettering::body(ui, preview, theme),
            Dialog::ImportMany(many) => crate::studio::import_many::import_many_ui(ui, many, theme),
            Dialog::OpenExr(question) => question.show(ui, theme),
            Dialog::Text(_, lettering) => text_ui(ui, lettering, self.main, self.sub, theme),
            Dialog::Onion(onion) => onion_ui(ui, onion, theme),
            Dialog::SelectBy(kind, amount) => select_by_ui(ui, kind, amount, theme),
            Dialog::Workspace(name, tools) => workspace_ui(ui, name, tools, theme),
            Dialog::WorkspaceImport(preview) => {
                preview.show(ui, theme);
                Outcome::Open
            }
            Dialog::Workspaces => self.workspaces_ui(ui, cx, theme),
            Dialog::Preflight(report) => report.show(self, ui, cx, theme),
            Dialog::Print(settings, printing, report) => {
                print_ui(self, ui, settings, *printing, cx, theme, report)
            }
            Dialog::Modifiers(chosen) => modifiers_ui(ui, chosen, theme),
            Dialog::CommandBar(bar) => self.command_bar_ui(ui, bar, cx, room, theme),
            Dialog::PageSettings(settings) => page_settings_ui(ui, settings, theme),
            Dialog::StoryInfo(info) => story_info_ui(ui, info, theme),
            Dialog::StoryEditor(editor) => self.story_editor_ui(ui, editor, cx, room, theme),
            Dialog::Proof(profile) => proof_ui(ui, profile, cx, theme),
            Dialog::CanvasProperties(props) => canvas_properties_ui(ui, props, theme),
            Dialog::Convert(convert) => convert_ui(ui, convert, theme),
            Dialog::LinesTones(lines) => lines_tones_ui(ui, lines, theme),
            Dialog::Poses(library) => library.show(ui, theme),
            Dialog::Views(inspector) => inspector.show(ui, theme),
            Dialog::SceneSnapshot(review) => review.show(ui, theme),
            Dialog::ViewExport(export) => export.show(ui, theme),
            Dialog::ZoomMovie(movie) => movie.show(ui, theme),
            Dialog::Grid(_, grid) => grid_ui(ui, grid, theme),
            Dialog::Message(_, paragraphs) => message_ui(ui, paragraphs, room, theme),
            Dialog::Gamut(tolerance, all) => gamut_ui(ui, tolerance, all, theme),
            Dialog::Webtoon(form) => form.show(ui, cx, theme),
            Dialog::ExportPages(form) => form.show(ui, theme),
            Dialog::Fanzine(form) => form.show(ui, &cx.world.arena, theme),
            Dialog::DivideFrame(spec) => crate::comic::divide_frame_ui(ui, spec, theme),
            Dialog::Timeline(rate, length) => timeline_ui(ui, rate, length, theme),
            Dialog::Shape3D(kind) => shape_3d_ui(ui, kind, theme),
            Dialog::Material(form) => register::register_ui(ui, form, theme),
            Dialog::Pattern(form) => form.show(ui, theme),
            Dialog::Template(name) => assets::template_ui(ui, name, theme),
            Dialog::WebtoonDisplay(display) => assets::webtoon_display_ui(ui, display, theme),
            Dialog::Timelapse(dialog) => dialog.ui(ui, theme),
            Dialog::Perspective(perspective) => perspective_ui(ui, perspective, theme),
            Dialog::Correction(_, filter, ..) => self.correction_dialog_ui(ui, filter, cx, theme),
            Dialog::Companion => self.companion_panel(ui, cx, theme),
            Dialog::Between(review) => review.show(ui, theme, &cx.world.arena),
            Dialog::ActorTiming(form) => form.ui(ui, theme, &cx.world.arena),
            Dialog::TimelineFx(form) => form.ui(ui, theme, &cx.world.arena),
            Dialog::Avatar(review) => review.show(ui, theme, cx, self),
            Dialog::Limb(review) => review.show(ui, theme, &cx.world.arena),
            Dialog::ColorPins(review) => review.show(ui, theme, &cx.world.arena),
            Dialog::Shade(review) => review.show(ui, theme),
            Dialog::Colorize(colorize) => colorize_ui(ui, colorize, theme),
            Dialog::HandScanner => self.hand_scanner_ui(ui, cx, theme),
            Dialog::Canvas(canvas) => canvas_ui(ui, canvas, theme),
            Dialog::Resolution(resolution) => resolution_ui(ui, resolution, theme),
            Dialog::Shortcuts => shortcuts_ui(ui, cx, room, change_keys, theme),
            Dialog::SimpleTone(tone) => Self::simple_tone_ui(ui, tone, theme),
            Dialog::Anim(dialog) => dialog.ui(ui, theme, &cx.world.arena),
            Dialog::Color(color) => self.color_dialog_ui(ui, color, theme),
            Dialog::Fonts(manager) => match sue_wm::fonts::manage_ui(ui, manager, theme) {
                sue_wm::fonts::Manage::Close => Outcome::Ok,
                sue_wm::fonts::Manage::Open => Outcome::Open,
                sue_wm::fonts::Manage::Add => {
                    cx.request(ShellRequest::PickFile(
                        FilePick::open(
                            Some(crate::studio::me_id()),
                            "add-font",
                            &tr!("add-font-title"),
                        )
                        .types(vec![FileType::new(
                            &tr!("font-files"),
                            crate::studio::FONTS,
                        )])
                        .many(),
                    ));
                    Outcome::Open
                }
            },
        }
    }

    /// What the extra button at the footer's leading edge does: it
    /// changes the dialog and leaves it open.
    fn dialog_extra(&mut self, cx: &mut AppletContext<'_>, dialog: &mut Dialog) {
        match dialog {
            Dialog::New(new) => self.canvas_preset(cx, new, true),
            Dialog::Pressure(pressure) => pressure.reset(),
            Dialog::AutoPreview(preview) => self.save_preview_action(cx, preview),
            _ => {}
        }
    }

    /// Puts back a dialog that stays open; a correction's or a filter's
    /// setting shows live on the canvas meanwhile.
    fn keep_open(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>, dialog: Dialog) {
        if let Dialog::Correction(layer, filter, ..) = &dialog {
            Self::show_correction(cx, *layer, filter);
        }
        let mut dialog = dialog;
        if let Dialog::Filter(filter) = &mut dialog
            && !self.filter_on_gpu(ctx, cx, filter)
        {
            let visible = self.visible_in_layer(&cx.world.arena, filter.offset);
            if filter.show_preview(cx, visible) {
                ctx.request_repaint_after(std::time::Duration::from_millis(15));
            }
        }
        self.dialog = Some(dialog);
    }

    /// What OK (or Enter) does, for each kind of dialog.
    pub(crate) fn dialog_ok(&mut self, cx: &mut AppletContext<'_>, mut dialog: Dialog) {
        if let Dialog::Between(review) = &mut dialog {
            if !self.between_ok(cx, review) {
                self.auto.queue.clear();
                self.dialog = Some(dialog);
            } else {
                self.record_dialog_closed(None);
            }
            return;
        }
        if let Dialog::Avatar(review) = &dialog {
            if !self.avatar_ok(cx, review) {
                self.auto.queue.clear();
                self.dialog = Some(dialog);
            } else {
                self.record_dialog_closed(None);
            }
            return;
        }
        if let Dialog::Limb(review) = &mut dialog {
            if !self.limb_ok(cx, review) {
                self.auto.queue.clear();
                self.dialog = Some(dialog);
            } else {
                self.record_dialog_closed(None);
            }
            return;
        }
        if let Dialog::ColorPins(review) = &mut dialog {
            let applied = self.color_pins_ok(cx, review);
            if !applied {
                self.auto.queue.clear();
                self.dialog = Some(dialog);
            } else {
                self.record_dialog_closed(None);
            }
            return;
        }
        if let Dialog::Shade(review) = &mut dialog {
            if review.started() {
                self.dialog = Some(dialog);
                return;
            }
            let applied = self.shade_ok(cx, review);
            if !applied {
                self.auto.queue.clear();
            }
            self.record_dialog_closed(applied.then_some(&dialog));
            return;
        }
        // An Auto Action being recorded keeps the dialog's settings.
        self.record_dialog_closed(Some(&dialog));
        match dialog {
            Dialog::New(new) => self.new_ok(cx, &new),
            Dialog::AdvancedFill => self.advanced_fill_now(cx),
            Dialog::AutoPreview(preview) => self.apply_preview_action(cx, &preview),
            Dialog::Filter(filter) => self.keep_filter(cx, &filter),
            Dialog::Pressure(pressure) => Self::pressure_ok(cx, &pressure),
            Dialog::Frame(frame) => self.add_frame_layer(cx, frame),
            Dialog::RemoveMaterials(entries) => self.delete_reviewed_materials(cx, &entries),
            Dialog::MaterialPack(review) => self.install_material_pack(cx, &review),
            Dialog::BrushInstall(package) => self.brush_install_ok(cx, &package),
            Dialog::RecoverLettering(preview) => self.recover_lettering_ok(cx, &preview),
            Dialog::ImportMany(many) => self.import_many_ok(cx, &many),
            Dialog::OpenExr(question) => self.openexr_ok(cx, &question),
            Dialog::Text(layer, lettering) => self.put_text(cx, layer, &lettering),
            Dialog::Perspective(perspective) => self.perspective_ok(cx, perspective),
            Dialog::Timelapse(dialog) => self.ask_export_timelapse(cx, dialog.export),
            Dialog::Material(form) => self.register_material(cx, &form),
            Dialog::Pattern(form) => self.pattern_ok(cx, form),
            Dialog::Template(name) => self.register_template(cx, &name),
            Dialog::WebtoonDisplay(display) => self.webtoon_display_ok(cx, display),
            Dialog::SelectBy(3, width) => self.outline_selection(cx, width),
            Dialog::SelectBy(kind, amount) => self.select_by_ok(cx, kind, amount),
            Dialog::Gamut(tolerance, all) => self.select_gamut(cx, tolerance, all),
            Dialog::Workspace(name, tools) => self.workspace_ok(cx, &name, tools),
            Dialog::WorkspaceImport(preview) => self.accept_workspace_file(cx, preview),
            Dialog::Workspaces | Dialog::CommandBar(_) => self.save_extras(cx),
            Dialog::Print(settings, printing, _) => self.print_ok(cx, settings, printing),
            Dialog::Modifiers(chosen) => self.keep_modifier_map(chosen.map, cx),
            Dialog::PageSettings(settings) => self.page_settings_ok(cx, &settings),
            Dialog::StoryInfo(info) => Self::story_info_ok(cx, &info),
            Dialog::StoryEditor(editor) => self.story_editor_ok(cx, editor),
            Dialog::Proof(profile) => self.proof_ok(profile),
            Dialog::CanvasProperties(props) => Self::canvas_properties_ok(cx, &props),
            Dialog::Convert(convert) => self.convert_ok(cx, &convert),
            Dialog::LinesTones(lines) => self.lines_tones_ok(cx, &lines),
            Dialog::Poses(library) => self.use_pose_library(cx, *library),
            Dialog::Views(inspector) => self.use_3d_camera(cx, *inspector),
            Dialog::SceneSnapshot(review) => self.place_scene_snapshot(cx, review),
            Dialog::ViewExport(export) => self.endless_export_ok(cx, &export),
            Dialog::ZoomMovie(movie) => self.zoom_movie_ok(cx, &movie),
            Dialog::Grid(picture, grid) => Self::grid_ok(cx, picture, grid),
            Dialog::Webtoon(form) => self.accept_webtoon(cx, form),
            Dialog::ExportPages(form) => self.export_pages_ok(cx, *form),
            Dialog::Fanzine(form) => self.fanzine_ok(cx, *form),
            Dialog::DivideFrame(spec) => self.divide_frame_ok(cx, &spec),
            Dialog::Shape3D(kind) => self.shape_3d_ok(cx, kind),
            Dialog::Timeline(rate, length) => self.timeline_ok(cx, rate, length),
            Dialog::Onion(onion) => self.onion_ok(cx, &onion),
            Dialog::Correction(layer, filter, before, made) => {
                Self::correction_ok(cx, layer, &filter, &before, made);
            }
            Dialog::Canvas(canvas) => self.canvas_ok(cx, &canvas),
            Dialog::Resolution(resolution) => self.resolution_ok(cx, &resolution),
            Dialog::SimpleTone(tone) => self.simple_tone_ok(cx, &tone),
            Dialog::Anim(dialog) => self.anim_dialog_ok(cx, *dialog),
            Dialog::Color(color) => self.color_dialog_ok(cx, color),
            Dialog::Companion => {
                self.companion_dismiss();
                cx.notify(tr!("companion-on"));
            }
            Dialog::Between(_) => unreachable!("reviewed before recording"),
            Dialog::ActorTiming(form) => self.actor_timing_ok(cx, *form),
            Dialog::TimelineFx(form) => self.timeline_fx_ok(cx, *form),
            Dialog::Avatar(_) | Dialog::Limb(_) => unreachable!("reviewed before recording"),
            Dialog::ColorPins(_) => unreachable!("color pins complete before recording"),
            Dialog::Shade(_) => unreachable!("shade completes before recording"),
            Dialog::Colorize(colorize) => self.colorize_ok(cx, &colorize),
            Dialog::HandScanner => self.hand_scanner_end(cx, true),
            Dialog::Message(..)
            | Dialog::Preflight(_)
            | Dialog::Shortcuts
            | Dialog::Pages(_)
            | Dialog::Comps(_)
            | Dialog::Places(_)
            | Dialog::Exposure
            | Dialog::Fonts(_) => {}
        }
    }

    /// What Cancel (or Escape, or closing its window) does, for each kind
    /// of dialog.
    fn dialog_cancel(&mut self, cx: &mut AppletContext<'_>, dialog: Dialog) {
        // Cancel in a dialog an Auto Action showed stops the action; one
        // being recorded leaves the step that opened it out.
        self.auto.queue.clear();
        self.record_dialog_closed(None);
        match dialog {
            Dialog::Filter(filter) => self.filter_cancel(cx, &filter),
            Dialog::Correction(layer, _, before, made) => {
                Self::correction_cancel(cx, layer, &before, made);
            }
            Dialog::Workspaces | Dialog::CommandBar(_) => self.save_extras(cx),
            Dialog::New(_)
            | Dialog::AdvancedFill
            | Dialog::AutoPreview(_)
            | Dialog::Pressure(_)
            | Dialog::Pages(_)
            | Dialog::Comps(_)
            | Dialog::Places(_)
            | Dialog::Exposure
            | Dialog::Frame(_)
            | Dialog::MaterialPack(_)
            | Dialog::RemoveMaterials(_)
            | Dialog::BrushInstall(_)
            | Dialog::RecoverLettering(_)
            | Dialog::ImportMany(_)
            | Dialog::OpenExr(_)
            | Dialog::Canvas(_)
            | Dialog::Resolution(_)
            | Dialog::Text(..)
            | Dialog::Perspective(_)
            | Dialog::Onion(_)
            | Dialog::Timelapse(_)
            | Dialog::Material(_)
            | Dialog::Pattern(_)
            | Dialog::Template(_)
            | Dialog::WebtoonDisplay(_)
            | Dialog::SelectBy(..)
            | Dialog::Gamut(..)
            | Dialog::Webtoon(..)
            | Dialog::ExportPages(_)
            | Dialog::Fanzine(_)
            | Dialog::Timeline(..)
            | Dialog::Shape3D(_)
            | Dialog::Workspace(..)
            | Dialog::WorkspaceImport(_)
            | Dialog::Message(..)
            | Dialog::Preflight(_)
            | Dialog::Print(..)
            | Dialog::Modifiers(_)
            | Dialog::CanvasProperties(_)
            | Dialog::Proof(_)
            | Dialog::PageSettings(_)
            | Dialog::StoryInfo(_)
            | Dialog::StoryEditor(_)
            | Dialog::Convert(_)
            | Dialog::LinesTones(_)
            | Dialog::Views(_)
            | Dialog::Poses(_)
            | Dialog::SceneSnapshot(_)
            | Dialog::ViewExport(_)
            | Dialog::ZoomMovie(_)
            | Dialog::Grid(..)
            | Dialog::Shortcuts
            | Dialog::Fonts(_)
            | Dialog::DivideFrame(_)
            | Dialog::SimpleTone(_)
            | Dialog::Anim(_)
            | Dialog::Between(_)
            | Dialog::Avatar(_)
            | Dialog::Limb(_)
            | Dialog::ActorTiming(_)
            | Dialog::TimelineFx(_)
            | Dialog::ColorPins(_)
            | Dialog::Shade(_)
            | Dialog::Colorize(_) => {}
            Dialog::Companion => self.companion_dismiss(),
            Dialog::Color(color) => self.color_dialog_cancel(cx, color),
            Dialog::HandScanner => self.hand_scanner_end(cx, false),
        }
    }
}

/// Where a body's OK and Cancel stood. The host now draws them in the
/// dialog's footer, in Sue's one order, for every dialog whose
/// [`Dialog::look`] gives it OK and Cancel; a body that still calls this
/// draws nothing more. The call goes when the body's own file is next
/// edited.
fn ok_cancel(_ui: &mut Ui, _outcome: &mut Outcome) {}

/// A row of buttons standing at the right, as tall as a control: the last
/// one, Cancel in every dialog, is drawn first. A layout that aligns to the
/// bottom would take every point the dialog host offers, and the host makes
/// a dialog as tall as what it holds: such a dialog would grow to the
/// screen's height.
pub(crate) fn button_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let height = Density::of(ui).control_height();
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), height),
        egui::Layout::right_to_left(egui::Align::Center),
        add,
    )
    .inner
}

/// A label as a form row, a tooltip or a field's name shows it: without
/// the colon some of the older labels end with.
pub(crate) fn bare(text: String) -> String {
    let kept = text.trim_end_matches([':', '\u{FF1A}', ' ']);
    if kept.len() == text.len() {
        text
    } else {
        kept.to_owned()
    }
}

/// White print stock and the portion of a page that lands on it.
/// The caller clips to the paper and adds any guides above it.
fn paper_preview(
    painter: &egui::Painter,
    paper: egui::Rect,
    ink: egui::Rect,
    texture: Option<egui::TextureId>,
) {
    painter.rect_filled(paper, egui::CornerRadius::ZERO, egui::Color32::WHITE);
    if let Some(id) = texture {
        picture_preview(painter, ink, id);
    }
}

/// The whole of `texture` at `ink`, in its own colors.
fn picture_preview(painter: &egui::Painter, ink: egui::Rect, texture: egui::TextureId) {
    let uv = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::ONE);
    painter.image(texture, ink, uv, crate::panels::run_button::UNTINTED);
}

/// A muted label before a control.
fn label(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.label(
        egui::RichText::new(text)
            .font(theme.text_font(TextRole::Body))
            .color(theme.text_muted()),
    );
}

/// A line of help under a group of controls, in the caption size.
pub(crate) fn note(ui: &mut Ui, text: &str, theme: &Theme) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .font(theme.text_font(TextRole::Caption))
                .color(theme.text_muted()),
        )
        .wrap(),
    );
}

/// Gives `response` a tooltip with `name`, and with `keys` when a key
/// runs it.
fn tip(response: Response, name: &str, keys: &str, theme: &Theme) -> Response {
    tooltip(response, &Tip::new(name).shortcut(keys), theme)
}

/// The height of one row of controls.
fn row_height(ui: &Ui) -> f32 {
    Density::of(ui).control_height()
}

/// A page to read: its paragraphs, headings and links.
pub(super) fn message_ui(
    ui: &mut Ui,
    paragraphs: &[String],
    room: egui::Vec2,
    theme: &Theme,
) -> Outcome {
    egui::ScrollArea::vertical()
        .max_height(room.y)
        .show(ui, |ui| {
            for paragraph in paragraphs {
                if paragraph.starts_with("https://") {
                    ui.hyperlink(paragraph.as_str());
                } else if let Some(heading) = paragraph.strip_prefix("# ") {
                    ui.add_space(theme.space(Space::P8));
                    ui.label(
                        egui::RichText::new(heading)
                            .font(theme.text_font(TextRole::Body))
                            .color(theme.text)
                            .strong(),
                    );
                } else {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(paragraph.as_str())
                                .font(theme.text_font(TextRole::Body))
                                .color(theme.text),
                        )
                        .wrap(),
                    );
                }
            }
        });
    Outcome::Open
}

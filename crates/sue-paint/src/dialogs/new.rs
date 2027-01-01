//! The New dialog: a canvas from presets, paper sizes and units, the
//! canvas presets someone registers, and each kind of work's own
//! settings (a comic's pages and borders, an animation's output frame
//! and timeline, a moving illustration's frames).

mod layout;

use egui::Ui;
use sue_core::txn::SetProperty;
use sue_core::{Color, EntityId, Preset, PresetLibrary, Properties, Rate, Value};
use sue_wm::icons::Icon;
use sue_wm::ui::{
    Density, FormGrid, Space, Tab, combo, dropdown, form_grid, icon_button, tab_strip, text_field,
};
use sue_wm::{AppletContext, Theme};

use super::canvas::anchor_ui;
use super::fill::{Reads, bare_check, check, number};
use super::{Outcome, bare, label, note, tip};
use crate::anim::MAX_TIMELINE_FRAMES;
use crate::anim::setup::{OutputFrame, Overflow, Settings};
use crate::doc::{self, Edit, NewPicture};
use crate::studio::SuePaint;
use crate::tools::Tool;

/// A length unit of the New dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Px,
    Cm,
    Mm,
    In,
    /// Points, 72 to the inch, as Clip Studio Paint's New offers them.
    Pt,
}

impl Unit {
    const ALL: [Self; 5] = [Self::Px, Self::Cm, Self::Mm, Self::In, Self::Pt];

    fn label(self) -> &'static str {
        match self {
            Self::Px => "px",
            Self::Cm => "cm",
            Self::Mm => "mm",
            Self::In => "in",
            Self::Pt => "pt",
        }
    }

    /// Units per inch (pixels per inch for `Px` come from the resolution).
    fn per_inch(self, dpi: f64) -> f64 {
        match self {
            Self::Px => dpi,
            Self::Cm => 2.54,
            Self::Mm => 25.4,
            Self::In => 1.0,
            Self::Pt => 72.0,
        }
    }

    /// The unit named `label`.
    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|unit| unit.label() == label)
    }
}

/// Paper sizes of the size list: name, pixels and resolution.
pub(crate) const SIZES: [(&str, u32, u32, f64); 11] = [
    ("Custom", 0, 0, 0.0),
    ("A4", 2894, 4093, 350.0),
    ("A5", 2039, 2894, 350.0),
    ("B5", 2508, 3541, 350.0),
    ("US Letter", 2550, 3300, 300.0),
    ("Postcard", 1378, 2039, 350.0),
    ("HD 1280 x 720", 1280, 720, 72.0),
    ("Full HD 1920 x 1080", 1920, 1080, 72.0),
    ("4K 3840 x 2160", 3840, 2160, 72.0),
    ("Square 2048", 2048, 2048, 72.0),
    ("Icon 512", 512, 512, 72.0),
];

/// The operator new-canvas presets belong to.
pub(crate) const NEW_PRESET_TARGET: &str = "paint.new";

/// The built-in new-canvas presets, as backbone presets any feature can
/// read.
pub(crate) fn new_presets() -> PresetLibrary {
    let mut library = PresetLibrary::new();
    for (name, width, height, dpi, paper) in [
        (tr!("illustration"), 1600_i64, 1200_i64, 72.0, true),
        (tr!("print-a4-350-dpi"), 2894, 4093, 350.0, true),
        (tr!("screen-full-hd"), 1920, 1080, 72.0, true),
        (tr!("square-post"), 2048, 2048, 72.0, true),
        (tr!("transparent-sprite"), 512, 512, 72.0, false),
        (tr!("webtoon-800-x-12800"), 800, 12800, 72.0, true),
        (tr!("profile-picture"), 1000, 1000, 72.0, true),
        (tr!("banner"), 1500, 500, 72.0, true),
        (tr!("wallpaper"), 3840, 2160, 72.0, true),
        (tr!("phone-wallpaper"), 1440, 3200, 72.0, true),
    ] {
        library.add(Preset::new(
            name,
            NEW_PRESET_TARGET,
            Properties::new()
                .with("width", width)
                .with("height", height)
                .with("dpi", dpi)
                .with("paper", paper),
        ));
    }
    // Pixel art: clear, and made to start drawing at once.
    for [width, height] in [
        [16_i64, 16],
        [32, 32],
        [64, 64],
        [128, 128],
        [256, 256],
        [320, 180],
    ] {
        library.add(Preset::new(
            tr!("pixel-art-size", width = width, height = height),
            NEW_PRESET_TARGET,
            Properties::new()
                .with("width", width)
                .with("height", height)
                .with("dpi", 72.0)
                .with("paper", false)
                .with(PIXEL, "1".to_owned()),
        ));
    }
    library
}

/// The key of a preset for pixel art: the canvas opens with the pixel
/// grid shown and the Pixel pen in hand.
pub(crate) const PIXEL: &str = "pixel";

/// One of the animation presets of New: an output frame, its resolution,
/// the blank space round it and the frame rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AnimationPreset {
    pub size: [u32; 2],
    pub dpi: u32,
    /// Blank space round the frame: a tenth of each side, or none.
    pub blank: bool,
    pub fps: u32,
}

impl AnimationPreset {
    /// What the list shows.
    pub(crate) fn name(&self) -> String {
        let [width, height] = self.size;
        if self.blank {
            tr!(
                "animation-preset-blank",
                width = width.to_string(),
                height = height.to_string(),
                dpi = self.dpi.to_string()
            )
        } else {
            tr!(
                "animation-preset-plain",
                width = width.to_string(),
                height = height.to_string(),
                dpi = self.dpi.to_string()
            )
        }
    }

    /// The blank space round the frame: top, bottom, left, right.
    pub(crate) fn blank_space(&self) -> [u32; 4] {
        if self.blank {
            let [width, height] = self.size;
            [height / 10, height / 10, width / 10, width / 10]
        } else {
            [0; 4]
        }
    }
}

/// The animation presets of New, as Clip Studio Paint lists them: three
/// screen sizes with blank space round the frame for camera work, and
/// two for phones and posts without.
pub(crate) fn animation_presets() -> [AnimationPreset; 5] {
    let preset = |width, height, dpi, blank, fps| AnimationPreset {
        size: [width, height],
        dpi,
        blank,
        fps,
    };
    [
        preset(720, 540, 144, true, 24),
        preset(1280, 720, 144, true, 24),
        preset(1920, 1080, 192, true, 24),
        preset(1080, 1920, 72, false, 30),
        preset(1080, 1080, 72, false, 30),
    ]
}

/// What a new work is (the New dialog's Project row).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Project {
    /// One picture.
    #[default]
    Illustration,
    /// One tall picture to scroll down (Webtoon).
    Webtoon,
    /// A story of pages.
    Comic,
    /// A story of pages sized for a printed fanzine.
    Fanzine,
    /// A story of pages with every comic setting shown.
    ComicAll,
    /// A picture with a timeline.
    Animation,
    /// A drawing without an edge ([`sue_picture::endless`]).
    Endless,
}

impl Project {
    /// Every project, in the order of Clip Studio Paint's Project row,
    /// Sue's own after them.
    pub(crate) const ALL: [Self; 7] = [
        Self::Illustration,
        Self::Webtoon,
        Self::Comic,
        Self::Fanzine,
        Self::ComicAll,
        Self::Animation,
        Self::Endless,
    ];

    /// Its name on the New dialog's tab: short, so all of them fit a row.
    fn tab(self) -> String {
        match self {
            Self::Fanzine => tr!("new-kind-fanzine"),
            Self::ComicAll => tr!("new-kind-comic-all"),
            Self::Endless => tr!("new-kind-endless"),
            _ => self.label(),
        }
    }

    pub(crate) fn label(self) -> String {
        match self {
            Self::Illustration => tr!("illustration"),
            Self::Webtoon => tr!("webtoon"),
            Self::Comic => tr!("comic"),
            Self::Fanzine => tr!("printing-of-fanzine"),
            Self::ComicAll => tr!("show-all-comic-settings"),
            Self::Animation => tr!("animation"),
            Self::Endless => tr!("endless-canvas"),
        }
    }

    /// A story of pages.
    pub(crate) fn is_comic(self) -> bool {
        matches!(self, Self::Comic | Self::Fanzine | Self::ComicAll)
    }

    /// The name a preset keeps it under.
    fn key(self) -> &'static str {
        match self {
            Self::Illustration => "illustration",
            Self::Webtoon => "webtoon",
            Self::Comic => "comic",
            Self::Fanzine => "fanzine",
            Self::ComicAll => "comic_all",
            Self::Animation => "animation",
            Self::Endless => "endless",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|project| project.key() == key)
    }
}

/// The basic expression color of a new work: what its layers show as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Expression {
    #[default]
    Color,
    Gray,
    Monochrome,
}

impl Expression {
    pub(crate) const ALL: [Self; 3] = [Self::Color, Self::Gray, Self::Monochrome];

    /// Its index in `crate::effects::EXPRESSIONS`, as layers store it.
    pub(crate) fn index(self) -> u8 {
        match self {
            Self::Color => 0,
            Self::Gray => 1,
            Self::Monochrome => 2,
        }
    }

    fn from_index(index: u8) -> Self {
        Self::ALL
            .into_iter()
            .find(|expression| expression.index() == index)
            .unwrap_or_default()
    }

    fn label(self) -> String {
        match self {
            Self::Color => tr!("color-2"),
            Self::Gray => tr!("gray"),
            Self::Monochrome => tr!("monochrome"),
        }
    }
}

/// How the length of an animation is shown and typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TimeUnit {
    /// A count of frames, the first numbered 1.
    #[default]
    Frames,
    /// Seconds and the frames past the last whole second.
    SecondsFrames,
}

/// The picture's property that holds its basic expression color
/// (`Int`, an index of `crate::effects::EXPRESSIONS`): layers made in it
/// later start with it.
pub(crate) const BASIC_EXPRESSION: &str = "paint.expression";
/// Whether a monochrome work draws black (`Bool`).
pub(crate) const MONO_BLACK: &str = "paint.mono.black";
/// Whether a monochrome work draws white (`Bool`).
pub(crate) const MONO_WHITE: &str = "paint.mono.white";
/// The tone frequency a monochrome work's tones start with, in lines an
/// inch (`Float`).
pub(crate) const TONE_FREQUENCY: &str = "paint.tone.frequency";

/// The New dialog's fields.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NewDialog {
    pub project: Project,
    /// Pages of a comic.
    pub pages: u32,
    /// A comic read right to left (manga).
    pub right_bound: bool,
    /// Frames of an animation (its playback time).
    pub frames: u32,
    /// Exact frames per second of an animation.
    pub rate: Rate,
    pub name: String,
    /// The canvas, or for an animation the output frame.
    pub width: u32,
    pub height: u32,
    pub dpi: f64,
    pub unit: Unit,
    /// 16 bits a channel, not 8.
    pub deep: bool,
    pub paper: bool,
    pub paper_color: [u8; 3],
    pub size: usize,
    pub preset: Option<String>,
    /// For pixel art (see [`PIXEL`]).
    pub pixel: bool,
    /// Record timelapse from the start.
    pub timelapse: bool,
    /// Presets made with Register preset.
    pub own: Vec<CanvasPreset>,
    /// Register (true) or Delete (false) the preset shown, once the
    /// dialog can keep it.
    pub preset_action: Option<bool>,
    /// The basic expression color.
    pub expression: Expression,
    /// A monochrome work draws black, white, or both.
    pub mono_black: bool,
    pub mono_white: bool,
    /// The tone frequency of a monochrome work, in lines an inch.
    pub frequency: f64,
    /// An illustration that moves: it gets a timeline.
    pub moving: bool,
    /// A comic's bleed and inner border, in millimeters.
    pub bleed: f64,
    pub inner: f64,
    /// A comic's author and first page number (Show all comic settings).
    pub author: String,
    pub first_page: u32,
    /// An animation's blank space round the output frame: top, bottom,
    /// left, right, in pixels.
    pub blank: [u32; 4],
    /// Show the title-safe area.
    pub title_safe: bool,
    /// The overflow frame, when on: its size and the point of it the
    /// output frame keeps to.
    pub overflow: Option<([u32; 2], u8)>,
    /// How far the output frame is moved from that point, in pixels:
    /// right and down.
    pub overflow_offset: [i32; 2],
    /// The timeline's name, scene, shot and division line.
    pub timeline: String,
    pub scene: u32,
    pub shot: u32,
    pub division: u32,
    pub time_unit: TimeUnit,
    /// Start from a template: its layers go onto the new canvas.
    pub template: bool,
    /// Which of `templates` is chosen.
    pub template_pick: usize,
    /// Every template, by library key and name, as the dialog shows them.
    pub templates: Vec<(String, String)>,
    /// More is open: an animated illustration, the template, Record
    /// timelapse.
    pub more: bool,
}

/// A canvas preset someone registered in the New dialog: its size,
/// resolution and paper, and what else the dialog held when it was
/// registered (the kind of work, the unit, the expression color, an
/// animation's frame and timeline, a comic's pages).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CanvasPreset {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub dpi: f64,
    pub paper: bool,
    /// The rest, as `key=value` pairs in the order they were kept.
    pub more: Vec<(String, String)>,
}

impl CanvasPreset {
    /// One line: name, width, height, dpi and paper, tab separated, then
    /// a `key=value` field for each of the rest. A line from an older
    /// Sue has the first five only and reads the same.
    pub(crate) fn to_line(&self) -> String {
        let mut line = format!(
            "{}\t{}\t{}\t{}\t{}",
            self.name.replace(['\t', '\n'], " "),
            self.width,
            self.height,
            self.dpi,
            u8::from(self.paper)
        );
        for (key, value) in &self.more {
            line.push('\t');
            line.push_str(&format!(
                "{}={}",
                key.replace(['\t', '\n', '='], " "),
                value.replace(['\t', '\n'], " ")
            ));
        }
        line.push('\n');
        line
    }

    /// A preset read back from [`Self::to_line`].
    pub(crate) fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let name = parts.next()?.trim().to_owned();
        let width = parts.next()?.trim().parse().ok()?;
        let height = parts.next()?.trim().parse().ok()?;
        let dpi = parts.next()?.trim().parse().ok()?;
        let paper = parts.next()?.trim() == "1";
        let more = parts
            .filter_map(|part| {
                let (key, value) = part.split_once('=')?;
                Some((key.trim().to_owned(), value.trim().to_owned()))
            })
            .collect();
        (!name.is_empty()).then_some(Self {
            name,
            width,
            height,
            dpi,
            paper,
            more,
        })
    }

    /// As a backbone preset for the New dialog: every field a value.
    pub(crate) fn preset(&self) -> Preset {
        let mut values = Properties::new()
            .with("width", i64::from(self.width))
            .with("height", i64::from(self.height))
            .with("dpi", self.dpi)
            .with("paper", self.paper);
        for (key, value) in &self.more {
            values = values.with(key.as_str(), value.clone());
        }
        Preset::new(self.name.clone(), NEW_PRESET_TARGET, values)
    }
}

impl NewDialog {
    /// Chooses `project`, with the canvas Clip Studio Paint starts it at.
    pub(crate) fn choose(&mut self, project: Project) {
        if project == self.project {
            return;
        }
        self.project = project;
        self.preset = None;
        self.pixel = false;
        self.size = 0;
        let (width, height, dpi, name) = match project {
            Project::Illustration => (1600, 1200, 72.0, tr!("illustration")),
            Project::Webtoon => (690, 20_000, 350.0, tr!("webtoon")),
            // B5 and A5 at 600 and 350 dots an inch.
            Project::Comic | Project::ComicAll => (4299, 6070, 600.0, tr!("comic")),
            Project::Fanzine => (2039, 2894, 350.0, tr!("comic")),
            Project::Animation => (1920, 1080, 72.0, tr!("animation")),
            Project::Endless => {
                let [width, height] = crate::canvas::endless::place::SIZE;
                (width, height, 72.0, tr!("endless-canvas"))
            }
        };
        self.width = width;
        self.height = height;
        self.dpi = dpi;
        self.name = name;
        if project == Project::Fanzine {
            self.pages = 16;
        }
        if project == Project::Animation {
            // The 1920 x 1080 preset with blank space, as an animation
            // starts in Clip Studio Paint, five seconds long.
            self.apply_animation(&animation_presets()[2]);
            self.frames = self.rate.timecode_base() * 5;
        } else {
            self.blank = [0; 4];
            self.overflow = None;
        }
    }

    pub(crate) fn new(spec: &NewPicture) -> Self {
        Self {
            project: Project::Illustration,
            pages: 8,
            right_bound: true,
            frames: 24,
            rate: Rate::FPS_24,
            name: spec.name.clone(),
            width: spec.width,
            height: spec.height,
            dpi: spec.dpi,
            unit: Unit::Px,
            deep: spec.deep,
            paper: spec.paper.is_some(),
            paper_color: spec
                .paper
                .map_or([255, 255, 255], |color| crate::color::bytes(color.rgb)),
            size: 0,
            preset: None,
            timelapse: false,
            own: Vec::new(),
            preset_action: None,
            expression: Expression::Color,
            mono_black: true,
            mono_white: true,
            frequency: 60.0,
            moving: false,
            bleed: 3.0,
            inner: 10.0,
            author: String::new(),
            first_page: 1,
            blank: [0; 4],
            title_safe: false,
            overflow: None,
            overflow_offset: [0, 0],
            timeline: tr!("timeline-1"),
            scene: 1,
            shot: 1,
            division: 6,
            time_unit: TimeUnit::Frames,
            pixel: false,
            template: false,
            template_pick: 0,
            templates: Vec::new(),
            more: false,
        }
    }

    /// The size of the canvas: an animation's output frame with its blank
    /// space (or its overflow frame), else the size typed.
    pub(crate) fn canvas_size(&self) -> [u32; 2] {
        match self.output_frame() {
            Some(frame) => frame.canvas_size(),
            None => [self.width, self.height],
        }
    }

    /// An animation's output frame, as its timeline keeps it.
    pub(crate) fn output_frame(&self) -> Option<OutputFrame> {
        (self.project == Project::Animation).then(|| OutputFrame {
            size: [self.width, self.height],
            blank: self.blank,
            title_safe: self.title_safe,
            overflow: self.overflow.map(|(size, anchor)| Overflow {
                size,
                anchor,
                offset: self.overflow_offset,
            }),
        })
    }

    pub(crate) fn spec(&self) -> NewPicture {
        let [width, height] = self.canvas_size();
        NewPicture {
            name: if self.name.trim().is_empty() {
                tr!("illustration")
            } else {
                self.name.trim().to_owned()
            },
            width: width.clamp(1, doc::MAX_SIDE),
            height: height.clamp(1, doc::MAX_SIDE),
            dpi: self.dpi,
            paper: self.paper.then(|| {
                let [r, g, b] = self.paper_color;
                Color::srgb8(r, g, b)
            }),
            timelapse: self.timelapse,
            deep: self.deep,
        }
    }

    /// Picks an animation preset: its frame, resolution, blank space and
    /// frame rate.
    pub(crate) fn apply_animation(&mut self, preset: &AnimationPreset) {
        [self.width, self.height] = preset.size;
        self.dpi = f64::from(preset.dpi);
        self.blank = preset.blank_space();
        self.rate = Rate::new(preset.fps.max(1), 1);
        self.overflow = None;
        self.pixel = false;
        self.preset = Some(preset.name());
        self.size = 0;
    }

    pub(crate) fn apply_preset(&mut self, preset: &Preset) {
        let int = |key| {
            preset
                .values
                .get(key)
                .and_then(Value::as_i64)
                .and_then(|value| u32::try_from(value).ok())
        };
        let text = |key| preset.values.get(key).and_then(Value::as_str);
        // A preset kept with its kind of work brings it back first, so
        // the rest lands on the right fields.
        if let Some(project) = text("project").and_then(Project::from_key) {
            self.choose(project);
        }
        if let Some(width) = int("width") {
            self.width = width;
        }
        if let Some(height) = int("height") {
            self.height = height;
        }
        if let Some(dpi) = preset.values.f64("dpi") {
            self.dpi = dpi;
        }
        if let Some(paper) = preset.values.get("paper").and_then(Value::as_bool) {
            self.paper = paper;
        }
        let number = |key| text(key).and_then(|value| value.parse::<u32>().ok());
        if let Some(unit) = text("unit").and_then(Unit::from_label) {
            self.unit = unit;
        }
        if let Some(expression) = number("expression") {
            self.expression = Expression::from_index(expression.min(2) as u8);
        }
        if let Some(rate) = text("fps").and_then(preset_rate) {
            self.rate = rate;
        }
        if let Some(frames) = number("frames") {
            self.frames = frames.clamp(1, MAX_TIMELINE_FRAMES);
        }
        if let Some(pages) = number("pages") {
            self.pages = pages.max(1);
        }
        if let Some(blank) = text("blank") {
            let values: Vec<u32> = blank.split(',').filter_map(|v| v.parse().ok()).collect();
            if let [top, bottom, left, right] = values.as_slice() {
                self.blank = [*top, *bottom, *left, *right];
            }
        }
        if let Some(moving) = text("moving") {
            self.moving = moving == "1";
            if self.moving && number("frames").is_some_and(|frames| frames > MAX_TIMELINE_FRAMES) {
                // Keep the limit visible when an old moving preset was too long.
                self.more = true;
            }
        }
        if let Some(color) = text("paper_color")
            .and_then(|hex| u32::from_str_radix(hex.trim_start_matches('#'), 16).ok())
        {
            let [_, r, g, b] = color.to_be_bytes();
            self.paper_color = [r, g, b];
        }
        if let Some(depth) = number("depth") {
            self.deep = depth == 16;
        }
        if let Some(timelapse) = text("timelapse") {
            self.timelapse = timelapse == "1";
        }
        self.pixel = text(PIXEL) == Some("1");
        self.preset = Some(preset.name.clone());
        self.size = 0;
    }

    /// The preset Register preset keeps: the size, resolution and paper,
    /// and the rest of what the dialog holds now.
    pub(crate) fn to_preset(&self, name: String) -> CanvasPreset {
        let mut more = vec![
            ("project".to_owned(), self.project.key().to_owned()),
            ("unit".to_owned(), self.unit.label().to_owned()),
            ("expression".to_owned(), self.expression.index().to_string()),
            (
                "depth".to_owned(),
                if self.deep { "16" } else { "8" }.to_owned(),
            ),
        ];
        if self.project == Project::Animation || self.moving {
            more.push(("fps".to_owned(), self.rate.to_string()));
            more.push((
                "frames".to_owned(),
                self.frames.clamp(1, MAX_TIMELINE_FRAMES).to_string(),
            ));
        }
        if self.project == Project::Animation {
            let [top, bottom, left, right] = self.blank;
            more.push(("blank".to_owned(), format!("{top},{bottom},{left},{right}")));
        }
        if self.moving {
            more.push(("moving".to_owned(), "1".to_owned()));
        }
        if self.pixel {
            more.push((PIXEL.to_owned(), "1".to_owned()));
        }
        if self.project.is_comic() {
            more.push(("pages".to_owned(), self.pages.to_string()));
        }
        // Tip 45: the paper color and Record timelapse are kept too.
        let [r, g, b] = self.paper_color;
        more.push(("paper_color".to_owned(), format!("#{r:02x}{g:02x}{b:02x}")));
        more.push(("timelapse".to_owned(), u8::from(self.timelapse).to_string()));
        CanvasPreset {
            name,
            width: self.width,
            height: self.height,
            dpi: self.dpi,
            paper: self.paper,
            more,
        }
    }
}

impl SuePaint {
    /// Register preset (or, with `register` false, Delete preset) in the
    /// New dialog: what the dialog holds kept by name for next time.
    pub(super) fn canvas_preset(
        &mut self,
        cx: &mut AppletContext<'_>,
        new: &mut NewDialog,
        register: bool,
    ) {
        if register {
            let taken = |name: &str| {
                self.canvas_presets.iter().any(|preset| preset.name == name)
                    || new_presets().get(NEW_PRESET_TARGET, name).is_some()
            };
            let name = (1..)
                .map(|number| {
                    tr!(
                        "canvas-preset-name",
                        width = new.width.to_string(),
                        height = new.height.to_string(),
                        number = number
                    )
                })
                .find(|name| !taken(name))
                .unwrap_or_default();
            self.canvas_presets.push(new.to_preset(name.clone()));
            new.preset = Some(name);
        } else if let Some(name) = new.preset.take() {
            self.canvas_presets.retain(|preset| preset.name != name);
        }
        new.own.clone_from(&self.canvas_presets);
        self.save_extras(cx);
    }
}

/// A length in pixels, edited in `unit`. Returns `true` if it changed.
fn length_field(
    ui: &mut Ui,
    salt: &str,
    pixels: &mut u32,
    unit: Unit,
    dpi: f64,
    name: &str,
    theme: &Theme,
) -> bool {
    let per_inch = unit.per_inch(dpi);
    let suffix = format!(" {}", unit.label());
    let mut value = if unit == Unit::Px {
        f64::from(*pixels)
    } else {
        f64::from(*pixels) / dpi.max(1.0) * per_inch
    };
    let reads = Reads {
        range: 0.0..=f64::from(doc::MAX_SIDE),
        decimals: if unit == Unit::Px { 0 } else { 2 },
        suffix: &suffix,
    };
    if !number(ui, salt, &mut value, &reads, name, theme) {
        return false;
    }
    let typed = if unit == Unit::Px {
        value
    } else {
        value / per_inch * dpi
    };
    *pixels = (typed.round() as u32).clamp(1, doc::MAX_SIDE);
    true
}

/// A whole number in a form row. Returns whether it changed.
fn count_field(
    ui: &mut Ui,
    salt: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: &str,
    name: &str,
    theme: &Theme,
) -> bool {
    let mut typed = f64::from(*value);
    let reads = Reads {
        range: f64::from(*range.start())..=f64::from(*range.end()),
        decimals: 0,
        suffix,
    };
    if number(ui, salt, &mut typed, &reads, name, theme) {
        *value = typed.round() as u32;
        return true;
    }
    false
}

/// The kinds of work, as a row of flat tabs with their names.
fn project_row(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    let names: Vec<String> = Project::ALL.iter().map(|project| project.tab()).collect();
    let tabs: Vec<Tab<'_>> = Project::ALL
        .iter()
        .zip(&names)
        .map(|(project, name)| Tab::new(("sue-paint-new-project", project.key()), name))
        .collect();
    let chosen = Project::ALL
        .iter()
        .position(|project| *project == new.project)
        .unwrap_or(0);
    let label = bare(tr!("project"));
    let per_row = layout::tabs_per_row(ui, &names, theme);
    for (row, group) in tabs.chunks(per_row).enumerate() {
        let offset = row * per_row;
        // A chosen index outside the group leaves that row unselected.
        let local = chosen.checked_sub(offset).unwrap_or(usize::MAX);
        let strip = if per_row == tabs.len() {
            tab_strip("sue-paint-new-project", group, local)
        } else {
            tab_strip(("sue-paint-new-project", row), group, local)
        };
        if let Some(picked) = strip.label(&label).show(ui, theme).chosen {
            new.choose(Project::ALL[offset + picked]);
        }
    }
}

/// The New dialog's body: the kinds of work as tabs, then one form in
/// the order File name, Preset, Width, Height, Resolution, Basic
/// expression color and Paper color, a comic's or an animation's own
/// settings in a column beside it, and under More the rest (an animated
/// illustration, the template, Record timelapse). OK, Cancel and Register
/// preset are in the footer.
pub(super) fn new_ui(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) -> Outcome {
    project_row(ui, new, theme);
    ui.add_space(theme.space(Space::P8));
    let animation = new.project == Project::Animation;
    let details = animation || new.project.is_comic();
    if details && ui.available_width() < 8.0 * Density::of(ui).number_box() {
        // All the project types share the host's vertical scroll on a
        // phone. Wheel scrolling over a list must not change its value.
        sue_wm::ui::input::dropdown_wheel_on_focus(ui, |ui| {
            canvas_form(ui, new, theme);
            ui.add_space(theme.space(Space::P8));
            details_form(ui, new, theme);
        });
    } else if details {
        // A comic's or an animation's own settings stand beside the
        // canvas, so the dialog fits a small window without scrolling.
        // The two forms stand a wide gap apart.
        ui.spacing_mut().item_spacing.x = theme.space(Space::P24);
        ui.columns(2, |columns| {
            let [left, right] = columns else {
                return;
            };
            canvas_form(left, new, theme);
            details_form(right, new, theme);
        });
    } else if layout::compact(ui) {
        sue_wm::ui::input::dropdown_wheel_on_focus(ui, |ui| canvas_form(ui, new, theme));
    } else {
        canvas_form(ui, new, theme);
    }
    Outcome::Open
}

fn details_form(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    if new.project == Project::Animation {
        timeline_ui(ui, new, theme);
    } else if new.project.is_comic() {
        form_grid(ui, "sue-paint-new-comic", theme, |form| {
            comic_ui(form, new, theme);
        });
    }
}

/// The main form: file name, preset, the canvas (an animation's output
/// frame), its expression color and paper, and the size it takes.
fn canvas_form(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    if new.project == Project::Endless {
        return endless_form(ui, new, theme);
    }
    form_grid(ui, "sue-paint-new-canvas", theme, |form| {
        name_row(form, new, theme);
        if layout::compact(form.ui()) {
            layout::compact_preset(form.ui(), new, theme);
            form.row(&bare(tr!("unit")), |ui| unit_list(ui, new, theme));
        } else {
            form.row(&bare(tr!("preset")), |ui| {
                let density = Density::of(ui);
                let gap = ui.spacing().item_spacing.x;
                let list =
                    ui.available_width() - density.icon_button() - density.number_box() - 2. * gap;
                preset_list(ui, new, list.max(0.), false, theme);
                delete_preset(ui, new, theme);
                unit_list(ui, new, theme);
            });
        }
        canvas_ui(form, new, theme);
        let [width, height] = new.canvas_size();
        let pixel = if new.deep { 8.0 } else { 4.0 };
        let size = tr!(
            "x-px-mb-per-layer",
            width = width,
            height = height,
            value = sue_lang::number(
                f64::from(width) * f64::from(height) * pixel / 1_048_576.0,
                1
            )
        );
        form.wide(|ui| note(ui, &size, theme));
        if new.project == Project::Animation {
            blank_space_ui(form, new, theme);
        }
        more_rows(form, new, theme);
    });
}

fn name_row(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    let name = bare(tr!("file-name"));
    form.row(&name, |ui| {
        let response = text_field("sue-paint-new-name", &mut new.name)
            .label(&name)
            .show(ui, theme);
        tip(response, &name, "", theme);
    });
}

/// All there is to say about an endless canvas: it has no size.
fn endless_form(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    form_grid(ui, "sue-paint-new-endless", theme, |form| {
        name_row(form, new, theme);
        form.row(&bare(tr!("paper-color")), |ui| {
            paper_button(ui, new, theme);
        });
        form.wide(|ui| note(ui, &tr!("new-endless-note"), theme));
    });
}

/// More, folded by default: an illustration that moves, the template and
/// Record timelapse.
fn more_rows(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    form.disclosure(&tr!("new-more"), &mut new.more);
    if !new.more {
        return;
    }
    if matches!(new.project, Project::Illustration | Project::Webtoon) {
        moving_ui(form, new, theme);
    }
    if new.project != Project::Animation {
        template_ui(form, new, theme);
    }
    form.wide(|ui| {
        let name = bare(tr!("record-timelapse"));
        check(
            ui,
            "sue-paint-new-timelapse",
            &mut new.timelapse,
            &name,
            "",
            theme,
        );
    });
}

/// The Preset list includes output-frame presets for animation.
fn preset_list(ui: &mut Ui, new: &mut NewDialog, list_width: f32, compact: bool, theme: &Theme) {
    let animation = new.project == Project::Animation;
    let mut presets = new_presets();
    for own in &new.own {
        presets.add(own.preset());
    }
    let mut names = vec![tr!("custom")];
    let anims = if animation {
        animation_presets().to_vec()
    } else {
        Vec::new()
    };
    names.extend(anims.iter().map(AnimationPreset::name));
    let mut library: Vec<Preset> = presets.for_target(NEW_PRESET_TARGET).cloned().collect();
    // People's own come first: they made them to use them.
    library.sort_by_key(|preset| !new.own.iter().any(|own| own.name == preset.name));
    names.extend(library.iter().map(|preset| preset.name.clone()));
    let mut chosen = new
        .preset
        .as_ref()
        .and_then(|shown| names.iter().position(|name| name == shown))
        .unwrap_or(0);
    let name = bare(tr!("preset"));
    if compact {
        // Match stored names before adapting the visible list to its width.
        layout::fit_animation_names(ui, theme, list_width, &anims, &mut names[1..]);
    }
    let response = dropdown("sue-paint-preset", &mut chosen, &names)
        .label(&name)
        .width(list_width)
        .show(ui, theme);
    if tip(response, &name, "", theme).changed() {
        if chosen == 0 {
            new.preset = None;
            new.pixel = false;
        } else if let Some(preset) = anims.get(chosen - 1) {
            new.apply_animation(preset);
        } else if let Some(preset) = library.get(chosen - 1 - anims.len()) {
            new.apply_preset(preset);
        }
    }
}

fn delete_preset(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    // Only user-registered presets can be removed.
    let own = new
        .preset
        .as_ref()
        .is_some_and(|name| new.own.iter().any(|preset| preset.name == *name));
    let delete = if own {
        tr!("delete-preset")
    } else {
        tr!("delete-preset-own-only")
    };
    let response = icon_button("sue-paint-new-delete-preset", Icon::Delete, &delete)
        .enabled(own)
        .show(ui, theme);
    if response.clicked() {
        new.preset_action = Some(false);
    }
}

fn unit_list(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    let unit_width = Density::of(ui).number_box();
    let units: Vec<&str> = Unit::ALL.iter().map(|unit| unit.label()).collect();
    let mut unit = Unit::ALL
        .iter()
        .position(|unit| *unit == new.unit)
        .unwrap_or(0);
    let name = bare(tr!("unit"));
    let response = dropdown("sue-paint-unit", &mut unit, &units)
        .label(&name)
        .width(unit_width)
        .show(ui, theme);
    if tip(response, &name, "", theme).changed() {
        new.unit = Unit::ALL[unit];
    }
}

/// The Canvas group of a picture or a comic: width and height with the
/// paper sizes, resolution, expression color, paper color.
fn canvas_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    size_rows(form, new, theme);
    let name = bare(tr!("basic-expression-color"));
    let colors: Vec<String> = Expression::ALL.iter().map(|e| e.label()).collect();
    if let Some(picked) = layout::selection(
        form,
        &name,
        "sue-paint-color-mode",
        &colors,
        usize::from(new.expression.index()),
        theme,
    ) {
        new.expression = Expression::ALL[picked];
    }
    if new.expression == Expression::Monochrome {
        // Which inks a monochrome work draws, and its tones' lines an
        // inch.
        let above = layout::compact(form.ui());
        layout::row(form, &tr!("mono-drawing-colors"), above, theme, |ui| {
            let row = egui::UiBuilder::new().layout(ui.layout().with_main_wrap(true));
            ui.scope_builder(row, |ui| {
                let black = tr!("mono-black");
                check(
                    ui,
                    "sue-paint-new-mono-black",
                    &mut new.mono_black,
                    &black,
                    "",
                    theme,
                );
                let white = tr!("mono-white");
                check(
                    ui,
                    "sue-paint-new-mono-white",
                    &mut new.mono_white,
                    &white,
                    "",
                    theme,
                );
            });
            if !new.mono_black && !new.mono_white {
                new.mono_black = true;
            }
        });
        let name = tr!("default-tone-frequency");
        form.row(&name, |ui| {
            let lpi = tr!("lpi");
            let reads = Reads {
                range: 5.0..=300.0,
                decimals: 1,
                suffix: &lpi,
            };
            number(
                ui,
                "sue-paint-new-frequency",
                &mut new.frequency,
                &reads,
                &name,
                theme,
            );
        });
    }
    let depths = [tr!("color-depth-8"), tr!("color-depth-16")];
    if let Some(picked) = layout::selection(
        form,
        &tr!("color-depth"),
        "sue-paint-new-depth",
        &depths,
        usize::from(new.deep),
        theme,
    ) {
        new.deep = picked == 1;
    }
    let name = bare(tr!("paper-color"));
    form.row(&name, |ui| {
        bare_check(ui, "sue-paint-new-paper", &mut new.paper, &name, theme);
        ui.add_enabled_ui(new.paper, |ui| {
            if Density::of(ui) == Density::Touch {
                // Leave the checkbox its own hit area beside the color wheel.
                ui.add_space(theme.space(Space::P8));
                ui.spacing_mut().interact_size.y = Density::Touch.control_height();
            }
            paper_button(ui, new, theme);
        });
    });
}

fn paper_button(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    let [r, g, b] = new.paper_color;
    let mut rgba = [r, g, b, 255];
    if sue_wm::color_button(ui, "sue-paint-new-paper-color", &mut rgba, false, theme).changed {
        new.paper_color = [rgba[0], rgba[1], rgba[2]];
    }
}

/// Width, height (with the paper sizes and the swap button) and
/// resolution, as rows of `form`.
fn size_rows(form: &mut sue_wm::ui::FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    let separate = new.project != Project::Animation && layout::compact(form.ui());
    if separate {
        form.row(&tr!("paper-size"), |ui| paper_list(ui, new, theme));
    }
    let name = bare(tr!("width"));
    form.row(&name, |ui| {
        if length_field(
            ui,
            "sue-paint-new-width",
            &mut new.width,
            new.unit,
            new.dpi,
            &name,
            theme,
        ) {
            new.size = 0;
            new.preset = None;
        }
        let swap = tr!("swap-width-and-height");
        if icon_button("sue-paint-new-swap", Icon::Swap, &swap)
            .show(ui, theme)
            .clicked()
        {
            std::mem::swap(&mut new.width, &mut new.height);
            new.size = 0;
        }
        if new.project != Project::Animation && !separate {
            paper_list(ui, new, theme);
        }
    });
    let name = bare(tr!("height"));
    form.row(&name, |ui| {
        if length_field(
            ui,
            "sue-paint-new-height",
            &mut new.height,
            new.unit,
            new.dpi,
            &name,
            theme,
        ) {
            new.size = 0;
            new.preset = None;
        }
    });
    let name = bare(tr!("resolution"));
    form.row(&name, |ui| resolution_combo(ui, &mut new.dpi, &name, theme));
}

fn paper_list(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    let sizes: Vec<String> = SIZES
        .iter()
        .map(|(name, ..)| crate::localize(name))
        .collect();
    let mut size = new.size;
    let label = tr!("paper-size");
    let list = dropdown("sue-paint-size", &mut size, &sizes).label(&label);
    let room = ui.available_width();
    let list = if room < 3. * Density::of(ui).control_height() {
        list.width(room)
    } else {
        list
    };
    let response = list.show(ui, theme);
    if tip(response, &label, "", theme).changed() && size > 0 {
        let (_, width, height, dpi) = SIZES[size];
        new.width = width;
        new.height = height;
        new.dpi = dpi;
        new.size = size;
        new.preset = None;
        new.pixel = false;
    }
}

/// The common resolutions New offers in its Resolution list, in dots per
/// inch.
const COMMON_DPI: [f64; 6] = [72.0, 150.0, 300.0, 350.0, 600.0, 1200.0];

/// Resolution as one control: a field that takes any resolution typed,
/// with a list of the common ones in it.
fn resolution_combo(ui: &mut Ui, dpi: &mut f64, name: &str, theme: &Theme) {
    let unit = tr!("dpi");
    let shown = |value: f64| format!("{value}");
    // What is typed stays as typed while the field has the keyboard; the
    // rest of the time it reads the resolution the canvas gets.
    let typed = egui::Id::unique("sue-paint-new-dpi-typed");
    let mut text = ui
        .data(|data| data.get_temp::<String>(typed))
        .unwrap_or_else(|| shown(*dpi));
    let options: Vec<String> = COMMON_DPI.iter().map(|value| shown(*value)).collect();
    let density = Density::of(ui);
    let response = combo("sue-paint-new-dpi", &mut text, &options)
        .suffix(&unit)
        .label(name)
        .width(density.number_box() + density.control_height())
        .show(ui, theme);
    let response = tip(response, name, "", theme);
    // A pick from the list takes at once; what is typed when typing ends
    // (Enter, Tab or a click elsewhere), as in a number field.
    let picked = response.changed() && options.contains(&text);
    if (picked || response.lost_focus())
        && let Some(value) = sue_wm::ui::input::parse_number(&text, &unit, *dpi)
    {
        *dpi = value.round().clamp(1.0, 2400.0);
    }
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(typed, text));
    } else {
        ui.data_mut(|data| data.remove::<String>(typed));
    }
}

/// A comic's settings: pages, binding, bleed and inner border, and with
/// Show all comic settings its author and first page number.
fn comic_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    form.section(&tr!("comic-settings"));
    let name = bare(tr!("pages"));
    form.row(&name, |ui| {
        count_field(
            ui,
            "sue-paint-new-pages",
            &mut new.pages,
            1..=500,
            "",
            &name,
            theme,
        );
    });
    let name = bare(tr!("binding"));
    let sides = [tr!("right-manga-right-to-left"), tr!("left-left-to-right")];
    if let Some(picked) = layout::selection(
        form,
        &name,
        "sue-paint-new-binding",
        &sides,
        usize::from(!new.right_bound),
        theme,
    ) {
        new.right_bound = picked == 0;
    }
    let mm = tr!("mm");
    let reads = Reads {
        range: 0.0..=50.0,
        decimals: 1,
        suffix: &mm,
    };
    let name = tr!("bleed-width");
    form.row(&name, |ui| {
        number(
            ui,
            "sue-paint-new-bleed",
            &mut new.bleed,
            &reads,
            &name,
            theme,
        );
    });
    let name = bare(tr!("inner-border"));
    form.row(&name, |ui| {
        number(
            ui,
            "sue-paint-new-inner",
            &mut new.inner,
            &reads,
            &name,
            theme,
        );
    });
    if new.project == Project::ComicAll {
        form.section(&tr!("story-information"));
        let name = bare(tr!("author"));
        form.row(&name, |ui| {
            let response = text_field("sue-paint-new-author", &mut new.author)
                .label(&name)
                .show(ui, theme);
            tip(response, &name, "", theme);
        });
        let name = bare(tr!("first-page-number"));
        form.row(&name, |ui| {
            count_field(
                ui,
                "sue-paint-new-first",
                &mut new.first_page,
                0..=9999,
                "",
                &name,
                theme,
            );
        });
    }
}

/// Create moving illustration: an illustration with a timeline, its
/// frame rate and playback time.
fn moving_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    form.wide(|ui| {
        let name = tr!("create-animated-illustration");
        let help = tr!("animated-illustration-hint");
        check(
            ui,
            "sue-paint-new-moving",
            &mut new.moving,
            &name,
            &help,
            theme,
        );
    });
    if new.moving {
        rate_and_time(form, new, theme);
    } else {
        form.wide(|ui| note(ui, &tr!("animated-illustration-hint"), theme));
    }
}

/// Template: a check box and the templates to start from (Sue Paint's
/// frame templates and the ones registered with Edit, Register Material,
/// Template).
fn template_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    let toggle = |ui: &mut Ui, new: &mut NewDialog| {
        let name = tr!("template");
        let help = tr!("new-template-hint");
        check(
            ui,
            "sue-paint-new-template",
            &mut new.template,
            &name,
            &help,
            theme,
        );
    };
    let picker = |ui: &mut Ui, new: &mut NewDialog| {
        ui.add_enabled_ui(new.template && !new.templates.is_empty(), |ui| {
            let names: Vec<String> = new
                .templates
                .iter()
                .map(|(_, name)| crate::localize(name))
                .collect();
            let label = bare(tr!("new-template-pick"));
            let response = dropdown(
                "sue-paint-new-template-pick",
                &mut new.template_pick,
                &names,
            )
            .label(&label)
            .show(ui, theme);
            tip(response, &label, "", theme);
        });
    };
    if layout::compact(form.ui()) {
        form.ui().horizontal(|ui| toggle(ui, new));
        form.ui().horizontal(|ui| picker(ui, new));
    } else {
        form.wide(|ui| {
            toggle(ui, new);
            picker(ui, new);
        });
    }
}

/// Integer presets keep their existing spelling. Fractional presets use
/// Rate's exact numerator/denominator form, independent of the UI language.
fn preset_rate(value: &str) -> Option<Rate> {
    if let Some((n, d)) = value.split_once('/') {
        let n = n.parse::<u32>().ok()?;
        let d = d.parse::<u32>().ok()?;
        return (d != 0 && n >= d && n <= d.saturating_mul(120)).then(|| Rate::new(n, d));
    }
    Some(Rate::new(value.parse::<u32>().ok()?.clamp(1, 120), 1))
}

/// Limits of the seconds and remaining frames boxes. The last second
/// may have room for only part of a nominal timecode second.
fn timecode_limits(rate: Rate, seconds: u32) -> (u32, u32) {
    let base = rate.timecode_base();
    let last = MAX_TIMELINE_FRAMES / base;
    let rest = if seconds < last {
        base - 1
    } else {
        MAX_TIMELINE_FRAMES % base
    };
    (last, rest)
}

fn timecode_count(rate: Rate, seconds: u32, rest: u32) -> u32 {
    let (last, remaining) = timecode_limits(rate, seconds);
    (seconds.min(last) * rate.timecode_base() + rest.min(remaining)).max(1)
}

/// Frame rate and playback time, as rows of `form`.
fn rate_and_time(form: &mut sue_wm::ui::FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    super::frame_rate::row(form, "sue-paint-new-fps", &mut new.rate, theme);
    let name = bare(tr!("playback-time"));
    let compact = layout::compact(form.ui());
    let above = compact && new.time_unit == TimeUnit::SecondsFrames;
    let mut units_below = false;
    layout::row(form, &name, above, theme, |ui| {
        match new.time_unit {
            TimeUnit::Frames => {
                count_field(
                    ui,
                    "sue-paint-new-frames",
                    &mut new.frames,
                    1..=MAX_TIMELINE_FRAMES,
                    "",
                    &name,
                    theme,
                );
            }
            TimeUnit::SecondsFrames => {
                // The seconds and frames fields use nominal timecode. The
                // line underneath reports the actual duration.
                let rate = new.rate.timecode_base();
                let (mut seconds, mut rest) = (new.frames / rate, new.frames % rate);
                let s = tr!("seconds-short");
                let f = tr!("frames-short");
                let (last, _) = timecode_limits(new.rate, seconds);
                let seconds_changed = count_field(
                    ui,
                    "sue-paint-new-seconds",
                    &mut seconds,
                    0..=last,
                    &s,
                    &name,
                    theme,
                );
                // Re-evaluate after a seconds edit, before displaying the remainder.
                let (_, available) = timecode_limits(new.rate, seconds);
                rest = rest.min(available);
                let rest_changed = count_field(
                    ui,
                    "sue-paint-new-rest",
                    &mut rest,
                    0..=available,
                    &f,
                    &name,
                    theme,
                );
                if seconds_changed || rest_changed {
                    new.frames = timecode_count(new.rate, seconds, rest);
                }
            }
        }
        let minimum = if compact {
            Density::of(ui).number_box() * 2.5
        } else {
            3.0 * Density::of(ui).control_height()
        };
        units_below = ui.available_width() < minimum;
        if !units_below {
            time_unit(ui, new, theme);
        }
    });
    if units_below {
        if compact {
            form.ui().horizontal(|ui| time_unit(ui, new, theme));
        } else {
            form.wide(|ui| time_unit(ui, new, theme));
        }
    }
    form.wide(|ui| {
        note(ui, &playback_line(new.frames, new.rate), theme);
    });
    let base = new.rate.timecode_base();
    let last = MAX_TIMELINE_FRAMES / base;
    if new.frames == MAX_TIMELINE_FRAMES
        || (new.time_unit == TimeUnit::SecondsFrames && new.frames / base == last)
    {
        form.wide(|ui| {
            note(
                ui,
                &tr!(
                    "timeline-timecode-limit",
                    total = MAX_TIMELINE_FRAMES,
                    seconds = last,
                    frames = MAX_TIMELINE_FRAMES % base
                ),
                theme,
            );
        });
    }
}

fn time_unit(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    let units = [tr!("time-unit-frames"), tr!("time-unit-seconds-frames")];
    let mut unit = usize::from(new.time_unit == TimeUnit::SecondsFrames);
    let label = tr!("playback-time-unit");
    let response = dropdown("sue-paint-new-time-unit", &mut unit, &units)
        .label(&label)
        .show(ui, theme);
    if tip(response, &label, "", theme).changed() {
        new.time_unit = if unit == 1 {
            TimeUnit::SecondsFrames
        } else {
            TimeUnit::Frames
        };
    }
}

/// The playback time in seconds and frames. For fractional rates show
/// elapsed seconds so a long shot's duration does not drift.
pub(crate) fn playback_line(frames: u32, rate: Rate) -> String {
    if rate.denominator() != 1 {
        return tr!(
            "timeline-rate-duration",
            total = frames,
            seconds = sue_lang::number(f64::from(frames) / rate.as_f64(), 3)
        );
    }
    let rate = rate.numerator();
    tr!(
        "playback-time-line",
        seconds = frames / rate,
        frames = frames % rate,
        total = frames
    )
}

/// An animation's output frame: its preview, the title-safe area and
/// the overflow frame.
fn output_frame_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    form.section(&tr!("size-of-output-frame"));
    form.wide(|ui| preview(ui, new, theme));
    form.wide(|ui| {
        let name = tr!("title-safe-area");
        let help = tr!("title-safe-area-hint");
        check(
            ui,
            "sue-paint-new-title-safe",
            &mut new.title_safe,
            &name,
            &help,
            theme,
        );
    });
    form.wide(|ui| {
        let name = tr!("overflow-frame");
        let help = tr!("overflow-frame-hint");
        let mut on = new.overflow.is_some();
        if check(ui, "sue-paint-new-overflow", &mut on, &name, &help, theme) {
            new.overflow = on.then(|| {
                let [width, height] = new.canvas_size();
                ([width, height], 4)
            });
        }
    });
    if let Some((size, anchor)) = &mut new.overflow {
        let px = tr!("px");
        for (index, name) in [tr!("overflow-width"), tr!("overflow-height")]
            .into_iter()
            .enumerate()
        {
            form.row(&name, |ui| {
                count_field(
                    ui,
                    &format!("sue-paint-new-overflow-{index}"),
                    &mut size[index],
                    1..=doc::MAX_SIDE,
                    &px,
                    &name,
                    theme,
                );
            });
        }
        form.row(&bare(tr!("reference-point")), |ui| {
            anchor_ui(ui, "sue-paint-new-overflow-anchor", anchor, theme);
        });
        // The output frame moved from the reference point, as Clip
        // Studio Paint's Offset X and Offset Y.
        let side = i64::from(doc::MAX_SIDE);
        for (index, name) in [tr!("offset-x"), tr!("offset-y")].into_iter().enumerate() {
            form.row(&name, |ui| {
                let mut typed = f64::from(new.overflow_offset[index]);
                let reads = Reads {
                    range: -(side as f64)..=side as f64,
                    decimals: 0,
                    suffix: &px,
                };
                let salt = format!("sue-paint-new-overflow-offset-{index}");
                if number(ui, &salt, &mut typed, &reads, &name, theme) {
                    new.overflow_offset[index] = typed.round() as i32;
                }
            });
        }
        // The output frame fits inside the overflow frame.
        size[0] = size[0].max(new.width);
        size[1] = size[1].max(new.height);
    }
}

/// An animation's blank space round the output frame (none while the
/// overflow frame is on), as rows of the main form.
fn blank_space_ui(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    if new.overflow.is_none() {
        form.section(&tr!("blank-space"));
        let px = tr!("px");
        // Two to a row (top with bottom, left with right): four rows
        // of their own pushed Record timelapse out of a small
        // window.
        let names = [
            tr!("blank-top"),
            tr!("blank-bottom"),
            tr!("blank-left"),
            tr!("blank-right"),
        ];
        let field = |ui: &mut Ui, index: usize, new: &mut NewDialog| {
            if count_field(
                ui,
                &format!("sue-paint-new-blank-{index}"),
                &mut new.blank[index],
                0..=doc::MAX_SIDE,
                &px,
                &names[index],
                theme,
            ) {
                new.preset = None;
            }
        };
        let narrow = layout::compact(form.ui());
        for pair in [[0_usize, 1], [2, 3]] {
            if narrow {
                form.ui().columns(2, |columns| {
                    for (ui, index) in columns.iter_mut().zip(pair) {
                        ui.spacing_mut().item_spacing.y = theme.space(Space::P4);
                        label(ui, &names[index], theme);
                        field(ui, index, new);
                    }
                });
            } else {
                form.row(&names[pair[0]], |ui| {
                    field(ui, pair[0], new);
                    label(ui, &names[pair[1]], theme);
                    field(ui, pair[1], new);
                });
            }
        }
    }
}

/// A small picture of the canvas: the paper, and in an animation the
/// output frame inside the blank space or the overflow frame.
fn preview(ui: &mut Ui, new: &NewDialog, theme: &Theme) {
    let [width, height] = new.canvas_size();
    let room = theme.space(Space::P48) * 2.0;
    let aspect = width.max(1) as f32 / height.max(1) as f32;
    let shape = if aspect >= 1.0 {
        egui::Vec2::new(room, room / aspect)
    } else {
        egui::Vec2::new(room * aspect, room)
    };
    let (rect, _) = ui.allocate_exact_size(shape, egui::Sense::hover());
    let [r, g, b] = new.paper_color;
    let fill = if new.paper {
        // The paper's own color: what the canvas will look like.
        egui::Color32::from_rgb(r, g, b)
    } else {
        theme.surface(2)
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::ZERO, fill);
    ui.painter().rect_stroke(
        rect,
        egui::CornerRadius::ZERO,
        theme.hairline(),
        egui::StrokeKind::Outside,
    );
    if let Some(frame) = new.output_frame() {
        let [x, y, w, h] = frame.rect().map(|value| value as f32);
        let scale = rect.width() / width.max(1) as f32;
        let inner = egui::Rect::from_min_size(
            rect.min + egui::Vec2::new(x, y) * scale,
            egui::Vec2::new(w, h) * scale,
        );
        // What lies outside the output frame (the blank space or the
        // overflow frame) is dimmed, so the frame reads at a glance on
        // any paper.
        let painter = ui.painter();
        let outside = [
            egui::Rect::from_min_max(rect.min, egui::pos2(rect.max.x, inner.min.y)),
            egui::Rect::from_min_max(egui::pos2(rect.min.x, inner.max.y), rect.max),
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x, inner.min.y),
                egui::pos2(inner.min.x, inner.max.y),
            ),
            egui::Rect::from_min_max(
                egui::pos2(inner.max.x, inner.min.y),
                egui::pos2(rect.max.x, inner.max.y),
            ),
        ];
        for part in outside {
            if part.is_positive() {
                painter.rect_filled(part, egui::CornerRadius::ZERO, theme.scrim());
            }
        }
        let width = theme.selected_stroke().width;
        painter.rect_stroke(
            inner,
            egui::CornerRadius::ZERO,
            egui::Stroke::new(width, theme.border_strong_on(fill)),
            egui::StrokeKind::Inside,
        );
        if new.title_safe {
            // The title-safe area: the middle 80 percent of the frame,
            // where words stay clear of any screen's edge.
            let safe = egui::Rect::from_center_size(inner.center(), inner.size() * TITLE_SAFE);
            painter.rect_stroke(
                safe,
                egui::CornerRadius::ZERO,
                egui::Stroke::new(width, theme.text_muted_on(fill)),
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// How much of the output frame the title-safe area takes, per side.
const TITLE_SAFE: f32 = 0.8;

/// An animation's right column: the timeline's name, frame rate,
/// playback time, scene, shot and division line.
fn timeline_ui(ui: &mut Ui, new: &mut NewDialog, theme: &Theme) {
    form_grid(ui, "sue-paint-new-timeline", theme, |form| {
        timeline_rows(form, new, theme);
        output_frame_ui(form, new, theme);
    });
}

/// The timeline's name, frame rate, playback time, scene, shot and
/// division line, as rows of `form`.
fn timeline_rows(form: &mut FormGrid<'_, '_>, new: &mut NewDialog, theme: &Theme) {
    {
        form.section(&tr!("timeline"));
        let name = tr!("timeline-name");
        form.row(&name, |ui| {
            let response = text_field("sue-paint-new-timeline-name", &mut new.timeline)
                .label(&name)
                .show(ui, theme);
            tip(response, &name, "", theme);
        });
        rate_and_time(form, new, theme);
        for (salt, name, value) in [
            ("sue-paint-new-scene", tr!("scene-number"), &mut new.scene),
            ("sue-paint-new-shot", tr!("shot-number"), &mut new.shot),
            (
                "sue-paint-new-division",
                tr!("division-line"),
                &mut new.division,
            ),
        ] {
            form.row(&name, |ui| {
                count_field(ui, salt, value, 1..=9999, "", &name, theme);
            });
        }
    }
}

impl SuePaint {
    /// Makes the new work with all the dialog set. Undo in it stops there.
    pub(super) fn new_ok(&mut self, cx: &mut AppletContext<'_>, new: &NewDialog) {
        self.start_work(cx, |paint, cx| paint.make_new(cx, new));
    }

    /// The work, then what the dialog set beyond its canvas (its
    /// expression color, a comic's borders, an animation's output frame
    /// and timeline).
    fn make_new(&mut self, cx: &mut AppletContext<'_>, new: &NewDialog) {
        let spec = new.spec();
        let before = self.picture();
        match new.project {
            Project::Illustration | Project::Webtoon if new.moving => {
                self.make_animation(cx, &spec, new.frames, new.rate);
            }
            Project::Illustration | Project::Webtoon => self.make_picture(cx, &spec),
            Project::Comic | Project::Fanzine | Project::ComicAll => {
                self.make_story(cx, &spec, new.pages as usize, new.right_bound);
            }
            Project::Animation => self.make_animation(cx, &spec, new.frames, new.rate),
            Project::Endless => {
                self.make_endless(cx, &spec.name, new.paper_color);
                if self.picture() != before {
                    self.keep_last_canvas(cx, new.to_preset(spec.name));
                }
                return;
            }
        }
        // Nothing more when the work could not be made.
        let Some(picture) = self.picture().filter(|now| Some(*now) != before) else {
            return;
        };
        if new.pixel {
            self.start_pixels();
        }
        // The next New dialog opens with this one.
        self.keep_last_canvas(cx, new.to_preset(spec.name.clone()));
        if let Some(edit) = settings_edit(&cx.world.arena, picture, new)
            && !edit.is_empty()
        {
            Self::apply(cx, edit);
        }
        // The template's layers go onto the first page, as a step of the
        // new canvas's own history (it is in focus from the next frame).
        if new.template
            && let Some((key, _)) = new.templates.get(new.template_pick)
        {
            self.pending_template = Some(key.clone());
        }
    }

    /// Ready for pixel art: the grid between the pixels, which a close
    /// look shows, and the Pixel pen in hand.
    pub(crate) fn start_pixels(&mut self) {
        self.pixel_grid = true;
        let pen = crate::commands::subtool::find(&self.toolbox, Tool::Pen, "Pixel pen");
        if let Some((slot, index)) = pen {
            crate::commands::subtool::pick(&mut self.toolbox, slot, index);
        }
    }

    /// The New dialog, and Register preset or Delete preset when it asks.
    pub(super) fn new_dialog_ui(
        &mut self,
        ui: &mut Ui,
        new: &mut NewDialog,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) -> Outcome {
        new.own.clone_from(&self.canvas_presets);
        new.templates = self
            .templates(cx)
            .into_iter()
            .map(|material| (material.key(), material.name))
            .collect();
        new.template_pick = new.template_pick.min(new.templates.len().saturating_sub(1));
        let outcome = new_ui(ui, new, theme);
        if let Some(register) = new.preset_action.take() {
            self.canvas_preset(cx, new, register);
        }
        outcome
    }
}

/// The edit that gives the new work made from `new` (`picture` is its
/// first page) what the dialog set beyond its canvas.
pub(crate) fn settings_edit(
    arena: &sue_core::Arena,
    picture: EntityId,
    new: &NewDialog,
) -> Option<Edit> {
    let mut edit = Edit::new(tr!("new-work-settings"));
    let pages: Vec<EntityId> = match crate::story::story_of(arena, picture) {
        Some(story) => crate::story::pages(arena, story),
        None => vec![picture],
    };
    if new.expression != Expression::Color {
        for page in &pages {
            edit = edit.then(SetProperty::new(
                *page,
                BASIC_EXPRESSION,
                i64::from(new.expression.index()),
            ));
            // The layer a new work starts with shows in the expression
            // color at once.
            for layer in doc::layers(arena, *page) {
                if layer.kind == sue_model::picture::LayerKind::Raster {
                    edit = edit.then(SetProperty::new(
                        layer.id,
                        crate::effects::EXPRESSION,
                        i64::from(new.expression.index()),
                    ));
                }
            }
            if new.expression == Expression::Monochrome {
                edit = edit
                    .then(SetProperty::new(*page, MONO_BLACK, new.mono_black))
                    .then(SetProperty::new(*page, MONO_WHITE, new.mono_white))
                    .then(SetProperty::new(*page, TONE_FREQUENCY, new.frequency));
            }
        }
    }
    if let Some(story) = crate::story::story_of(arena, picture) {
        for page in &pages {
            edit = edit
                .then(SetProperty::new(*page, crate::story::PAGE_BLEED, new.bleed))
                .then(SetProperty::new(*page, crate::story::PAGE_INNER, new.inner));
        }
        if new.project == Project::ComicAll {
            edit = edit
                .then(SetProperty::new(
                    story,
                    crate::story::AUTHOR,
                    new.author.trim().to_owned(),
                ))
                .then(SetProperty::new(
                    story,
                    crate::story::FIRST_NUMBER,
                    i64::from(new.first_page),
                ));
        }
    }
    if let Some(frame) = new.output_frame() {
        let settings = Settings {
            name: if new.timeline.trim().is_empty() {
                tr!("timeline-1")
            } else {
                new.timeline.trim().to_owned()
            },
            scene: new.scene,
            shot: new.shot,
            division: new.division.max(1),
            start: 0,
            end: None,
        };
        edit = edit
            .then(frame.apply(picture))
            .then(settings.apply(picture));
    }
    Some(edit)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod narrow;

    #[test]
    fn presets_and_paper_sizes_fill_the_dialog() {
        let library = new_presets();
        let mut dialog = NewDialog::new(&NewPicture::default());
        assert_eq!(dialog.spec(), NewPicture::default());
        let sprite = library
            .get(NEW_PRESET_TARGET, "Transparent Sprite")
            .unwrap();
        dialog.apply_preset(sprite);
        let spec = dialog.spec();
        assert_eq!((spec.width, spec.height, spec.paper), (512, 512, None));
        assert!(library.for_target(NEW_PRESET_TARGET).count() >= 5);
        for (name, width, height) in [
            ("Profile Picture", 1000, 1000),
            ("Banner", 1500, 500),
            ("Wallpaper", 3840, 2160),
            ("Phone Wallpaper", 1440, 3200),
        ] {
            let mut dialog = NewDialog::new(&NewPicture::default());
            dialog.apply_preset(library.get(NEW_PRESET_TARGET, name).unwrap());
            let spec = dialog.spec();
            assert_eq!((spec.width, spec.height), (width, height), "{name}");
            assert!(spec.paper.is_some() && spec.dpi == 72.0, "{name}");
        }
        // Pixel art: clear, and another kind of work forgets it.
        for (name, width, height) in [
            ("Pixel Art 16 x 16", 16, 16),
            ("Pixel Art 32 x 32", 32, 32),
            ("Pixel Art 64 x 64", 64, 64),
            ("Pixel Art 128 x 128", 128, 128),
            ("Pixel Art 256 x 256", 256, 256),
            ("Pixel Art 320 x 180", 320, 180),
        ] {
            let mut dialog = NewDialog::new(&NewPicture::default());
            dialog.apply_preset(library.get(NEW_PRESET_TARGET, name).unwrap());
            let spec = dialog.spec();
            assert_eq!((spec.width, spec.height), (width, height), "{name}");
            assert!(spec.paper.is_none() && dialog.pixel, "{name}");
            // Kept as the last canvas made, it is for pixel art again.
            let line = dialog.to_preset(name.to_owned()).to_line();
            let kept = CanvasPreset::from_line(line.trim_end()).unwrap();
            let mut again = NewDialog::new(&NewPicture::default());
            again.apply_preset(&kept.preset());
            assert!(again.pixel && again.width == width, "{name}");
            again.choose(Project::Comic);
            assert!(!again.pixel, "{name}");
        }
        for (name, width, height, dpi) in SIZES.iter().skip(1) {
            assert!(*width > 0 && *height > 0 && *dpi > 0.0, "{name}");
        }
        // A4 at 350 dpi is 210 mm wide.
        let a4 = SIZES[1];
        let mm = f64::from(a4.1) / a4.3 * Unit::Mm.per_inch(a4.3);
        assert!((mm - 210.0).abs() < 0.5, "{mm}");
        dialog.name = "  ".to_owned();
        assert_eq!(dialog.spec().name, "Illustration");
    }

    /// The New dialog opens with the last canvas made: its kind, size and
    /// resolution, so Ctrl+N then Enter makes it again. With none made it
    /// opens on Clip Studio Paint's Illustration.
    #[test]
    fn the_new_dialog_opens_with_the_last_canvas_made() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut paint = SuePaint::default();
        let first = paint.new_dialog();
        assert_eq!(first.project, Project::Illustration);
        assert_eq!((first.width, first.height, first.dpi), (1600, 1200, 72.0));
        let mut made = NewDialog::new(&NewPicture::default());
        made.choose(Project::Comic);
        made.width = 2000;
        made.height = 3000;
        made.dpi = 350.0;
        made.pages = 12;
        let line = made.to_preset("Comic".to_owned()).to_line();
        paint.last_canvas = CanvasPreset::from_line(line.trim_end());
        let again = paint.new_dialog();
        assert_eq!(again.project, Project::Comic);
        assert_eq!((again.width, again.height, again.dpi), (2000, 3000, 350.0));
        assert_eq!(again.pages, 12);
        assert_eq!(again.preset, None, "no preset is named as picked");
        assert_eq!(again.spec(), made.spec());
    }

    #[test]
    fn a_preset_keeps_the_paper_color_and_timelapse() {
        let mut new = NewDialog::new(&NewPicture::default());
        new.paper_color = [250, 240, 200];
        new.timelapse = true;
        let kept = CanvasPreset::from_line(&new.to_preset("Warm".to_owned()).to_line()).unwrap();
        let mut back = NewDialog::new(&NewPicture::default());
        back.apply_preset(&kept.preset());
        assert_eq!(back.paper_color, [250, 240, 200]);
        assert!(back.timelapse);
    }

    #[test]
    fn points_are_a_unit_of_new_at_72_to_the_inch() {
        assert_eq!(Unit::from_label("pt"), Some(Unit::Pt));
        // An inch at 350 dpi is 350 pixels and 72 points.
        let pixels = 350.0;
        let points = pixels / 350.0 * Unit::Pt.per_inch(350.0);
        assert!((points - 72.0).abs() < 1e-9);
    }

    #[test]
    fn registered_canvas_presets_keep_as_lines() {
        let preset = CanvasPreset {
            name: "Poster	wide".to_owned(),
            width: 3000,
            height: 2000,
            dpi: 300.0,
            paper: false,
            more: Vec::new(),
        };
        let back = CanvasPreset::from_line(preset.to_line().trim_end()).unwrap();
        assert_eq!(back.name, "Poster wide");
        assert_eq!(
            (back.width, back.height, back.dpi, back.paper),
            (3000, 2000, 300.0, false)
        );
        let mut new = NewDialog::new(&NewPicture::default());
        new.apply_preset(&back.preset());
        assert_eq!((new.width, new.height, new.paper), (3000, 2000, false));
        assert_eq!(CanvasPreset::from_line("no tabs here"), None);
        // A line an older Sue wrote reads the same.
        let old = CanvasPreset::from_line("Old\t640\t480\t72\t1").unwrap();
        assert_eq!((old.width, old.more.len()), (640, 0));
    }

    #[test]
    fn a_preset_keeps_the_kind_of_work_and_its_settings() {
        let mut new = NewDialog::new(&NewPicture::default());
        new.choose(Project::Animation);
        new.unit = Unit::Mm;
        new.expression = Expression::Gray;
        new.rate = Rate::new(12, 1);
        new.frames = 48;
        let line = new.to_preset("Cut".to_owned()).to_line();
        let preset = CanvasPreset::from_line(line.trim_end()).unwrap().preset();
        let mut back = NewDialog::new(&NewPicture::default());
        back.apply_preset(&preset);
        assert_eq!(back.project, Project::Animation);
        assert_eq!(back.unit, Unit::Mm);
        assert_eq!(back.expression, Expression::Gray);
        assert_eq!((back.rate, back.frames), (Rate::new(12, 1), 48));
        assert_eq!(back.blank, [108, 108, 192, 192]);
        assert_eq!(back.canvas_size(), [2304, 1296]);
    }

    #[test]
    fn timecode_inputs_bound_seconds_and_the_partial_final_second_at_each_rate() {
        let fast = Rate::FPS_59_94;
        assert_eq!(timecode_limits(fast, 1665), (1666, 59));
        assert_eq!(timecode_limits(fast, 1666), (1666, 40));
        assert_eq!(timecode_count(fast, 1800, 0), 99_960);
        assert_eq!(timecode_count(fast, 1666, 59), MAX_TIMELINE_FRAMES);
        assert_eq!(timecode_count(fast, 1666, 40), MAX_TIMELINE_FRAMES);
        for rate in [
            Rate::new(1, 1),
            Rate::FPS_23_976,
            Rate::FPS_29_97,
            fast,
            Rate::new(120, 1),
        ] {
            let base = rate.timecode_base();
            for count in [1, 100, MAX_TIMELINE_FRAMES - 1, MAX_TIMELINE_FRAMES] {
                assert_eq!(timecode_count(rate, count / base, count % base), count);
            }
            assert_eq!(timecode_count(rate, 0, 0), 1);
            assert_eq!(
                timecode_count(rate, u32::MAX, u32::MAX),
                MAX_TIMELINE_FRAMES
            );
        }
    }

    #[test]
    fn an_oversized_animation_preset_shows_and_saves_the_playable_length() {
        let mut form = NewDialog::new(&NewPicture::default());
        form.choose(Project::Animation);
        form.rate = Rate::FPS_59_94;
        let mut preset = form.to_preset("Long".into());
        let (_, frames) = preset
            .more
            .iter_mut()
            .find(|(key, _)| key == "frames")
            .unwrap();
        *frames = "108000".into();
        let mut loaded = NewDialog::new(&NewPicture::default());
        loaded.apply_preset(&preset.preset());
        assert_eq!(loaded.rate, Rate::FPS_59_94);
        assert_eq!(loaded.frames, MAX_TIMELINE_FRAMES);
        assert!(playback_line(loaded.frames, loaded.rate).contains(&sue_lang::number(1668.333, 3)));
        let line = loaded.to_preset("Long".into()).to_line();
        assert!(line.contains("\tframes=100000"));
    }

    #[test]
    fn fractional_preset_rates_survive_registration_and_show_elapsed_seconds() {
        for rate in [Rate::FPS_23_976, Rate::FPS_29_97, Rate::FPS_59_94] {
            let mut new = NewDialog::new(&NewPicture::default());
            new.choose(Project::Animation);
            new.rate = rate;
            new.frames = rate.numerator();
            let line = new.to_preset("Shot".into()).to_line();
            let preset = CanvasPreset::from_line(line.trim_end()).unwrap().preset();
            let mut back = NewDialog::new(&NewPicture::default());
            back.apply_preset(&preset);
            assert_eq!((back.rate, back.frames), (rate, new.frames));
            let elapsed = sue_lang::number(1001.0, 3);
            assert!(playback_line(back.frames, back.rate).contains(&elapsed));
            back.apply_animation(&animation_presets()[2]);
            assert_eq!(back.rate, Rate::FPS_24);
        }
        for bad in ["0/0", "1/0", "0/1001", "24000/", "-1", "120001/1000"] {
            assert_eq!(preset_rate(bad), None);
        }
        assert_eq!(preset_rate("0"), Some(Rate::new(1, 1)));
        assert_eq!(preset_rate("240"), Some(Rate::new(120, 1)));
    }

    #[test]
    fn the_animation_presets_carry_dpi_blank_space_and_frame_rate() {
        let presets = animation_presets();
        assert_eq!(presets.len(), 5);
        let mut new = NewDialog::new(&NewPicture::default());
        new.choose(Project::Animation);
        // The 1920 x 1080 one at 192 dpi gives a 2304 x 1296 canvas.
        new.apply_animation(&presets[2]);
        assert_eq!(new.dpi, 192.0);
        assert_eq!(new.blank, [108, 108, 192, 192]);
        assert_eq!(new.spec().width, 2304);
        assert_eq!(new.spec().height, 1296);
        assert_eq!(new.rate, Rate::FPS_24);
        assert_eq!(new.preset.as_deref(), Some(presets[2].name().as_str()));
        // The square one has no blank space and plays at 30.
        new.apply_animation(&presets[4]);
        assert_eq!(new.canvas_size(), [1080, 1080]);
        assert_eq!(new.rate, Rate::FPS_30);
        // An overflow frame sets the canvas instead.
        new.overflow = Some(([1500, 1200], 4));
        assert_eq!(new.canvas_size(), [1500, 1200]);
        assert_eq!(new.output_frame().unwrap().rect(), [210, 60, 1080, 1080]);
        // Offset Y moves the output frame down from its reference point.
        new.overflow_offset = [0, 8];
        assert_eq!(new.output_frame().unwrap().rect(), [210, 68, 1080, 1080]);
    }

    #[test]
    fn the_playback_time_reads_in_seconds_and_frames() {
        assert_eq!(playback_line(120, Rate::FPS_24), "5 s 0 f (120 frames)");
        assert_eq!(playback_line(30, Rate::FPS_24), "1 s 6 f (30 frames)");
    }
}

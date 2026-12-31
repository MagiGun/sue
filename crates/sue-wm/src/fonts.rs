//! Sue's font library, shared by every studio that sets text. It finds the
//! fonts installed on the device (a background scan that reads only each
//! file's name tables), groups them into families with their weights and
//! italics, and installs a face into egui the first time something draws
//! with it. Studios ask for a family by name with [`resolve`] and get the
//! egui family to draw with, plus whether bold or italic must be faked
//! because the family lacks that face. [`face_bytes`] hands the font file to
//! exporters that embed fonts (PDF, e-books).
//!
//! Two families are always there: [`SANS`] (Inter, the interface font,
//! which Sue bundles in three weights: Regular, Medium and SemiBold) and
//! [`MONO`] (Hack, which egui bundles). [`weight_family`] names the egui
//! family of each interface weight; the type scale
//! ([`TextRole`](crate::ui::TextRole)) picks them.
//!
//! The font menus draw each family's name in that family ([`list_ui`]),
//! loading only the faces of the rows on screen and keeping a few dozen.

use std::collections::{HashMap, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use egui::{FontData, FontDefinitions, FontFamily};
use sue_platform::fs::FileReader;

mod characters;
mod manage;
mod own;

pub use characters::{CharacterList, characters, characters_ui, symbol_glyph};
pub use manage::{FontManager, MANAGE_WIDTH, Manage, manage_ui};
pub use own::{AddError, add, is_added, remove, set_folder};

/// The bundled proportional family, the interface font.
pub const SANS: &str = "Inter";
/// The bundled monospace family.
pub const MONO: &str = "Hack";

/// Inter Regular (400), the interface font (SIL OFL 1.1, beside it in
/// `assets/fonts`).
const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
/// Japanese text in shot titles and dialogue must remain readable without
/// installed fonts. M PLUS 1p Regular, SIL OFL 1.1, beside Inter.
const M_PLUS: &[u8] = include_bytes!("../assets/fonts/MPLUS1p-Regular.ttf");
const M_PLUS_KEY: &str = "MPLUS1p-Regular";
/// Inter Medium (500).
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
/// Inter SemiBold (600).
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

/// The weights the interface font comes in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weight {
    /// 400: everything by default.
    #[default]
    Regular,
    /// 500: chosen tabs and rows, button labels, titles.
    Medium,
    /// 600: headings and the wordmark.
    SemiBold,
}

impl Weight {
    /// The name of the bundled face of this weight, as egui knows it.
    const fn face(self) -> &'static str {
        match self {
            Self::Regular => "Inter-Regular",
            Self::Medium => "Inter-Medium",
            Self::SemiBold => "Inter-SemiBold",
        }
    }

    /// The bytes of the bundled face of this weight.
    const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Regular => INTER_REGULAR,
            Self::Medium => INTER_MEDIUM,
            Self::SemiBold => INTER_SEMIBOLD,
        }
    }
}

/// The egui family that draws interface text at `weight`: egui's
/// proportional family for Regular, a named family for the others. Every
/// context Sue's theme was applied to has all three.
#[must_use]
pub fn weight_family(weight: Weight) -> FontFamily {
    match weight {
        Weight::Regular => FontFamily::Proportional,
        Weight::Medium => FontFamily::Name("Inter Medium".into()),
        Weight::SemiBold => FontFamily::Name("Inter SemiBold".into()),
    }
}

/// egui's bundled fonts without Ubuntu Light, with Inter in its three
/// weights first in the proportional families and as the fallback of the
/// monospace one.
fn bundled() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.remove("Ubuntu-Light");
    for chain in fonts.families.values_mut() {
        chain.retain(|name| name != "Ubuntu-Light");
    }
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for weight in [Weight::Regular, Weight::Medium, Weight::SemiBold] {
        fonts.font_data.insert(
            weight.face().to_owned(),
            Arc::new(FontData::from_static(weight.bytes())),
        );
        let mut chain = vec![weight.face().to_owned()];
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(weight_family(weight), chain);
    }
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        // Hack first; Inter draws what Hack lacks.
        let at = mono
            .iter()
            .position(|name| name == "Hack")
            .map_or(0, |at| at + 1);
        mono.insert(at, Weight::Regular.face().to_owned());
    }
    // Keep the existing treatment of Latin text, symbols and emoji.
    fonts.font_data.insert(
        M_PLUS_KEY.to_owned(),
        Arc::new(FontData::from_static(M_PLUS)),
    );
    for chain in fonts.families.values_mut() {
        chain.push(M_PLUS_KEY.to_owned());
    }
    fonts
}

/// How many faces the font menus keep loaded for their previews.
const PREVIEW_FACES: usize = 48;

/// One face of an installed font file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFace {
    /// The file.
    pub path: PathBuf,
    /// Which face of a collection (`.ttc`), else 0.
    pub index: u32,
    /// The family it belongs to, e.g. `Georgia`.
    pub family: String,
    /// The family older programs know it in, of at most four faces, e.g.
    /// `Calibri Light` for a face of `Calibri`.
    pub group: String,
    /// The name printers and other programs' files know it by, e.g.
    /// `ComicSansMS-Bold`.
    pub postscript: String,
    /// Its style name, e.g. `Bold Italic`.
    pub style: String,
    /// Its weight, 100 (thin) to 900 (black); 400 is regular, 700 bold.
    pub weight: u16,
    /// `true` for italic and oblique faces.
    pub italic: bool,
    /// `true` when every glyph is as wide.
    pub monospace: bool,
    /// The Unicode blocks the face says it covers (its OS/2 table's
    /// Unicode range bits; 0 when it says nothing).
    pub ranges: u128,
}

/// A family and its faces.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontFamilyInfo {
    /// Its name.
    pub name: String,
    /// Its faces, lightest first.
    pub faces: Vec<FontFace>,
}

impl FontFamilyInfo {
    /// The face closest to `bold` and `italic`.
    #[must_use]
    pub fn face(&self, bold: bool, italic: bool) -> Option<&FontFace> {
        let want = if bold { 700 } else { 400 };
        self.faces.iter().min_by_key(|face| {
            let slant = u32::from(face.italic != italic) * 10_000;
            slant + u32::from(face.weight.abs_diff(want))
        })
    }

    /// `true` if the family has a face of this weight and slant (bold is
    /// 600 or heavier).
    #[must_use]
    pub fn has(&self, bold: bool, italic: bool) -> bool {
        self.faces
            .iter()
            .any(|face| face.italic == italic && (face.weight >= 600) == bold)
    }

    /// `true` if it is a monospace family.
    #[must_use]
    pub fn monospace(&self) -> bool {
        self.faces.iter().all(|face| face.monospace)
    }
}

/// What to draw a family's text with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedFont {
    /// The egui family.
    pub family: FontFamily,
    /// `true` when bold was asked for and no bold face is installed (draw
    /// it a little wider).
    pub fake_bold: bool,
    /// `true` when italic was asked for and no italic face is installed
    /// (slant it).
    pub fake_italic: bool,
}

#[derive(Default)]
enum Scan {
    #[default]
    Idle,
    Running(Receiver<Vec<FontFamilyInfo>>),
    Done,
}

/// The library's state, behind one lock.
#[derive(Default)]
struct Library {
    scan: Scan,
    families: Arc<Vec<FontFamilyInfo>>,
    /// Faces installed into egui: name, file bytes, face index.
    installed: Vec<(String, Arc<Vec<u8>>, u32)>,
    /// Faces loaded only to preview their family in a font menu, oldest
    /// first: name, file bytes, face index.
    previews: VecDeque<(String, Arc<Vec<u8>>, u32)>,
    /// File contents read so far.
    files: HashMap<PathBuf, Arc<Vec<u8>>>,
    /// Where the fonts added to Sue are kept, and their faces.
    own_dir: Option<PathBuf>,
    own: Vec<FontFace>,
    /// Faces that draw the scripts the bundled fonts lack (Japanese,
    /// Chinese, Korean): name, file bytes, face index.
    scripts: Vec<(String, Arc<Vec<u8>>, u32)>,
    /// The text [`cover`] last made sure of, and whether the scan had
    /// finished then.
    covered: (String, bool),
}

fn library() -> MutexGuard<'static, Library> {
    static LIBRARY: OnceLock<Mutex<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Library {
    /// Starts the scan if it has not run, and takes its result once done.
    fn poll(&mut self) {
        match &self.scan {
            Scan::Idle => {
                let (send, receive) = channel();
                // The few added ones at once: a browser has no others.
                self.own = self.own_dir.as_deref().map(own::kept).unwrap_or_default();
                self.join();
                let dirs = sue_platform::system_font_dirs();
                let spawned = std::thread::Builder::new()
                    .name("sue-fonts".to_owned())
                    .spawn(move || {
                        let _ = send.send(scan_dirs(&dirs));
                    });
                self.scan = match spawned {
                    Ok(_) => Scan::Running(receive),
                    Err(_) => Scan::Done,
                };
            }
            Scan::Running(receive) => {
                if let Ok(families) = receive.try_recv() {
                    self.families = Arc::new(families);
                    self.join();
                    self.scan = Scan::Done;
                }
            }
            Scan::Done => {}
        }
    }

    fn file(&mut self, path: &Path) -> Option<Arc<Vec<u8>>> {
        if let Some(bytes) = self.files.get(path) {
            return Some(bytes.clone());
        }
        let bytes = Arc::new(sue_platform::fs::read(path).ok()?);
        self.files.insert(path.to_path_buf(), bytes.clone());
        Some(bytes)
    }
}

/// `true` once the installed fonts are known.
#[must_use]
pub fn ready() -> bool {
    let mut library = library();
    library.poll();
    matches!(library.scan, Scan::Done)
}

/// Every installed family, by name (empty until [`ready`]), after the two
/// bundled ones.
#[must_use]
pub fn families() -> Vec<String> {
    let mut library = library();
    library.poll();
    let mut names = vec![SANS.to_owned(), MONO.to_owned()];
    // A system that has them installed too lists them once.
    names.extend(
        library
            .families
            .iter()
            .filter(|family| {
                !family.name.eq_ignore_ascii_case(SANS) && !family.name.eq_ignore_ascii_case(MONO)
            })
            .map(|family| family.name.clone()),
    );
    names
}

/// The installed family named `name` (any case), or the one another
/// program's file means by it: `Calibri Light` and `Calibri-Light` for the
/// light face of `Calibri`, `ComicSansMS` for `Comic Sans MS`.
#[must_use]
pub fn find(name: &str) -> Option<FontFamilyInfo> {
    let mut library = library();
    library.poll();
    let families = &library.families;
    families
        .iter()
        .find(|family| family.name.eq_ignore_ascii_case(name))
        .cloned()
        .or_else(|| known_as(families, name))
}

/// The name to show for the font `name` of a text: its family's, or
/// `name` as it is while no installed one goes by it.
#[must_use]
pub fn shown(name: &str) -> String {
    find(name).map_or_else(|| name.to_owned(), |family| family.name)
}

/// The faces of `families` that go by `name` in other programs.
fn known_as(families: &[FontFamilyInfo], name: &str) -> Option<FontFamilyInfo> {
    let same = |known: &str| !known.is_empty() && known.eq_ignore_ascii_case(name);
    let faces = || families.iter().flat_map(|family| &family.faces);
    if let Some(face) = faces()
        .find(|face| same(&face.group))
        .or_else(|| faces().find(|face| same(&face.postscript)))
    {
        // The name of a bold or italic face is that face, whatever else its
        // family has.
        let whole = same(&face.group) || !(face.italic || face.weight >= 600);
        return Some(FontFamilyInfo {
            name: if whole { &face.group } else { &face.postscript }.clone(),
            faces: faces()
                .filter(|other| {
                    if whole {
                        other.group == face.group
                    } else {
                        *other == face
                    }
                })
                .cloned()
                .collect(),
        });
    }
    None
}

/// The first of `names` that is installed, else [`SANS`].
#[must_use]
pub fn first_installed(names: &[&str]) -> String {
    names
        .iter()
        .find_map(|name| find(name).map(|family| family.name))
        .unwrap_or_else(|| SANS.to_owned())
}

/// The egui family to draw `name` with, `bold` and `italic`. The first time
/// a face is needed it is read and installed; until egui has it (the next
/// frame) this answers with the bundled family, and asks for that frame.
#[must_use]
pub fn resolve(ctx: &egui::Context, name: &str, bold: bool, italic: bool) -> ResolvedFont {
    let bundled = |family: FontFamily| ResolvedFont {
        family,
        fake_bold: bold,
        fake_italic: italic,
    };
    if name.eq_ignore_ascii_case(MONO) {
        return bundled(FontFamily::Monospace);
    }
    if name.eq_ignore_ascii_case(SANS) || name.is_empty() {
        // Inter's SemiBold is its bold.
        return ResolvedFont {
            family: weight_family(if bold {
                Weight::SemiBold
            } else {
                Weight::Regular
            }),
            fake_bold: false,
            fake_italic: italic,
        };
    }
    let Some(info) = find(name) else {
        return bundled(FontFamily::Proportional);
    };
    let Some(face) = info.face(bold, italic).cloned() else {
        return bundled(FontFamily::Proportional);
    };
    let key = format!(
        "{}#{}{}",
        face.family,
        face.weight,
        if face.italic { "i" } else { "" }
    );
    let family = FontFamily::Name(key.clone().into());
    let resolved = ResolvedFont {
        family: family.clone(),
        fake_bold: bold && face.weight < 600,
        fake_italic: italic && !face.italic,
    };
    let in_egui = ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family));
    if in_egui {
        return resolved;
    }
    let stand_in = bundled(if info.monospace() {
        FontFamily::Monospace
    } else {
        FontFamily::Proportional
    });
    let definitions = {
        let mut library = library();
        if library.installed.iter().any(|(known, ..)| *known == key) {
            None
        } else {
            let Some(bytes) = library.file(&face.path) else {
                return stand_in;
            };
            library.installed.push((key, bytes, face.index));
            Some(definitions_of(&library))
        }
    };
    if let Some(definitions) = definitions {
        ctx.set_fonts(definitions);
    }
    ctx.request_repaint();
    stand_in
}

/// The bytes of a font Sue ships, held once for everyone who letters
/// with it. `slot` is its place among them.
fn held(slot: usize, bytes: &'static [u8]) -> Arc<Vec<u8>> {
    static HELD: [OnceLock<Arc<Vec<u8>>>; 3] = [const { OnceLock::new() }; 3];
    HELD[slot].get_or_init(|| Arc::new(bytes.to_vec())).clone()
}

/// The bundled Japanese face, for characters a text's own font lacks.
#[must_use]
pub fn japanese() -> (Arc<Vec<u8>>, u32) {
    (held(2, M_PLUS), 0)
}

/// The file of `name`'s face closest to `bold` and `italic`, with its index
/// in a collection, for exporters that embed fonts. The bundled families
/// answer with the fonts Sue ships.
#[must_use]
pub fn face_bytes(name: &str, bold: bool, italic: bool) -> Option<(Arc<Vec<u8>>, u32)> {
    if name.eq_ignore_ascii_case(MONO) {
        let definitions = FontDefinitions::default();
        let data = definitions.font_data.get("Hack")?;
        return Some((Arc::new((*data.font).as_ref().to_vec()), data.index));
    }
    if name.eq_ignore_ascii_case(SANS) || name.is_empty() {
        let weight = if bold {
            Weight::SemiBold
        } else {
            Weight::Regular
        };
        return Some((held(usize::from(bold), weight.bytes()), 0));
    }
    let face = find(name)?.face(bold, italic)?.clone();
    let mut library = library();
    let bytes = library.file(&face.path)?;
    Some((bytes, face.index))
}

/// The font definitions egui uses: the bundled fonts (Inter in its three
/// weights, Hack and M PLUS 1p) and every face a studio has used so far.
#[must_use]
pub fn definitions() -> FontDefinitions {
    definitions_of(&library())
}

fn definitions_of(library: &Library) -> FontDefinitions {
    let mut fonts = bundled();
    // The faces for other scripts come last, after the bundled ones, for
    // every family.
    for (key, bytes, index) in &library.scripts {
        let mut data = FontData::from_owned(bytes.as_ref().clone());
        data.index = *index;
        fonts.font_data.insert(key.clone(), Arc::new(data));
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            weight_family(Weight::Medium),
            weight_family(Weight::SemiBold),
        ] {
            if let Some(chain) = fonts.families.get_mut(&family) {
                chain.push(key.clone());
            }
        }
    }
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (key, bytes, index) in library.installed.iter().chain(&library.previews) {
        if fonts.font_data.contains_key(key) {
            continue;
        }
        let mut data = FontData::from_owned(bytes.as_ref().clone());
        data.index = *index;
        fonts.font_data.insert(key.clone(), Arc::new(data));
        let mut chain = vec![key.clone()];
        chain.extend(fallbacks.iter().cloned());
        fonts
            .families
            .insert(FontFamily::Name(key.clone().into()), chain);
    }
    fonts
}

// ----- Font menus ----------------------------------------------------------

/// The key a family's regular face is installed under, with the face, or
/// `None` for the bundled families and unknown names.
fn regular_key(name: &str) -> Option<(String, FontFace)> {
    if name.eq_ignore_ascii_case(SANS) || name.eq_ignore_ascii_case(MONO) {
        return None;
    }
    let face = find(name)?.face(false, false)?.clone();
    let key = format!(
        "{}#{}{}",
        face.family,
        face.weight,
        if face.italic { "i" } else { "" }
    );
    Some((key, face))
}

/// Loads the regular faces of `names` so the next frame can draw each name
/// in its own font. Only the newest [`PREVIEW_FACES`] stay loaded.
pub fn preview(ctx: &egui::Context, names: &[String]) {
    let wanted: Vec<(String, FontFace)> = names.iter().filter_map(|n| regular_key(n)).collect();
    let mut library = library();
    let mut changed = false;
    for (key, face) in &wanted {
        let known = library.installed.iter().any(|(k, ..)| k == key)
            || library.previews.iter().any(|(k, ..)| k == key);
        if known {
            continue;
        }
        // Read without keeping the bytes in the file cache: a preview is
        // dropped again when the menu scrolls on.
        let bytes = match library.files.get(&face.path) {
            Some(bytes) => bytes.clone(),
            None => match sue_platform::fs::read(&face.path) {
                Ok(bytes) => Arc::new(bytes),
                Err(_) => continue,
            },
        };
        library.previews.push_back((key.clone(), bytes, face.index));
        changed = true;
    }
    let keep = PREVIEW_FACES.max(wanted.len());
    while library.previews.len() > keep {
        library.previews.pop_front();
        changed = true;
    }
    if changed {
        let definitions = definitions_of(&library);
        drop(library);
        ctx.set_fonts(definitions);
        ctx.request_repaint();
    }
}

/// The egui family that draws `name`'s own name: its regular face once
/// [`preview`] loaded it, else the interface font.
#[must_use]
pub fn preview_family(ctx: &egui::Context, name: &str) -> FontFamily {
    if name.eq_ignore_ascii_case(MONO) {
        return FontFamily::Monospace;
    }
    let Some((key, _)) = regular_key(name) else {
        return FontFamily::Proportional;
    };
    let family = FontFamily::Name(key.into());
    if ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
        family
    } else {
        FontFamily::Proportional
    }
}

/// How much larger than interface text a font list draws each name, so
/// its face shows: the title step of the type scale over the body step at
/// the default sizes (15 over 13).
const LIST_NAME_SCALE: f32 = 15.0 / 13.0;

/// How many rows a font list shows before it scrolls.
const LIST_ROWS: f32 = 12.0;

/// How many families a font menu remembers.
const RECENT: usize = 5;

/// The families picked from font menus of late, the last one first.
fn recent() -> MutexGuard<'static, Vec<String>> {
    static PICKED: Mutex<Vec<String>> = Mutex::new(Vec::new());
    PICKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Remembers `name` as the family picked last.
fn picked_now(name: &str) {
    let mut recent = recent();
    recent.retain(|family| !family.eq_ignore_ascii_case(name));
    recent.insert(0, name.to_owned());
    recent.truncate(RECENT);
}

/// What a font menu lists for `query`: the families of late and then all
/// of `families`, or just those whose name has the query (any case). Also
/// how many of late lead.
fn listed(families: Vec<String>, recent: &[String], query: &str) -> (Vec<String>, usize) {
    let needle = query.trim().to_lowercase();
    if !needle.is_empty() {
        let has = |name: &String| name.to_lowercase().contains(&needle);
        return (families.into_iter().filter(has).collect(), 0);
    }
    let mut names: Vec<String> = recent
        .iter()
        .filter(|name| families.contains(name))
        .cloned()
        .collect();
    let late = names.len();
    names.extend(families);
    (names, late)
}

/// The families `names` as rows, each drawn in its own font, `selected`
/// marked and a line under the first `late`. Rows are as tall as list rows
/// of the [`Density`] they are drawn at (taller when a name needs it), and
/// twelve show before they scroll. Only those on screen are laid out and
/// loaded. Answers the one clicked.
///
/// [`Density`]: crate::ui::Density
/// The size a name is written in, and how tall its row is.
fn row_size(ui: &egui::Ui) -> (f32, f32) {
    // The body size egui was given is the theme's body step.
    let size = ui.style().text_styles[&egui::TextStyle::Body].size * LIST_NAME_SCALE;
    (size, crate::ui::Density::of(ui).row().max(size * 1.6))
}

fn rows_ui(
    ui: &mut egui::Ui,
    selected: &str,
    names: &[String],
    late: usize,
    theme: &crate::Theme,
) -> Option<String> {
    let mut picked = None;
    let (size, row) = row_size(ui);
    egui::ScrollArea::vertical()
        .id_salt("sue-font-list")
        .max_height(row * LIST_ROWS)
        .auto_shrink([false, true])
        .show_rows(ui, row, names.len(), |ui, rows| {
            let from = rows.start;
            let shown = &names[rows];
            preview(ui.ctx(), shown);
            for (index, name) in shown.iter().enumerate() {
                let family = preview_family(ui.ctx(), name);
                let text = egui::RichText::new(name.as_str()).font(egui::FontId::new(size, family));
                let response = ui.add_sized(
                    [ui.available_width(), row],
                    // Nothing at the right, so the name starts at the left.
                    egui::Button::selectable(name.eq_ignore_ascii_case(selected), text)
                        .truncate()
                        .right_text(""),
                );
                if from + index + 1 == late {
                    let line = response.rect.bottom();
                    ui.painter()
                        .hline(response.rect.x_range(), line, theme.hairline());
                }
                if response.clicked() {
                    picked = Some(name.clone());
                }
            }
        });
    picked
}

/// The search of a list that lies over a palette or a sheet. A field asks
/// for its caret to be scrolled into sight; what is behind the list must
/// not scroll away under it.
fn search_over(
    ui: &mut egui::Ui,
    id: egui::Id,
    query: &mut String,
    hint: &str,
    theme: &crate::Theme,
) -> egui::Response {
    egui::ScrollArea::neither()
        .show(ui, |ui| {
            crate::ui::search_field(id, query)
                .hint(hint)
                .label(hint)
                .width(ui.available_width())
                .show(ui, theme)
        })
        .inner
}

/// A font menu: a search field, `default` (the font used when none is
/// picked), the families picked of late and every installed one, each name
/// drawn in its own font and `selected` marked. Enter takes the first font
/// found. Answers the family picked, empty for `default`.
pub fn menu_ui(
    ui: &mut egui::Ui,
    selected: &str,
    default: &str,
    theme: &crate::Theme,
) -> Option<String> {
    let id = ui.scope_id().with("sue-font-menu");
    // The query and the frame it was last drawn in: a menu opened again
    // starts empty, ready to type.
    let frame = ui.ctx().cumulative_frame_nr();
    let (mut query, seen) = ui
        .data(|data| data.get_temp::<(String, u64)>(id))
        .unwrap_or_default();
    let opened = seen + 1 < frame;
    if opened {
        query.clear();
    }
    let hint = tr!("search-fonts");
    let field = search_over(ui, id.with("search"), &mut query, &hint, theme);
    // On touch the keyboard waits for a tap on the field.
    if opened && crate::ui::Density::of(ui) != crate::ui::Density::Touch {
        field.request_focus();
    }
    let enter = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
    let (names, late) = listed(families(), &recent(), &query);
    ui.data_mut(|data| data.insert_temp(id, (query.clone(), frame)));
    let mut picked = None;
    if query.trim().is_empty() {
        if crate::ui::list_row(id.with("default"), default)
            .selected(selected.is_empty())
            .show(ui, theme)
            .response
            .clicked()
        {
            return Some(String::new());
        }
    } else if enter {
        picked = names.first().cloned();
    }
    picked = rows_ui(ui, selected, &names, late, theme).or(picked);
    if let Some(name) = &picked {
        picked_now(name);
    }
    picked
}

// ----- Other scripts -----------------------------------------------------------

/// `true` if one of the bundled fonts draws `ch`.
fn bundled_has(ch: char) -> bool {
    // Retain references to the embedded bytes. In particular, avoid a
    // permanent second allocation for the Japanese face on small devices.
    static BUNDLED: OnceLock<Vec<Arc<FontData>>> = OnceLock::new();
    let fonts = BUNDLED.get_or_init(|| bundled().font_data.into_values().collect());
    fonts.iter().any(|data| {
        ttf_parser::Face::parse((*data.font).as_ref(), data.index)
            .is_ok_and(|face| face.glyph_index(ch).is_some())
    })
}

/// Makes sure the interface's fonts draw every character of `text` (the
/// languages in use and every language's name): for characters no bundled
/// font has, the fewest installed faces that cover them join every family
/// as fallbacks. Cheap when nothing changed; call it every frame.
pub fn cover(ctx: &egui::Context, text: &str) {
    let ready = ready();
    {
        let library = library();
        if library.covered.0 == text && (library.covered.1 || !ready) {
            return;
        }
    }
    let mut missing: Vec<char> = text
        .chars()
        .filter(|ch| !ch.is_ascii() && !ch.is_whitespace() && !ch.is_control())
        .collect();
    missing.sort_unstable();
    missing.dedup();
    missing.retain(|&ch| !bundled_has(ch));
    let mut library = library();
    library.covered = (text.to_owned(), ready);
    // What the faces already chosen draw.
    let chosen: Vec<Arc<Vec<u8>>> = library
        .scripts
        .iter()
        .map(|(_, bytes, _)| bytes.clone())
        .collect();
    let indices: Vec<u32> = library.scripts.iter().map(|(_, _, index)| *index).collect();
    missing.retain(|&ch| {
        !chosen.iter().zip(&indices).any(|(bytes, index)| {
            ttf_parser::Face::parse(bytes, *index).is_ok_and(|face| face.glyph_index(ch).is_some())
        })
    });
    let mut added = false;
    while !missing.is_empty() {
        // The upright, regular face whose blocks take the most of what is
        // missing; ties go to the one listed first.
        let families = library.families.clone();
        let best = families
            .iter()
            .flat_map(|family| family.face(false, false))
            .filter(|face| face.ranges != 0)
            .map(|face| {
                let ranges = ttf_parser::os2::UnicodeRanges(face.ranges);
                let count = missing
                    .iter()
                    .filter(|&&ch| ranges.contains_char(ch))
                    .count();
                (count, face)
            })
            .filter(|(count, _)| *count > 0)
            .max_by_key(|(count, _)| *count)
            .map(|(_, face)| face.clone());
        let Some(face) = best else {
            break;
        };
        let Some(bytes) = library.file(&face.path) else {
            break;
        };
        let Ok(parsed) = ttf_parser::Face::parse(&bytes, face.index) else {
            break;
        };
        let before = missing.len();
        missing.retain(|&ch| parsed.glyph_index(ch).is_none());
        // Never the same face twice, even when its blocks promised more.
        let ranges = ttf_parser::os2::UnicodeRanges(face.ranges);
        missing.retain(|&ch| !ranges.contains_char(ch));
        if missing.len() < before {
            let key = format!("script:{}#{}", face.family, face.index);
            library.scripts.push((key, bytes, face.index));
            added = true;
        }
    }
    if added {
        let definitions = definitions_of(&library);
        drop(library);
        ctx.set_fonts(definitions);
        ctx.request_repaint();
    }
}

// ----- Scanning ------------------------------------------------------------

/// Every family in the font files under `dirs` (two folders deep), sorted by
/// name. Unreadable files are skipped.
#[must_use]
pub fn scan_dirs(dirs: &[PathBuf]) -> Vec<FontFamilyInfo> {
    let mut files = Vec::new();
    let mut pending: Vec<(PathBuf, usize)> = dirs.iter().map(|dir| (dir.clone(), 0)).collect();
    while let Some((dir, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 {
                    pending.push((path, depth + 1));
                }
            } else if is_font_file(&path) {
                files.push(path);
            }
        }
    }
    gather(files.iter().flat_map(|path| read_faces(path)))
}

/// `faces` by family, sorted by name.
fn gather(faces: impl Iterator<Item = FontFace>) -> Vec<FontFamilyInfo> {
    let mut by_name: HashMap<String, FontFamilyInfo> = HashMap::new();
    for face in faces {
        let key = face.family.to_lowercase();
        let family = by_name.entry(key).or_insert_with(|| FontFamilyInfo {
            name: face.family.clone(),
            faces: Vec::new(),
        });
        // The same face twice (system and user folders): keep the first.
        if !family
            .faces
            .iter()
            .any(|known| known.weight == face.weight && known.italic == face.italic)
        {
            family.faces.push(face);
        }
    }
    let mut families: Vec<FontFamilyInfo> = by_name
        .into_values()
        .filter(|family| !family.name.starts_with('.'))
        .collect();
    for family in &mut families {
        family.faces.sort_by_key(|face| (face.weight, face.italic));
    }
    families.sort_by_key(|family| family.name.to_lowercase());
    families
}

fn is_font_file(path: &Path) -> bool {
    path.extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .is_some_and(|ext| matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc"))
}

fn be_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn read_at(file: &mut FileReader, offset: u64, len: usize) -> Option<Vec<u8>> {
    // No font table we read is this large; a bigger one is a broken file.
    if len > 16 << 20 {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; len];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

/// The faces in one font file, read from its name, OS/2 and post tables
/// only (never the whole file).
#[must_use]
pub fn read_faces(path: &Path) -> Vec<FontFace> {
    let Ok(mut file) = sue_platform::fs::open(path) else {
        return Vec::new();
    };
    let Some(head) = read_at(&mut file, 0, 12) else {
        return Vec::new();
    };
    let offsets: Vec<u32> = if &head[..4] == b"ttcf" {
        let count = be_u32(&head, 8).unwrap_or(0).min(64) as usize;
        match read_at(&mut file, 12, count * 4) {
            Some(table) => (0..count).filter_map(|i| be_u32(&table, i * 4)).collect(),
            None => Vec::new(),
        }
    } else {
        vec![0]
    };
    offsets
        .into_iter()
        .enumerate()
        .filter_map(|(index, offset)| read_face(&mut file, path, index as u32, u64::from(offset)))
        .collect()
}

fn read_face(file: &mut FileReader, path: &Path, index: u32, offset: u64) -> Option<FontFace> {
    let header = read_at(file, offset, 12)?;
    let tables = usize::from(be_u16(&header, 4)?).min(128);
    let directory = read_at(file, offset + 12, tables * 16)?;
    let mut find = |tag: &[u8; 4]| -> Option<Vec<u8>> {
        (0..tables)
            .find_map(|i| {
                let entry = &directory[i * 16..i * 16 + 16];
                (&entry[..4] == tag).then_some(())?;
                let at = be_u32(entry, 8)?;
                let len = be_u32(entry, 12)?;
                Some((at, len))
            })
            .and_then(|(at, len)| read_at(file, u64::from(at), len as usize))
    };
    let name = find(b"name")?;
    let os2 = find(b"OS/2");
    let post = find(b"post");
    let names = ttf_parser::name::Table::parse(&name)?;
    let read = |id: u16| -> Option<String> {
        let mut english = None;
        let mut any = None;
        for record in names.names {
            if record.name_id != id || !record.is_unicode() {
                continue;
            }
            let Some(text) = record.to_string() else {
                continue;
            };
            if record.language_id == 0x0409 || record.language_id == 0 {
                english.get_or_insert(text);
            } else {
                any.get_or_insert(text);
            }
        }
        english.or(any).filter(|text| !text.trim().is_empty())
    };
    let family = read(ttf_parser::name_id::TYPOGRAPHIC_FAMILY)
        .or_else(|| read(ttf_parser::name_id::FAMILY))?;
    let group = read(ttf_parser::name_id::FAMILY).unwrap_or_else(|| family.clone());
    let postscript = read(ttf_parser::name_id::POST_SCRIPT_NAME).unwrap_or_default();
    let style = read(ttf_parser::name_id::TYPOGRAPHIC_SUBFAMILY)
        .or_else(|| read(ttf_parser::name_id::SUBFAMILY))
        .unwrap_or_else(|| "Regular".to_owned());
    let os2 = os2.as_deref().and_then(ttf_parser::os2::Table::parse);
    let lower = style.to_lowercase();
    let weight = os2.as_ref().map_or_else(
        || if lower.contains("bold") { 700 } else { 400 },
        |table| table.weight().to_number(),
    );
    let italic = os2
        .as_ref()
        .is_some_and(|table| table.style() != ttf_parser::Style::Normal)
        || lower.contains("italic")
        || lower.contains("oblique");
    let monospace = post
        .as_deref()
        .and_then(ttf_parser::post::Table::parse)
        .is_some_and(|table| table.is_monospaced);
    Some(FontFace {
        path: path.to_path_buf(),
        index,
        family,
        group,
        postscript,
        style,
        weight,
        italic,
        monospace,
        ranges: os2.as_ref().map_or(0, |table| table.unicode_ranges().0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_is_found_by_the_names_other_programs_give_it() {
        let face = |family: &str, group: &str, postscript: &str, weight, italic| FontFace {
            path: PathBuf::new(),
            index: 0,
            family: family.to_owned(),
            group: group.to_owned(),
            postscript: postscript.to_owned(),
            style: String::new(),
            weight,
            italic,
            monospace: false,
            ranges: 0,
        };
        let families = [
            FontFamilyInfo {
                name: "Calibri".to_owned(),
                faces: vec![
                    face("Calibri", "Calibri Light", "Calibri-Light", 300, false),
                    face("Calibri", "Calibri Light", "Calibri-LightItalic", 300, true),
                    face("Calibri", "Calibri", "Calibri", 400, false),
                    face("Calibri", "Calibri", "Calibri-Bold", 700, false),
                ],
            },
            FontFamilyInfo {
                name: "Comic Sans MS".to_owned(),
                faces: vec![face(
                    "Comic Sans MS",
                    "Comic Sans MS",
                    "ComicSansMS",
                    400,
                    false,
                )],
            },
        ];
        let found = |name: &str| {
            known_as(&families, name).map(|info| {
                let weights = info
                    .faces
                    .iter()
                    .map(|face| face.weight)
                    .collect::<Vec<_>>();
                (info.name, weights)
            })
        };
        let light = Some(("Calibri Light".to_owned(), vec![300, 300]));
        assert_eq!(found("calibri light"), light);
        assert_eq!(found("Calibri-Light"), light);
        assert_eq!(
            found("Calibri-Bold"),
            Some(("Calibri-Bold".to_owned(), vec![700]))
        );
        assert_eq!(
            found("ComicSansMS"),
            Some(("Comic Sans MS".to_owned(), vec![400]))
        );
        assert_eq!(found("Nowhere"), None);
        assert_eq!(found(""), None);
    }

    #[test]
    fn a_font_menu_leads_with_the_fonts_of_late_and_finds_by_name() {
        let all = || {
            ["Arial", "Comic Neue", "Komika", "Verdana"]
                .map(str::to_owned)
                .to_vec()
        };
        // One that was uninstalled since is left out.
        let late = ["Komika", "Gone", "Arial"].map(str::to_owned);
        let (names, lead) = listed(all(), &late, "");
        assert_eq!(lead, 2);
        assert_eq!(names[..3], ["Komika", "Arial", "Arial"]);
        assert_eq!(names.len(), 6);
        assert_eq!(
            listed(all(), &late, " kom "),
            (vec!["Komika".to_owned()], 0)
        );
        // Picked again, a family moves to the front; the list stays short.
        for name in ["A", "B", "C", "D", "E", "F", "b"] {
            picked_now(name);
        }
        assert_eq!(*recent(), ["b", "F", "E", "D", "C"]);
    }

    #[test]
    fn the_bundled_fonts_are_read_like_installed_ones() {
        // Write the bundled fonts out as files and scan them.
        let dir = std::env::temp_dir().join(format!("sue-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let definitions = bundled();
        for name in ["Inter-Regular", "Inter-SemiBold", "Hack"] {
            let data = &definitions.font_data[name];
            std::fs::write(dir.join(format!("{name}.ttf")), (*data.font).as_ref()).unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "not a font").unwrap();
        let families = scan_dirs(std::slice::from_ref(&dir));
        let names: Vec<&str> = families.iter().map(|family| family.name.as_str()).collect();
        assert!(names.contains(&"Hack"), "{names:?}");
        assert!(names.contains(&"Inter"), "{names:?}");
        let inter = families
            .iter()
            .find(|family| family.name == "Inter")
            .unwrap();
        assert_eq!(inter.face(true, false).unwrap().weight, 600);
        assert_eq!(inter.face(false, false).unwrap().weight, 400);
        let hack = families
            .iter()
            .find(|family| family.name == "Hack")
            .unwrap();
        assert!(hack.monospace());
        let face = hack.face(true, false).unwrap();
        assert!(!face.italic);
        assert!(!hack.has(true, true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_bundled_families_always_resolve() {
        let ctx = egui::Context::default();
        let sans = resolve(&ctx, SANS, true, false);
        assert_eq!(sans.family, weight_family(Weight::SemiBold));
        assert!(!sans.fake_bold && !sans.fake_italic);
        assert_eq!(
            resolve(&ctx, SANS, false, false).family,
            FontFamily::Proportional
        );
        assert_eq!(
            resolve(&ctx, MONO, false, false).family,
            FontFamily::Monospace
        );
        assert_eq!(
            resolve(&ctx, "No Such Family 123", false, true).family,
            FontFamily::Proportional
        );
        assert!(face_bytes(SANS, false, false).is_some_and(|(bytes, _)| bytes.len() > 1000));
        assert_eq!(&families()[..2], &[SANS.to_owned(), MONO.to_owned()]);
    }

    #[test]
    fn inter_is_the_interface_font_in_three_weights_and_ubuntu_is_gone() {
        let fonts = definitions();
        assert!(!fonts.font_data.contains_key("Ubuntu-Light"));
        assert!(
            fonts
                .families
                .values()
                .all(|chain| chain.iter().all(|name| name != "Ubuntu-Light"))
        );
        for weight in [Weight::Regular, Weight::Medium, Weight::SemiBold] {
            let chain = &fonts.families[&weight_family(weight)];
            assert_eq!(chain[0], weight.face(), "{weight:?}");
            assert!(chain.iter().any(|name| name == "NotoEmoji-Regular"));
        }
        assert_eq!(fonts.families[&FontFamily::Monospace][0], "Hack");
        // Every weight draws, in a context with Sue's fonts.
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let mut widths = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for weight in [Weight::Regular, Weight::Medium, Weight::SemiBold] {
                let galley = ui.painter().layout_no_wrap(
                    "Interface".to_owned(),
                    egui::FontId::new(13.0, weight_family(weight)),
                    egui::Color32::WHITE,
                );
                widths.push(galley.size().x);
            }
        });
        output.textures_delta.clear();
        assert!(widths.is_sorted() && widths[0] > 40.0, "{widths:?}");
    }

    #[test]
    fn dialogue_and_shot_titles_draw_without_installed_fonts() {
        let fonts = bundled();
        let text = "待って！原動画背景";
        for family in [
            FontFamily::Proportional,
            FontFamily::Monospace,
            weight_family(Weight::Medium),
            weight_family(Weight::SemiBold),
        ] {
            let names = &fonts.families[&family];
            assert_eq!(names.last().map(String::as_str), Some(M_PLUS_KEY));
            let face = &fonts.font_data[M_PLUS_KEY];
            let face = ttf_parser::Face::parse((*face.font).as_ref(), face.index).unwrap();
            assert!(text.chars().all(|c| face.glyph_index(c).is_some()));
        }
        assert!(text.chars().all(bundled_has));
    }

    #[test]
    fn a_font_menu_draws_the_bundled_names_in_their_fonts() {
        let ctx = egui::Context::default();
        assert_eq!(preview_family(&ctx, MONO), FontFamily::Monospace);
        assert_eq!(preview_family(&ctx, SANS), FontFamily::Proportional);
        // An unknown family is never loaded and draws in the interface font.
        preview(&ctx, &["No Such Family 123".to_owned()]);
        assert_eq!(
            preview_family(&ctx, "No Such Family 123"),
            FontFamily::Proportional
        );
    }
}

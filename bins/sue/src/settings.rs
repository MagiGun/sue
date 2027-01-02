//! Settings: a floating window over the page (the Sue menu's Settings, or
//! `Ctrl+,`). A category sidebar on the left; on the right only the chosen
//! category's controls, under a live filter. On a phone (or any sheet too
//! narrow for two panes) the categories are a list that opens one page at a
//! time with a back arrow, and each control sits under its name. Pages are registered data from
//! the engine's catalog; a rice section no page claims lands on a final
//! "Other" page, so every parameter stays reachable. Every edit is
//! an undoable rice transaction; a slider previews live while dragged and
//! records one undo step when released.

/// Text from the language database's `settings` namespace (the Settings window).
macro_rules! tr {
    ($($arg:tt)*) => { sue_lang::tr!("settings", $($arg)*) };
}

mod icons;
mod keys;
pub(crate) mod packages;

pub(crate) use keys::{SUE_KEYMAP, sue_keymap};

use std::collections::{HashMap, HashSet};

use egui::{Align, Label, Layout, RichText, Sense, Ui, vec2};
use sue_platform::FormFactor;
use sue_rice::{Keybind, RiceEntry, RiceParameter, RiceSchema, RiceValue, SetRiceValue};
use sue_wm::icons::Icon;
use sue_wm::ui::{self, Density, ScrollView, Space, TextRole, Tip};
use sue_wm::{
    AppletContext, AppletManifest, AppletRole, Catalog, RiceEdit, SettingsGroup, SettingsItem,
    SettingsPage, ShellRequest, SueApplet, Theme,
};

/// The applet id.
pub const ID: &str = "settings";

/// The id of the last page: the settings file, and every setting no page
/// claims.
pub const ADVANCED_PAGE: &str = "advanced";

/// `high-refresh` reads `High refresh`; numbers stay as they are.
fn choice_label(value: &str) -> String {
    let words = value.replace(['-', '_'], " ");
    let mut chars = words.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The `rice` message of a setting: its path with a dash for the dot, e.g.
/// `display-ui_scale`. Its value is the setting's name in Settings, its
/// `.description` the line under it, and an attribute per choice
/// (`.high-refresh`) the choice's name.
#[must_use]
pub fn rice_message(path: &str) -> String {
    path.replace('.', "-")
}

/// What Settings calls `entry`, in the language in use.
fn label_of(entry: &RiceEntry) -> String {
    sue_lang::text_or("rice", &rice_message(entry.path()), &entry.label())
}

/// The line under `entry` in Settings, in the language in use. A
/// description that would only say the setting's name again reads empty
/// in the language database (`{""}`), and Settings shows none.
fn description_of(entry: &RiceEntry) -> Option<String> {
    if entry.path() == sue_wm::scale::UI_SCALE_KEY {
        return Some(tr!("fixed-interface-scale"));
    }
    entry
        .description()
        .map(|english| {
            let key = format!("{}.description", rice_message(entry.path()));
            sue_lang::text_or("rice", &key, english)
        })
        .filter(|text| !text.trim().is_empty())
}

/// Width of the column the controls of Settings' rows sit in, at the
/// right of the page.
const CONTROL_COLUMN: f32 = 280.0;

/// `true` if choice `value` can be named in the language database (an
/// attribute: a small letter, then letters, digits, `-` and `_`). Numbers and
/// font names stay as they are.
fn named_choice(value: &str) -> bool {
    value.starts_with(|first: char| first.is_ascii_lowercase())
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}

/// The name of choice `value` of the setting at `path`, in the language in
/// use.
fn choice_of(path: &str, value: &str) -> String {
    if path == sue_wm::scale::UI_SCALE_KEY {
        return format!("{value}%");
    }
    if named_choice(value) {
        let key = format!("{}.{value}", rice_message(path));
        sue_lang::text_or("rice", &key, &choice_label(value))
    } else {
        choice_label(value)
    }
}

/// `true` when a page of `pages` (or a key map of `catalog`) shows the
/// setting at `path` in `section`.
fn claimed(pages: &[SettingsPage], catalog: &Catalog, path: &str, section: &str) -> bool {
    catalog.keymaps.iter().any(|map| map.section == section)
        || pages
            .iter()
            .flat_map(SettingsPage::claims)
            .any(|item| match item {
                SettingsItem::Param(param) => param == path,
                SettingsItem::Section(name) => name == section,
                _ => false,
            })
}

/// The registered pages, with every setting no page shows folded into
/// Advanced, one closed group per section (a page of its own when there
/// is no Advanced page), so every setting stays reachable.
pub fn all_pages(catalog: &Catalog, rice: &RiceSchema) -> Vec<SettingsPage> {
    let mut pages = catalog.pages.clone();
    let mut other: Vec<(String, Vec<SettingsItem>)> = Vec::new();
    for entry in rice.entries() {
        if claimed(&pages, catalog, entry.path(), entry.section()) {
            continue;
        }
        let item = SettingsItem::Param(entry.path().to_owned());
        match other
            .iter_mut()
            .find(|(section, _)| section == entry.section())
        {
            Some((_, items)) => items.push(item),
            None => other.push((entry.section().to_owned(), vec![item])),
        }
    }
    if other.is_empty() {
        return pages;
    }
    let groups: Vec<SettingsGroup> = other
        .into_iter()
        .map(|(section, items)| SettingsGroup::new(choice_label(&section), items).advanced())
        .collect();
    match pages.iter_mut().find(|page| page.id == ADVANCED_PAGE) {
        Some(page) => page.groups.extend(groups),
        None => pages.push(SettingsPage::new(ADVANCED_PAGE, tr!("other"), groups)),
    }
    pages
}

/// The rice entries an item shows.
fn entries_of<'r>(rice: &'r RiceSchema, item: &SettingsItem) -> Vec<&'r RiceEntry> {
    match item {
        SettingsItem::Param(path) => rice.entry(path).into_iter().collect(),
        SettingsItem::Section(section) => rice
            .entries()
            .iter()
            .filter(|entry| entry.section() == section)
            .collect(),
        _ => Vec::new(),
    }
}

/// `true` if `entry` matches the lower-cased `needle`, by its name, what
/// it does, its path, or the other names `words` give it (rice path,
/// words).
fn matches(entry: &RiceEntry, needle: &str, words: &[(String, String)]) -> bool {
    needle.is_empty()
        || words
            .iter()
            .any(|(path, words)| path == entry.path() && words.to_lowercase().contains(needle))
        || (entry.path() == sue_wm::brand::KEY
            && ("logo".contains(needle)
                || sue_wm::brand::CHOICES
                    .iter()
                    .any(|v| choice_of(entry.path(), v).to_lowercase().contains(needle))))
        || entry.label().to_lowercase().contains(needle)
        || label_of(entry).to_lowercase().contains(needle)
        || description_of(entry).is_some_and(|text| text.to_lowercase().contains(needle))
        || entry.path().to_lowercase().contains(needle)
        || entry
            .description()
            .is_some_and(|text| text.to_lowercase().contains(needle))
}

/// Text in `role`, muted or not, wrapping at the edge of `ui`.
fn words(ui: &mut Ui, text: &str, role: TextRole, muted: bool, theme: &Theme) -> egui::Response {
    let color = if muted {
        theme.text_muted()
    } else {
        theme.text
    };
    ui.add(Label::new(RichText::new(text).font(theme.text_font(role)).color(color)).wrap())
}

/// The tooltip of a strip whose parts take the pointer themselves (a
/// segmented strip): shown under it once the pointer rests on it.
pub(crate) fn strip_tip(ui: &Ui, response: &egui::Response, tip: &Tip<'_>, theme: &Theme) {
    if !response.contains_pointer() {
        return;
    }
    let delay = ui.style().interaction.tooltip_delay;
    let still = ui.input(|input| input.pointer.time_since_last_movement());
    if still >= delay {
        let id = response.id.with("sue-strip-tip");
        ui::tip_beside(ui.ctx(), id, response.rect, ui::Side::Below, tip, theme);
    } else {
        ui.ctx().request_repaint_after_secs(delay - still);
    }
}

/// A setting's name and the line under it, as tooltip words: what the
/// control beside them is called.
fn tip_of(entry: &RiceEntry) -> (String, String) {
    (label_of(entry), description_of(entry).unwrap_or_default())
}

/// Catches the next key press while Settings records a shortcut, before
/// the frame starts: the studio under the Settings window never sees it,
/// so recording R does not also pick the Rotate tool.
#[derive(Clone, Debug, Default)]
struct Recorder(std::sync::Arc<std::sync::Mutex<Recording>>);

/// What [`Recorder`] holds between frames.
#[derive(Debug, Default)]
struct Recording {
    /// A shortcut is being recorded: the next press is caught.
    armed: bool,
    /// The pass that last armed it: a Settings window that closed while
    /// recording stops catching after one frame.
    pass: u64,
    /// The press caught, for Settings to read this frame.
    caught: Option<(egui::Key, egui::Modifiers)>,
}

impl Recorder {
    /// The recorder of `ctx`, put in place the first time.
    fn of(ctx: &egui::Context) -> Self {
        let recorder = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<Self>(egui::Id::unique("sue-settings-recorder"))
                .clone()
        });
        ctx.add_plugin(KeyRecorder(recorder.clone()));
        recorder
    }

    fn state(&self) -> std::sync::MutexGuard<'_, Recording> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Catches the next press from the next frame on (pass `pass` is this
    /// one), or stops.
    fn arm(&self, armed: bool, pass: u64) {
        let mut state = self.state();
        state.armed = armed;
        state.pass = pass;
        if !armed {
            state.caught = None;
        }
    }

    /// The press caught, once.
    fn take(&self) -> Option<(egui::Key, egui::Modifiers)> {
        self.state().caught.take()
    }
}

/// The egui plugin that takes the press out of the frame's input.
struct KeyRecorder(Recorder);

impl egui::plugin::Plugin for KeyRecorder {
    fn debug_name(&self) -> &'static str {
        "sue-settings-key-recorder"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let mut state = self.0.state();
        if !state.armed {
            return;
        }
        if ctx.cumulative_pass_nr() > state.pass + 1 {
            state.armed = false;
            state.caught = None;
            return;
        }
        if state.caught.is_some() {
            return;
        }
        let pressed = input
            .events
            .iter()
            .position(|event| matches!(event, egui::Event::Key { pressed: true, .. }));
        if let Some(index) = pressed
            && let egui::Event::Key { key, modifiers, .. } = input.events.remove(index)
        {
            state.caught = Some((key, modifiers));
        }
    }
}

/// What one edit asks for.
enum Edit {
    Set(String, RiceValue),
    Preview(String, RiceValue),
    Release(String),
}

/// The Settings window.
#[derive(Debug, Default)]
pub struct Settings {
    page: usize,
    pending: Option<String>,
    filter: String,
    drag: Option<(String, RiceValue)>,
    /// The shortcut being recorded: its setting, and which chord (`None`
    /// adds one).
    recording: Option<(String, Option<usize>)>,
    recorder: Recorder,
    key_editor: keys::Editor,
    last_pass: Option<u64>,
    /// Last pass and zoom with the scale picker in view.
    scale_in_view: Option<(u64, f32)>,
    texts: HashMap<String, String>,
    error: Option<String>,
    /// On a phone: a page is open (with a back arrow) instead of the list
    /// of pages.
    opened: bool,
    /// This frame's rows put the control under the label (narrow sheets).
    stacked: bool,
    /// How wide choices and text fields are this frame.
    field: f32,
    /// Reset All Settings was clicked once; a second click resets.
    confirm_reset: bool,
    /// The closed groups someone opened (and the open ones closed), by
    /// page and title.
    flipped: HashSet<String>,
    /// Every page's search words, (rice path, words), this frame.
    words: Vec<(String, String)>,
    /// A line for the information box: a key just set that another
    /// command holds too.
    notice: Option<String>,
    /// The icon packs.
    icons: icons::IconsUi,
    /// The Packages rows between frames.
    packages: packages::PackagesUi,
}

/// The unit after a number setting's value, read from the end of its key
/// as the settings file names it (`_px`, `_ms`, `_seconds`, `_mib`,
/// `_hz`), or percent when its declaration says "(%", so its name needs
/// none.
fn unit_of(entry: &RiceEntry) -> String {
    let last = entry.path().rsplit(['_', '.']).next().unwrap_or("");
    match last {
        "px" => tr!("unit-px"),
        "ms" => tr!("unit-ms"),
        "seconds" => tr!("unit-seconds"),
        "mib" => tr!("unit-mib"),
        "hz" => tr!("unit-hz"),
        _ if entry.description().is_some_and(|said| said.contains("(%")) => {
            tr!("unit-percent")
        }
        _ => String::new(),
    }
}

/// The value `path` starts with: the one in the settings Sue ships.
fn default_of(path: &str) -> Option<RiceValue> {
    static SHIPPED: std::sync::OnceLock<Option<RiceSchema>> = std::sync::OnceLock::new();
    SHIPPED
        .get_or_init(|| RiceSchema::parse(sue_rice::DEFAULT_RICE).ok())
        .as_ref()?
        .get(path)
}

/// The settings among `entries` that differ from how Sue ships, with the
/// value each goes back to.
fn changed<'e>(
    entries: impl IntoIterator<Item = &'e RiceEntry>,
    rice: &RiceSchema,
) -> Vec<(String, RiceValue)> {
    entries
        .into_iter()
        .filter_map(|entry| {
            let shipped = default_of(entry.path())?;
            (rice.get(entry.path()).as_ref() != Some(&shipped))
                .then(|| (entry.path().to_owned(), shipped))
        })
        .collect()
}

impl Settings {
    fn commit(&mut self, cx: &mut AppletContext<'_>, path: &str, value: RiceValue) {
        if cx.rice().get(path).as_ref() == Some(&value) {
            return;
        }
        match cx.edit_rice(SetRiceValue::new(path, value)) {
            Ok(_) => self.error = None,
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    /// Puts `settings` back to how Sue ships them, each an undoable step.
    fn reset(&mut self, cx: &mut AppletContext<'_>, settings: Vec<(String, RiceValue)>) {
        for (path, value) in settings {
            self.commit(cx, &path, value);
        }
    }

    /// The small Reset button of a row that differs from how Sue ships it.
    fn reset_button(ui: &mut Ui, entry: &RiceEntry, cx: &AppletContext<'_>) -> Option<Edit> {
        let shipped = default_of(entry.path())?;
        if cx.rice().get(entry.path()).as_ref() == Some(&shipped) {
            return None;
        }
        let theme = &cx.theme;
        let name = tr!("settings-reset");
        let help = tr!("settings-reset-hint");
        // No name to the button itself, which would show it as a plain
        // tooltip over Sue's own; the name is given for assistive
        // technology here instead.
        let response = ui::icon_button(("sue-setting-reset", entry.path()), Icon::Reset, "")
            .quiet()
            .show(ui, theme);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        ui::tooltip(response, &Tip::new(&name).help(&help), theme)
            .clicked()
            .then(|| Edit::Set(entry.path().to_owned(), shipped))
    }

    fn apply(&mut self, cx: &mut AppletContext<'_>, edit: Edit) {
        match edit {
            Edit::Set(path, value) => self.commit(cx, &path, value),
            Edit::Preview(path, value) => {
                if self
                    .drag
                    .as_ref()
                    .is_none_or(|(dragging, _)| dragging != &path)
                    && let Some(original) = cx.rice().get(&path)
                {
                    self.drag = Some((path.clone(), original));
                }
                let _ = cx.world.rice.set(&path, value);
            }
            Edit::Release(path) => {
                if let Some((dragging, original)) = self.drag.take()
                    && dragging == path
                    && let Some(value) = cx.rice().get(&path)
                {
                    let _ = cx.world.rice.set(&path, original);
                    self.commit(cx, &path, value);
                }
            }
        }
    }

    fn control(&mut self, ui: &mut Ui, entry: &RiceEntry, cx: &AppletContext<'_>) -> Option<Edit> {
        let theme = cx.theme;
        let path = entry.path().to_owned();
        let (name, help) = tip_of(entry);
        let tip = Tip::new(&name).help(&help);
        if let Some(choices) = cx.catalog.choices.get(entry.path()) {
            let current = cx.rice().get_str(entry.path()).unwrap_or("").to_owned();
            // What can be chosen now, and what is chosen even when it
            // cannot be any more.
            let shown: Vec<_> = choices
                .iter()
                .filter(|choice| choice.enabled || choice.value == current)
                .collect();
            let mut labels: Vec<&str> = shown.iter().map(|choice| choice.label.as_str()).collect();
            // A value none of the choices names (written by an older Sue,
            // or by hand) stays shown as it is, first, and the list still
            // offers every choice to put in its place.
            let unknown = !shown.iter().any(|choice| choice.value == current);
            if unknown {
                labels.insert(0, current.as_str());
            }
            let offset = usize::from(unknown);
            let mut index = shown
                .iter()
                .position(|choice| choice.value == current)
                .map_or(0, |found| found + offset);
            let response = ui::dropdown(("sue-choice", entry.path()), &mut index, &labels)
                .label(&name)
                .width(self.field)
                .show(ui, theme);
            let response = ui::tooltip(response, &tip, theme);
            let picked = index
                .checked_sub(offset)
                .and_then(|at| shown.get(at))
                .filter(|choice| choice.enabled && choice.value != current);
            return picked
                .filter(|_| response.changed())
                .map(|choice| Edit::Set(path, RiceValue::Text(choice.value.clone())));
        }
        match entry.parameter() {
            RiceParameter::Bool { value } => {
                let response = ui::switch(("sue-switch", entry.path()), &name, *value)
                    .bare()
                    .show(ui, theme);
                ui::tooltip(response, &tip, theme)
                    .clicked()
                    .then(|| Edit::Set(path, RiceValue::Bool(!value)))
            }
            RiceParameter::IntRange { value, min, max } => {
                let (min, max) = (min.unwrap_or(0), max.unwrap_or(100));
                let range = min as f64..=max as f64;
                let (number, track) =
                    self.number_control(ui, entry, *value as f64, range, 0, &tip, theme);
                let number = number.round() as i64;
                number_edit(track, path, RiceValue::Int(number), number != *value)
            }
            RiceParameter::FloatRange { value, min, max } => {
                let (min, max) = (min.unwrap_or(0.0), max.unwrap_or(1.0));
                let (number, track) =
                    self.number_control(ui, entry, *value, min..=max, 2, &tip, theme);
                let rounded = (number * 100.0).round() / 100.0;
                number_edit(
                    track,
                    path,
                    RiceValue::Float(rounded),
                    (rounded - value).abs() > f64::EPSILON,
                )
            }
            RiceParameter::ColorHex { value } => {
                // Picked by eye on the color wheel; dragging previews and
                // letting go makes one undo step.
                let mut rgba = [value.r, value.g, value.b, value.a];
                let pick = sue_wm::color_button(ui, ("sue-color", &path), &mut rgba, true, theme);
                if pick.released {
                    return Some(Edit::Release(path));
                }
                if !pick.changed {
                    return None;
                }
                let [r, g, b, a] = rgba;
                let picked = RiceValue::Color(sue_rice::Rgba { r, g, b, a });
                Some(if pick.dragging {
                    Edit::Preview(path, picked)
                } else {
                    Edit::Set(path, picked)
                })
            }
            RiceParameter::EnumChoice { value, options } => {
                // The file lists the fallback first. Show percentages in order.
                let mut sorted;
                let options = if entry.path() == sue_wm::scale::UI_SCALE_KEY {
                    sorted = options.clone();
                    sorted.sort_unstable_by_key(|value| value.parse::<u16>().unwrap_or_default());
                    &sorted
                } else {
                    options
                };
                let labels: Vec<String> = options
                    .iter()
                    .map(|option| choice_of(entry.path(), option))
                    .collect();
                let selected = options.iter().position(|option| option == value);
                // Side by side when a few short ones fit the row, else a
                // list to pick from.
                let strip = ui::segmented(("sue-enum", entry.path()), &labels, selected);
                let short = labels.len() <= 5
                    && labels.iter().map(String::len).sum::<usize>() < 48
                    && strip.size(ui.painter(), theme, Density::of(ui)).x <= self.field;
                if short {
                    let shown = strip.show(ui, theme);
                    strip_tip(ui, &shown.response, &tip, theme);
                    shown
                        .picked
                        .map(|index| Edit::Set(path, RiceValue::Text(options[index].clone())))
                } else {
                    let mut index = selected.unwrap_or(0);
                    let response =
                        ui::dropdown(("sue-enum-list", entry.path()), &mut index, &labels)
                            .label(&name)
                            .width(self.field)
                            .show(ui, theme);
                    if path == sue_wm::scale::UI_SCALE_KEY {
                        // A scale step can move the heading into the scroller
                        // or fold the sidebar, placing the control off screen.
                        // Follow a visible picker through that change only.
                        let pass = ui.ctx().cumulative_pass_nr();
                        let zoom = ui.ctx().zoom_factor();
                        if self
                            .scale_in_view
                            .is_some_and(|(last, old)| pass <= last + 1 && old != zoom)
                        {
                            ui.scroll_to_rect_animation(
                                response.rect,
                                Some(Align::Center),
                                egui::style::ScrollAnimation::none(),
                            );
                        }
                        self.scale_in_view =
                            ui.is_rect_visible(response.rect).then_some((pass, zoom));
                    }
                    let response = ui::tooltip(response, &tip, theme);
                    (response.changed() && Some(index) != selected)
                        .then(|| Edit::Set(path, RiceValue::Text(options[index].clone())))
                }
            }
            RiceParameter::Keybind { value } => self.keybind_chips(ui, entry, value, theme),
            RiceParameter::Text { value } | RiceParameter::ShaderPath { value } => {
                let text = self
                    .texts
                    .entry(path.clone())
                    .or_insert_with(|| value.clone());
                // An empty field says what empty means (the setting's
                // `.empty` line, where it has one), so it never reads as
                // a value someone forgot.
                let empty_key = format!("{}.empty", rice_message(entry.path()));
                let empty =
                    sue_lang::has("rice", &empty_key).then(|| sue_lang::text("rice", &empty_key));
                let mut field = ui::text_field(("sue-text", entry.path()), text)
                    .label(&name)
                    .width(self.field.min(ui.available_width()));
                if let Some(empty) = &empty {
                    field = field.hint(empty);
                }
                let response = field.show(ui, theme);
                let response = ui::tooltip(response, &tip, theme);
                if response.lost_focus() {
                    let typed = self.texts.remove(&path).unwrap_or_default();
                    return (typed != *value).then_some(Edit::Set(path, RiceValue::Text(typed)));
                }
                if !response.has_focus() {
                    self.texts.insert(path, value.clone());
                }
                None
            }
        }
    }

    /// A value bar for a number setting, with the setting's tooltip and
    /// its shipped value as the default (Ctrl+click and the right-click
    /// menu go back to it). Gives the number after this frame, and what
    /// happened to the bar (typing that ended reads as a plain change).
    #[expect(
        clippy::too_many_arguments,
        reason = "a number row is drawn from its setting, value, range, decimals and tip, each read from the rice just before the call"
    )]
    fn number_control(
        &self,
        ui: &mut Ui,
        entry: &RiceEntry,
        value: f64,
        range: std::ops::RangeInclusive<f64>,
        decimals: usize,
        tip: &Tip<'_>,
        theme: &Theme,
    ) -> (f64, NumberChange) {
        let density = Density::of(ui);
        let room = ui
            .allocate_space(vec2(
                self.field.min(ui.available_width()),
                density.control_height(),
            ))
            .1;
        let mut number = value;
        let unit = unit_of(entry);
        let mut bar = ui::slider(("sue-slider", entry.path()), &mut number, range)
            .name(tip.name)
            .suffix(&unit)
            .decimals(decimals);
        match default_of(entry.path()) {
            Some(RiceValue::Int(shipped)) => bar = bar.default_value(shipped as f64),
            Some(RiceValue::Float(shipped)) => bar = bar.default_value(shipped),
            _ => {}
        }
        let bar = bar.show_at(ui, room, theme);
        let bar = ui::tooltip(bar, tip, theme);
        let change = if bar.drag_stopped() {
            NumberChange::Released
        } else if bar.dragged() {
            NumberChange::Dragged
        } else if bar.changed() {
            NumberChange::Set
        } else {
            NumberChange::None
        };
        (number, change)
    }

    /// A setting's keys as chips: a click on one changes it, its cross
    /// takes it away, + adds another.
    fn keybind_chips(
        &mut self,
        ui: &mut Ui,
        entry: &RiceEntry,
        value: &sue_rice::Keybinds,
        theme: &Theme,
    ) -> Option<Edit> {
        let path = entry.path().to_owned();
        let recording = self
            .recording
            .as_ref()
            .filter(|(known, _)| known == entry.path())
            .map(|(_, index)| *index);
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme.space(Space::P4);
            for (index, chord) in value.chords().iter().enumerate() {
                let on = recording == Some(Some(index));
                let text = if on {
                    tr!("press-keys-ellipsis")
                } else {
                    chord.to_string()
                };
                let take = tr!("take-this-shortcut-away");
                let chip = ui::chip(("sue-chord", entry.path(), index), &text, on)
                    .removable(&take)
                    .show(ui, theme);
                if chip.removed {
                    let mut next = value.clone();
                    next.remove(index);
                    edit = Some(Edit::Set(path.clone(), RiceValue::Keybind(next)));
                } else {
                    let help = tr!("click-then-press-shortcut-put-here");
                    let tip = Tip::new(&text).help(&help);
                    if ui::tooltip(chip.response, &tip, theme).clicked() {
                        self.recording = Some((path.clone(), Some(index)));
                    }
                }
            }
            if value.is_empty() && recording.is_none() {
                words(ui, &tr!("none"), TextRole::Body, true, theme);
            }
            let adding = recording == Some(None);
            if adding {
                let _ = ui::chip(
                    ("sue-chord-new", entry.path()),
                    &tr!("press-keys-ellipsis"),
                    true,
                )
                .show(ui, theme);
            } else {
                let name = tr!("add-another-shortcut-as-many-as");
                if ui::icon_button(("sue-chord-add", entry.path()), Icon::Plus, &name)
                    .show(ui, theme)
                    .clicked()
                {
                    self.recording = Some((path.clone(), None));
                }
            }
        });
        if edit.is_some() {
            return edit;
        }
        let index = recording?;
        self.record_chord(value, index)
            .map(|next| Edit::Set(path, RiceValue::Keybind(next)))
    }

    /// The next key press with its modifiers, as a chord put in place of
    /// chord `index` of `current` (or added when `None`): the chords that
    /// result.
    fn record_chord(
        &mut self,
        current: &sue_rice::Keybinds,
        index: Option<usize>,
    ) -> Option<sue_rice::Keybinds> {
        let (key, modifiers) = self.recorder.take()?;
        self.recording = None;
        if key == egui::Key::Escape && modifiers.is_none() {
            return None;
        }
        let chord = sue_wm::shortcuts::chord_text(modifiers, key);
        match chord.parse::<Keybind>() {
            Ok(keybind) => {
                let mut next = current.clone();
                match index {
                    Some(index) => next.replace(index, keybind),
                    None => next.push(keybind),
                }
                Some(next)
            }
            Err(error) => {
                self.error = Some(error.to_string());
                None
            }
        }
    }

    /// Large and toolbar-size artwork share one focusable choice. Keep
    /// all four buttons on the page, stacking pairs in narrow panes.
    fn app_icons(&mut self, ui: &mut Ui, entry: &RiceEntry, cx: &mut AppletContext<'_>) {
        use sue_wm::brand::AppIcon;
        let theme = cx.theme;
        let density = Density::of(ui);
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            words(ui, &label_of(entry), TextRole::Body, false, theme);
            edit = Self::reset_button(ui, entry, cx);
        });
        if let Some(description) = description_of(entry) {
            words(ui, &description, TextRole::Caption, true, theme);
        }
        let current = AppIcon::from_rice(cx.rice());
        let gap = theme.space(Space::P8);
        let pad = theme.space(Space::P4);
        let side = theme.space(Space::P48);
        let tiny = density.icon();
        let available = ui.available_width();
        let options = AppIcon::ALL.map(|icon| (icon, choice_of(entry.path(), icon.id())));
        let widest = options
            .iter()
            .map(|(_, name)| {
                ui.painter()
                    .layout_no_wrap(
                        name.clone(),
                        theme.text_font(TextRole::BodyStrong),
                        theme.text,
                    )
                    .size()
                    .x
            })
            .fold(side, f32::max);
        let min = (widest + tiny + gap * 3.).ceil();
        let columns = if available >= min * 4. + gap * 3. {
            4
        } else if available >= min * 2. + gap {
            2
        } else {
            1
        };
        let width = ((available - gap * (columns - 1) as f32) / columns as f32)
            .floor()
            .max(1.);
        let h = side + gap * 3. + tiny.max(theme.line_height(TextRole::BodyStrong));
        ui.add_space(pad);
        for (line, row) in options.chunks(columns).enumerate() {
            if line > 0 {
                ui.add_space(gap);
            }
            let (_, row_rect) = ui.allocate_space(vec2(available, h));
            for (n, (icon, name)) in row.iter().enumerate() {
                let at = row_rect.min + egui::Vec2::X * ((width + gap) * n as f32);
                let rect = egui::Rect::from_min_size(at, vec2(width, h));
                let selected = *icon == current;
                let response = ui::toggle_button(("sue-app-icon", icon.id()), "", selected)
                    .hint(name)
                    .show_at(ui, rect, theme);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, name)
                });
                if response.gained_focus() {
                    response.scroll_to_me(None);
                }
                if ui.is_rect_visible(rect) {
                    let paint = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let center = rect.center();
                    let large = egui::Rect::from_center_size(
                        egui::pos2(center.x, rect.top() + gap + side * 0.5),
                        egui::Vec2::splat(side),
                    );
                    let shown = icon.paint(&paint, &mut *cx.textures, large);
                    if selected {
                        let mark = egui::Rect::from_min_size(
                            rect.min + egui::Vec2::splat(pad),
                            egui::Vec2::splat(tiny),
                        );
                        sue_wm::icons::paint(&paint, mark, Icon::Check, theme.text);
                    }
                    let words = paint.layout_no_wrap(
                        name.clone(),
                        theme.text_font(TextRole::BodyStrong),
                        theme.text,
                    );
                    let y = if shown {
                        large.bottom() + gap + tiny.max(words.size().y) * 0.5
                    } else {
                        center.y
                    };
                    let mut left = center.x - words.size().x * 0.5;
                    if shown && words.size().x + tiny + gap * 2. <= rect.width() {
                        left += (tiny + gap) * 0.5;
                        let small = egui::Rect::from_center_size(
                            egui::pos2(left - gap - tiny * 0.5, y),
                            egui::Vec2::splat(tiny),
                        );
                        icon.paint(&paint, &mut *cx.textures, small);
                    }
                    paint.galley(
                        egui::pos2(left.round(), (y - words.size().y * 0.5).round()),
                        words,
                        theme.text,
                    );
                }
                if response.clicked() && !selected {
                    edit = Some(Edit::Set(
                        entry.path().to_owned(),
                        RiceValue::Text(icon.id().to_owned()),
                    ));
                }
            }
        }
        ui.add_space(gap + pad);
        if let Some(edit) = edit {
            self.apply(cx, edit);
        }
    }

    fn param_row(&mut self, ui: &mut Ui, entry: &RiceEntry, cx: &mut AppletContext<'_>) {
        if entry.path() == sue_wm::brand::KEY {
            self.app_icons(ui, entry, cx);
            return;
        }
        let theme = cx.theme.clone();
        let width = ui.available_width();
        let mut edit = None;
        let switch = matches!(entry.parameter(), RiceParameter::Bool { .. });
        // A slider needs a long track: where the room beside its name is
        // short (fingers, a narrow window), it goes under the name.
        let slider = matches!(
            entry.parameter(),
            RiceParameter::IntRange { .. } | RiceParameter::FloatRange { .. }
        ) && !cx.catalog.choices.contains_key(entry.path());
        let density = Density::of(ui);
        let beside = width - CONTROL_COLUMN - theme.space(Space::P16);
        let short = slider && beside < density.control_height() * 5.0;
        if (self.stacked || short) && !switch {
            // Narrow: the name and what it does, then the control under
            // them across the whole width.
            self.field = width;
            words(ui, &label_of(entry), TextRole::Body, false, &theme);
            if let Some(description) = description_of(entry) {
                words(ui, &description, TextRole::Caption, true, &theme);
            }
            ui.add_space(theme.space(Space::P4));
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(width);
                // Room for the reset button beside the control.
                self.field = (width - Density::of(ui).icon_button() - theme.space(Space::P8))
                    .max(Density::of(ui).control_height() * 3.0)
                    .min(width);
                edit = self.control(ui, entry, cx);
                if let Some(reset) = Self::reset_button(ui, entry, cx) {
                    edit = Some(reset);
                }
            });
        } else {
            self.side_by_side(ui, entry, width, &mut edit, cx);
        }
        ui.add_space(theme.space(Space::P8));
        if let Some(edit) = edit {
            self.apply(cx, edit);
        }
    }

    /// One row: the name at the left on the control's baseline; the
    /// control right aligned in a column [`CONTROL_COLUMN`] wide; the
    /// reset button, when the setting differs from how Sue ships it, just
    /// left of that column; and under them, when it says more than the
    /// name, the line that tells what it does, across the row's whole
    /// width.
    fn side_by_side(
        &mut self,
        ui: &mut Ui,
        entry: &RiceEntry,
        width: f32,
        edit: &mut Option<Edit>,
        cx: &mut AppletContext<'_>,
    ) {
        let theme = cx.theme.clone();
        let density = Density::of(ui);
        let line = density.row();
        let column = CONTROL_COLUMN.min(width * 0.6).floor();
        let reset_side = density.icon_button();
        let gap = theme.space(Space::P8);
        let label_width = (width - column - reset_side - gap * 2.0).max(0.0);
        self.field = column;
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        let painter = ui.painter().clone();
        let name = painter.layout(
            label_of(entry),
            theme.text_font(TextRole::Body),
            theme.text,
            label_width,
        );
        let name_top = ui::cap_centered_top(top + line / 2.0, TextRole::Body.size());
        let name_bottom = name_top + name.size().y;
        painter.galley(egui::pos2(left, name_top), name, theme.text);
        // The control: right aligned in its column, centered on the
        // first line. The reset button stands just left of the column.
        let right = left + width;
        let control_rect = egui::Rect::from_min_max(
            egui::pos2(right - column, top),
            egui::pos2(right, top + line),
        );
        let mut control = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(control_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        *edit = self.control(&mut control, entry, cx);
        let reset_rect = egui::Rect::from_min_size(
            egui::pos2(
                control_rect.left() - gap - reset_side,
                top + (line - reset_side) / 2.0,
            ),
            egui::Vec2::splat(reset_side),
        );
        let mut reset = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(reset_rect)
                .layout(Layout::right_to_left(Align::Center)),
        );
        if let Some(back) = Self::reset_button(&mut reset, entry, cx) {
            *edit = Some(back);
        }
        // What it does: under the name and the control, as wide as the
        // row.
        let mut bottom = (top + line)
            .max(name_bottom)
            .max(control.min_rect().bottom());
        if let Some(text) = description_of(entry) {
            let description = painter.layout(
                text,
                theme.text_font(TextRole::Caption),
                theme.text_muted(),
                width,
            );
            let at = egui::pos2(left, bottom);
            bottom = at.y + description.size().y + theme.space(Space::P4);
            painter.galley(at, description, theme.text_muted());
        }
        ui.allocate_rect(
            egui::Rect::from_min_max(egui::pos2(left, top), egui::pos2(right, bottom)),
            Sense::hover(),
        );
    }

    fn item(&mut self, ui: &mut Ui, item: &SettingsItem, needle: &str, cx: &mut AppletContext<'_>) {
        let theme = cx.theme.clone();
        match item {
            SettingsItem::Param(_) | SettingsItem::Section(_) => {
                let entries: Vec<RiceEntry> = entries_of(cx.rice(), item)
                    .into_iter()
                    .filter(|entry| matches(entry, needle, &self.words))
                    .cloned()
                    .collect();
                for entry in entries {
                    self.param_row(ui, &entry, cx);
                }
            }
            SettingsItem::Fact(id) if needle.is_empty() => {
                if let Some((label, value)) = cx.catalog.facts.get(id).cloned() {
                    ui.horizontal_wrapped(|ui| {
                        words(ui, &label, TextRole::Body, true, &theme);
                        words(ui, &value, TextRole::Body, false, &theme);
                    });
                    ui.add_space(theme.space(Space::P8));
                }
            }
            SettingsItem::Note(text) if needle.is_empty() => {
                words(ui, text, TextRole::Body, true, &theme);
                ui.add_space(theme.space(Space::P8));
            }
            SettingsItem::Table(id) if needle.is_empty() => {
                if let Some(table) = cx.catalog.tables.get(id).cloned() {
                    if table.rows.is_empty() {
                        words(ui, &table.empty, TextRole::Body, true, &theme);
                    } else {
                        egui::Grid::new(("sue-table", id.as_str()))
                            .striped(false)
                            .spacing([theme.space(Space::P16), theme.space(Space::P4)])
                            .show(ui, |ui| {
                                for column in &table.columns {
                                    ui::heading(ui, column, &theme);
                                }
                                ui.end_row();
                                for row in &table.rows {
                                    for cell in row {
                                        words(ui, cell, TextRole::Body, false, &theme);
                                    }
                                    ui.end_row();
                                }
                            });
                    }
                    ui.add_space(theme.space(Space::P8));
                }
            }
            SettingsItem::Actions(buttons) if needle.is_empty() => {
                ui.horizontal_wrapped(|ui| {
                    for button in buttons {
                        let response = ui::button(
                            ("sue-settings-action", button.command.as_str()),
                            &button.label,
                        )
                        .show(ui, &theme);
                        if ui::tooltip(response, &Tip::new(&button.label), &theme).clicked() {
                            match &button.applet {
                                // A studio's own dialog: over the studio,
                                // with Settings out of the way.
                                Some(applet) => {
                                    if let Ok(applet) = sue_wm::AppletId::new(applet) {
                                        cx.request(ShellRequest::CloseWindow);
                                        cx.request(ShellRequest::Open(applet.clone()));
                                        cx.request(ShellRequest::AppletCommand {
                                            applet,
                                            command: button.command.clone(),
                                        });
                                    }
                                }
                                None => {
                                    cx.request(ShellRequest::Command(button.command.clone()));
                                }
                            }
                        }
                    }
                });
                ui.add_space(theme.space(Space::P8));
            }
            SettingsItem::Keys(id) => self.keys_ui(ui, id, needle, cx),
            SettingsItem::Icons if needle.is_empty() => self.icons_ui(ui, cx),
            SettingsItem::Packages if needle.is_empty() => self.packages_ui(ui, cx),
            SettingsItem::Presets if needle.is_empty() => {
                ui.horizontal_wrapped(|ui| {
                    for preset in cx.catalog.presets.clone() {
                        let active = preset.is_active(cx.rice());
                        let response = ui::toggle_button(
                            ("sue-preset", preset.name.as_str()),
                            &preset.name,
                            active,
                        )
                        .show(ui, &theme);
                        let help = tr!("preset-hint");
                        let response =
                            ui::tooltip(response, &Tip::new(&preset.name).help(&help), &theme);
                        if response.clicked() && !active {
                            let txn = preset.transaction(cx.rice());
                            if let Err(error) = cx.apply(RiceEdit(txn)) {
                                self.error = Some(error.to_string());
                            }
                        }
                    }
                });
                ui.add_space(theme.space(Space::P8));
            }
            _ => {}
        }
    }
}

/// What a number's controls did this frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberChange {
    None,
    /// Typed, stepped by a key or clicked: one undo step.
    Set,
    /// Dragged: a preview.
    Dragged,
    /// A drag ended: the preview becomes one undo step.
    Released,
}

/// A number's edit: live while dragged, one undo step on release.
fn number_edit(
    change: NumberChange,
    path: String,
    value: RiceValue,
    changed: bool,
) -> Option<Edit> {
    match change {
        NumberChange::Released => Some(Edit::Release(path)),
        NumberChange::Dragged if changed => Some(Edit::Preview(path, value)),
        NumberChange::Set if changed => Some(Edit::Set(path, value)),
        _ => None,
    }
}

impl SueApplet for Settings {
    fn manifest(&self) -> AppletManifest {
        let mut manifest = AppletManifest::new(
            ID,
            "Settings",
            AppletRole::Window,
            sue_wm::icons::Icon::Settings,
        )
        .localized("settings");
        manifest.summary = "Everything you can change in Sue.".to_owned();
        manifest
    }

    fn picked(
        &mut self,
        pick: &sue_wm::FilePick,
        path: &std::path::Path,
        cx: &mut AppletContext<'_>,
    ) {
        self.icons.picked(pick, path, cx);
        self.packages.picked(pick, path, cx);
    }

    fn navigate(&mut self, target: &str) -> bool {
        // A deep link shows its page, not the last search.
        self.pending = Some(target.to_owned());
        self.key_editor = keys::Editor::default();
        self.recording = None;
        self.filter.clear();
        self.notice = None;
        true
    }

    fn captures_keys(&self) -> bool {
        self.recording.is_some() && self.recorder.state().armed
    }

    fn window_ui(&mut self, ui: &mut Ui, cx: &mut AppletContext<'_>) {
        let theme = cx.theme.clone();
        let pages = all_pages(cx.catalog, cx.rice());
        // Closing the sheet discards a rehearsal, even on reopening it
        // without a deep link. Never resume a hidden key capture.
        let pass = ui.ctx().cumulative_pass_nr();
        if self
            .last_pass
            .replace(pass)
            .is_some_and(|last| pass > last + 1)
        {
            self.key_editor = keys::Editor::default();
            self.recording = None;
            self.notice = None;
        }
        // A click away, including on the window close button, ends capture.
        if ui.input(|input| input.pointer.any_pressed()) {
            self.recording = None;
        }
        self.words = pages
            .iter()
            .flat_map(|page| page.search.iter().cloned())
            .collect();
        // A page by its id opens it; anything else shows the list of pages.
        if let Some(target) = self.pending.take() {
            match pages.iter().position(|page| page.answers(&target)) {
                Some(index) => {
                    self.page = index;
                    self.opened = true;
                }
                None => self.opened = false,
            }
        }
        self.page = self.page.min(pages.len().saturating_sub(1));
        let full = ui.max_rect();
        let form = cx.view.form_factor;
        // Fingers get the touch sizes on a phone and a tablet: rows and
        // controls 44 points tall.
        let density = match form {
            FormFactor::Desktop => Density::of(ui),
            FormFactor::Tablet | FormFactor::Mobile => Density::Touch,
        };
        density.scope(ui, |ui| self.sheet_ui(ui, full, form, &pages, cx, &theme));
        self.recorder = Recorder::of(ui.ctx());
        self.recorder.arm(self.recording.is_some(), pass);
    }
}

impl Settings {
    /// The window's body at the density chosen for the screen.
    fn sheet_ui(
        &mut self,
        ui: &mut Ui,
        full: egui::Rect,
        form: FormFactor,
        pages: &[SettingsPage],
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let margin = theme.space(Space::P12);
        // An upright phone, or any sheet too narrow for two panes, lists
        // the pages and opens one at a time; wider sheets (a phone on its
        // side too) keep the list at the left, sized to the sheet.
        let upright = full.height() >= full.width();
        let narrow = full.width() < theme.space(Space::P48) * 14.0;
        if (form == FormFactor::Mobile && upright) || narrow {
            self.stacked = true;
            // A wide sheet can start an edit without opening a stacked
            // page. Keep its Apply and Cancel controls in reach on resize.
            self.opened |= self.key_editor.dirty() || self.recording.is_some();
            let mut body = ui.new_child(egui::UiBuilder::new().max_rect(full.shrink(margin)));
            if self.opened || !self.filter.trim().is_empty() {
                if body
                    .add_enabled_ui(!self.key_editor.dirty(), |ui| back_row(ui, theme))
                    .inner
                {
                    self.recording = None;
                    self.opened = false;
                    self.filter.clear();
                }
                self.page_ui(&mut body, pages, cx);
            } else {
                self.filter_box(&mut body, theme);
                body.add_space(theme.space(Space::P8));
                ScrollView::vertical("sue-settings-list").show(&mut body, theme, |ui| {
                    if let Some(index) = page_list(ui, pages, None, true, theme) {
                        self.page = index;
                        self.opened = true;
                    }
                });
            }
            return;
        }
        self.stacked = false;
        let width = if form == FormFactor::Desktop {
            theme.settings_sidebar_width
        } else {
            (full.width() * 0.3).clamp(theme.space(Space::P48) * 4.5, theme.space(Space::P48) * 7.5)
        };
        // The sidebar: the filter, then the pages, one row of the
        // density's height each, the chosen one filled; a hairline
        // between it and the page.
        let sidebar = egui::Rect::from_min_size(full.min, vec2(width, full.height()));
        let pane = egui::Rect::from_min_max(egui::pos2(sidebar.right(), full.top()), full.max);
        ui.painter()
            .rect_filled(sidebar, egui::CornerRadius::ZERO, theme.surface(1));
        ui.painter().vline(
            ui::snap_line(sidebar.right()),
            full.y_range(),
            theme.hairline(),
        );

        let pad = theme.space(Space::P8);
        let mut side = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
            sidebar.min + vec2(pad, pad),
            egui::pos2(sidebar.right() - pad, sidebar.bottom()),
        )));
        // Keep a draft out of the global filter's immediate-edit rows.
        if self.key_editor.dirty() {
            side.disable();
        }
        self.filter_box(&mut side, theme);
        side.add_space(pad);
        side.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
        let chosen = self.filter.trim().is_empty().then_some(self.page);
        ScrollView::vertical("sue-settings-pages").show(&mut side, theme, |ui| {
            ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
            if let Some(index) = page_list(ui, pages, chosen, false, theme) {
                self.page = index;
                // Keep the chosen page open when a scale change folds the
                // sidebar into the single-page layout.
                self.opened = true;
                self.recording = None;
                self.notice = None;
                self.filter.clear();
            }
        });

        let pad = Density::of(ui).padding();
        let mut right = ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_max(
            pane.min + vec2(pad, pad),
            egui::pos2(pane.right() - pad, pane.bottom()),
        )));
        let _ = margin;
        self.page_ui(&mut right, pages, cx);
    }
}

/// The list of Settings pages, one row each; returns the one clicked.
/// `arrows` marks each row as opening a page (on a phone).
fn page_list(
    ui: &mut Ui,
    pages: &[SettingsPage],
    chosen: Option<usize>,
    arrows: bool,
    theme: &Theme,
) -> Option<usize> {
    let mut clicked = None;
    for (index, page) in pages.iter().enumerate() {
        let on = chosen == Some(index);
        let row = ui::list_row(("sue-settings-page", page.id.as_str()), &page.title)
            .selected(on)
            .show(ui, theme);
        let rect = row.response.rect;
        if arrows {
            let side = Density::of(ui).icon();
            let mark = egui::Rect::from_center_size(
                egui::pos2(
                    rect.right() - theme.space(Space::P8) - side / 2.0,
                    rect.center().y,
                ),
                egui::Vec2::splat(side),
            );
            sue_wm::icons::paint(ui.painter(), mark, Icon::ChevronRight, theme.text_muted());
        }
        let help = tr!("open-page-hint");
        let response = ui::tooltip(row.response, &Tip::new(&page.title).help(&help), theme);
        if response.clicked() {
            clicked = Some(index);
        }
    }
    clicked
}

/// A phone's way back to the list of pages; `true` when tapped.
fn back_row(ui: &mut Ui, theme: &Theme) -> bool {
    let label = tr!("all-settings");
    let row = ui::list_row("sue-settings-back", &label)
        .icon(Icon::ChevronLeft)
        .show(ui, theme);
    ui::tooltip(row.response, &Tip::new(&label), theme).clicked()
}

/// `true` while `group` is to be shown: always, or while the setting it
/// waits for holds its value.
fn shows(group: &SettingsGroup, rice: &RiceSchema) -> bool {
    group
        .when
        .as_ref()
        .is_none_or(|(path, value)| rice.get_str(path) == Some(value.as_str()))
}

impl Settings {
    /// `true` when `item` has something the lower-cased `needle` finds.
    fn item_finds(&self, item: &SettingsItem, needle: &str, cx: &AppletContext<'_>) -> bool {
        match item {
            SettingsItem::Keys(id) => cx.catalog.keymap(id).is_some_and(|map| {
                let resolved = keys::resolve(cx.rice(), map, &cx.catalog.keymaps);
                map.groups.iter().any(|group| {
                    group.commands.iter().any(|command| {
                        let chords = resolved
                            .rows
                            .iter()
                            .find(|(name, _)| name == &command.command)
                            .map(|(_, chords)| chords.clone())
                            .unwrap_or_default();
                        keys::finds(
                            needle,
                            &group.title,
                            &command.label,
                            &command.command,
                            &chords,
                        )
                    })
                })
            }),
            _ => entries_of(cx.rice(), item)
                .iter()
                .any(|entry| matches(entry, needle, &self.words)),
        }
    }

    /// A group's title that opens and closes it; `true` while it is open.
    /// `closed` is how it starts; a filter opens every group it finds.
    fn fold(&mut self, ui: &mut Ui, key: &str, title: &str, closed: bool, theme: &Theme) -> bool {
        let flipped = self.flipped.contains(key);
        let open = !closed || flipped;
        let row = ui::tree_row(("sue-settings-fold", key), title)
            .expanded(open)
            .show(ui, theme);
        let help = if open {
            tr!("fold-close-hint")
        } else {
            tr!("fold-open-hint")
        };
        let response = ui::tooltip(row.response, &Tip::new(title).help(&help), theme);
        if (response.clicked() || row.toggled) && closed {
            if flipped {
                self.flipped.remove(key);
            } else {
                self.flipped.insert(key.to_owned());
            }
        }
        open
    }

    fn filter_box(&mut self, ui: &mut Ui, theme: &Theme) {
        let hint = tr!("filter-settings-ellipsis");
        let name = tr!("filter-settings");
        let response = ui::search_field("sue-settings-filter", &mut self.filter)
            .hint(&hint)
            .label(&name)
            .show(ui, theme);
        if response.changed() {
            self.recording = None;
        }
        let help = tr!("filter-settings-hint");
        ui::tooltip(response, &Tip::new(&name).help(&help), theme);
    }

    fn reset_all_label(&self) -> String {
        if self.confirm_reset {
            tr!("settings-reset-all-confirm")
        } else {
            tr!("settings-reset-all")
        }
    }

    // Measure localized labels at this density. A long page title must
    // never sit underneath a reset button, even when the button is disabled.
    fn heading_width(
        &self,
        ui: &Ui,
        title: &str,
        page: Option<&SettingsPage>,
        theme: &Theme,
    ) -> f32 {
        let mut width = ui
            .painter()
            .layout_no_wrap(
                title.to_owned(),
                theme.text_font(TextRole::Heading),
                theme.text,
            )
            .size()
            .x;
        if let Some(page) = page {
            let button = |label: &str| {
                theme.space(Space::P8)
                    + ui::button("measure", label)
                        .size(ui.painter(), theme, Density::of(ui))
                        .x
            };
            width += button(&tr!("settings-reset-page"));
            if page.id == ADVANCED_PAGE {
                width += button(&self.reset_all_label());
            }
        }
        width
    }

    fn page_heading(
        &mut self,
        ui: &mut Ui,
        title: &str,
        page: Option<&SettingsPage>,
        cx: &mut AppletContext<'_>,
    ) {
        let theme = cx.theme.clone();
        if self.heading_width(ui, title, page, &theme) > ui.available_width() {
            words(ui, title, TextRole::Heading, false, &theme);
            if let Some(page) = page {
                ui.add_space(theme.space(Space::P4));
                self.reset_buttons(ui, page, cx, true);
            }
        } else {
            let density = Density::of(ui);
            let row = density.row();
            let width = ui.available_width();
            let (header, _) = ui.allocate_exact_size(vec2(width, row), Sense::hover());
            let heading = ui.painter().layout_no_wrap(
                title.to_owned(),
                theme.text_font(TextRole::Heading),
                theme.text,
            );
            ui.painter().galley(
                egui::pos2(
                    header.left(),
                    ui::cap_centered_top(header.center().y, TextRole::Heading.size()),
                ),
                heading,
                theme.text,
            );
            // Back to how Sue ships: this page, or (on Advanced) everything,
            // asked twice.
            if let Some(page) = page {
                let mut buttons = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(header)
                        .layout(Layout::right_to_left(Align::Center)),
                );
                self.reset_buttons(&mut buttons, page, cx, false);
            }
        }
        if let Some(error) = self.error.clone() {
            ui.add_space(theme.space(Space::P8));
            ui.horizontal_wrapped(|ui| {
                let side = theme.text_size(TextRole::Body);
                let (mark, _) = ui.allocate_exact_size(egui::Vec2::splat(side), Sense::hover());
                sue_wm::icons::paint(ui.painter(), mark, Icon::Warning, theme.text);
                words(ui, &error, TextRole::Body, false, &theme);
            });
        }
        if let Some(notice) = self.notice.clone() {
            ui.add_space(theme.space(Space::P8));
            words(ui, &notice, TextRole::Body, false, &theme);
        }
        ui.add_space(theme.space(Space::P16));
    }

    /// The open page's title and its groups of settings, or every page's
    /// settings that match the filter. The title row holds the page's
    /// name in Heading and, at its right, Reset This Page (and on the
    /// Advanced page Reset All Settings). Each group starts with its
    /// name in Title; a hairline parts one group from the next.
    fn page_ui(&mut self, ui: &mut Ui, pages: &[SettingsPage], cx: &mut AppletContext<'_>) {
        let theme = cx.theme.clone();
        let needle = self.filter.trim().to_lowercase();
        if needle.is_empty()
            && pages
                .get(self.page)
                .is_some_and(|page| page.id == "keymaps")
        {
            self.shortcut_page(ui, cx);
            return;
        }
        let title = if needle.is_empty() {
            pages
                .get(self.page)
                .map_or_else(String::new, |page| page.title.clone())
        } else {
            tr!("results-for", filter = self.filter.trim())
        };
        let page = pages.get(self.page).filter(|_| needle.is_empty());
        // Keep enough height for an entire touch row, its explanation and
        // the control. At high zoom put the title inside the same scroller.
        let scroll_heading = ui.available_height() < 4.0 * Density::of(ui).row()
            || self.heading_width(ui, &title, page, &theme) > ui.available_width()
            || self.error.is_some()
            || self.notice.is_some();
        if !scroll_heading {
            self.page_heading(ui, &title, page, cx);
        }
        let shown: Vec<&SettingsPage> = if needle.is_empty() {
            pages.get(self.page).into_iter().collect()
        } else {
            pages.iter().collect()
        };
        let salt = ("sue-settings-scroll", self.page, needle.is_empty());
        ScrollView::vertical(salt).show(ui, &theme, |ui| {
            // A gutter at the right for the scroll bar, which lies over
            // what it scrolls.
            ui.set_max_width(ui.available_width() - theme.space(Space::P16));
            ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
            if scroll_heading {
                self.page_heading(ui, &title, page, cx);
            }
            let mut first = true;
            for page in shown {
                for group in &page.groups {
                    if !shows(group, cx.rice()) {
                        continue;
                    }
                    let visible = needle.is_empty()
                        || group
                            .items
                            .iter()
                            .any(|item| self.item_finds(item, &needle, cx));
                    if !visible {
                        continue;
                    }
                    if !first {
                        ui.add_space(theme.space(Space::P8));
                        let (line, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), ui::hairline_width()),
                            Sense::hover(),
                        );
                        ui.painter().hline(
                            line.x_range(),
                            ui::snap_line(line.center().y),
                            theme.hairline(),
                        );
                        ui.add_space(theme.space(Space::P16));
                    }
                    first = false;
                    if group.advanced {
                        let key = format!("{}/{}", page.id, group.title);
                        if !self.fold(ui, &key, &group.title, needle.is_empty(), &theme) {
                            continue;
                        }
                    } else {
                        let (title, _) = ui.allocate_exact_size(
                            vec2(ui.available_width(), TextRole::Title.line_height()),
                            Sense::hover(),
                        );
                        let galley = ui.painter().layout_no_wrap(
                            group.title.clone(),
                            theme.text_font(TextRole::Title),
                            theme.text,
                        );
                        ui.painter().galley(
                            egui::pos2(
                                title.left(),
                                ui::cap_centered_top(title.center().y, TextRole::Title.size()),
                            ),
                            galley,
                            theme.text,
                        );
                    }
                    ui.add_space(theme.space(Space::P8));
                    for item in &group.items {
                        self.item(ui, item, &needle, cx);
                    }
                }
            }
            ui.add_space(theme.space(Space::P16));
        });
    }

    /// Reset This Page, a quiet button, and on the Advanced page Reset
    /// All Settings (asked twice). Stack them when the title needs its own row.
    fn reset_buttons(
        &mut self,
        ui: &mut Ui,
        page: &SettingsPage,
        cx: &mut AppletContext<'_>,
        stacked: bool,
    ) {
        let theme = cx.theme.clone();
        let show = |ui: &mut Ui, button: ui::Button<'_>| {
            if stacked {
                let mut size = button.size(ui.painter(), &theme, Density::of(ui));
                size.x = size.x.min(ui.available_width());
                let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
                button.show_at(ui, rect, &theme)
            } else {
                button.show(ui, &theme)
            }
        };
        let on_page: Vec<RiceEntry> = page
            .groups
            .iter()
            .flat_map(|group| &group.items)
            .flat_map(|item| entries_of(cx.rice(), item))
            .cloned()
            .collect();
        let page_changes = changed(&on_page, cx.rice());
        let mut reset = None;
        ui.spacing_mut().item_spacing.x = theme.space(Space::P8);
        let label = tr!("settings-reset-page");
        let help = tr!("settings-reset-page-hint");
        if show(
            ui,
            ui::button("sue-settings-reset-page", &label)
                .ghost()
                .enabled(!page_changes.is_empty())
                .hint(&help),
        )
        .clicked()
        {
            reset = Some(page_changes.clone());
        }
        if page.id == ADVANCED_PAGE {
            let all_changes = changed(cx.rice().entries(), cx.rice());
            let label = self.reset_all_label();
            let help = tr!("settings-reset-all-hint");
            let button = ui::button("sue-settings-reset-all", &label)
                .enabled(!all_changes.is_empty())
                .hint(&help);
            let button = if self.confirm_reset {
                button.danger()
            } else {
                button.ghost()
            };
            if show(ui, button).clicked() {
                if self.confirm_reset {
                    reset = Some(all_changes.clone());
                    self.confirm_reset = false;
                } else {
                    self.confirm_reset = true;
                }
            }
        } else {
            self.confirm_reset = false;
        }
        if let Some(reset) = reset {
            self.reset(cx, reset);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_codec_table_reads_from_the_language_database() {
        for codec in sue_io::builtin_codecs() {
            assert!(
                sue_lang::has_english("io", codec.abilities),
                "io.ftl lacks {}",
                codec.abilities
            );
        }
    }

    #[test]
    fn every_setting_has_a_default_to_go_back_to() {
        let rice = every_setting();
        let missing: Vec<&str> = rice
            .entries()
            .iter()
            .map(RiceEntry::path)
            .filter(|path| default_of(path).is_none())
            .collect();
        assert!(missing.is_empty(), "no shipped value for {missing:?}");
        let mut changed_rice = every_setting();
        let path = "updates.check_automatically";
        let shipped = default_of(path).unwrap();
        let other = match shipped {
            RiceValue::Bool(on) => RiceValue::Bool(!on),
            _ => panic!("a switch"),
        };
        changed_rice.set(path, other).unwrap();
        let back = changed(changed_rice.entries(), &changed_rice);
        assert_eq!(back, vec![(path.to_owned(), shipped)]);
        assert!(changed(rice.entries(), &rice).is_empty(), "as shipped");
    }

    #[test]
    fn choices_read_like_words() {
        assert_eq!(choice_label("high-refresh"), "High refresh");
    }

    #[test]
    fn scale_choices_show_percentages_and_no_automatic_mode() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let path = sue_wm::scale::UI_SCALE_KEY;
        assert_eq!(choice_of(path, "75"), "75%");
        let rice = every_setting();
        let description = description_of(rice.entry(path).unwrap()).unwrap();
        assert!(!description.to_lowercase().contains("auto"));
    }

    /// Every setting Sue declares, with its English name, description and
    /// choices.
    fn every_setting() -> RiceSchema {
        let mut rice = RiceSchema::parse(sue_rice::DEFAULT_RICE).expect("the shipped rice parses");
        sue_wm::register_rice(&mut rice).expect("the shell's settings register");
        rice.register_all(&crate::engine::shell_declarations())
            .expect("the engine's settings register");
        rice.register_all(
            &crate::applets::launchpad()
                .expect("the built-in applets install")
                .rice_declarations(),
        )
        .expect("the applets' settings register");
        rice
    }

    /// The `rice.ftl` lines of `entry` in English.
    fn english_of(entry: &RiceEntry) -> String {
        let mut out = format!("{} = {}\n", rice_message(entry.path()), entry.label());
        if let Some(description) = entry.description() {
            out.push_str(&format!("    .description = {description}\n"));
        }
        if let RiceParameter::EnumChoice { options, .. } = entry.parameter() {
            for option in options {
                if named_choice(option) {
                    out.push_str(&format!("    .{option} = {}\n", choice_label(option)));
                }
            }
        }
        out
    }

    #[test]
    fn every_setting_reads_its_english_from_the_language_database() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let rice = every_setting();
        let mut wrong = Vec::new();
        let mut same = Vec::new();

        let mut file = String::new();
        let mut section = "";
        for entry in rice.entries() {
            if entry.section() != section {
                section = entry.section();
                file.push_str(&format!("\n## [{section}]\n\n"));
            }
            file.push_str(&english_of(entry));
            // What people read may say it in plainer words than the
            // declaration (the settings file's own comment); every such
            // line is in the ledger of reworded lines.
            let message = rice_message(entry.path());
            let reworded = REWORDED.contains(&("rice", message.as_str()));
            let as_declared = label_of(entry) == entry.label()
                && description_of(entry).as_deref() == entry.description();
            let mut fine = sue_lang::has("rice", &message) && (reworded || as_declared);
            if let Some(description) = entry.description() {
                let key = format!("{message}.description");
                fine &= sue_lang::has("rice", &key)
                    && (reworded || sue_lang::text("rice", &key) == description);
            }
            if reworded && as_declared {
                same.push(message.clone());
            }
            if let RiceParameter::EnumChoice { options, .. } = entry.parameter() {
                for option in options {
                    if named_choice(option) {
                        let key = format!("{}.{option}", rice_message(entry.path()));
                        fine &= sue_lang::has("rice", &key);
                    }
                }
            }
            if !fine {
                wrong.push(english_of(entry));
            }
        }
        assert!(
            wrong.is_empty(),
            "crates/sue-lang/locales/en/rice.ftl lacks or differs from these settings; \
             the lines they need:\n\n{}\nThe whole file reads:\n{file}",
            wrong.join("")
        );
        assert!(
            same.is_empty(),
            "reworded, yet the English is the declaration's again: take {same:?} out of REWORDED"
        );
    }

    /// Lines whose English was reworded into plain words by 0.0.8 (P3-15),
    /// as (namespace, key): the work list of the translation pass at the
    /// end of the release (owner note 13). Until then the other languages
    /// keep the translation they had, which names the same setting in the
    /// older words; the pass translates the new words and takes the key
    /// out of this list.
    const REWORDED: &[(&str, &str)] = &[
        ("settings", "applet-summary"),
        ("sue", "could-not-save-the-rice"),
        ("sue", "rice-file-has-error"),
        ("sue", "rice-file-matches-what-sue-shows"),
        ("sue", "export-rice"),
        ("sue", "over-mib-limit-io-max-ingest"),
        ("rice", "display-ui_scale"),
        ("rice", "display-interface"),
        ("rice", "display-gpu_preference"),
        ("rice", "colors-void"),
        ("rice", "colors-panel"),
        ("rice", "colors-pill"),
        ("rice", "colors-hover"),
        ("rice", "colors-active"),
        ("rice", "colors-border"),
        ("rice", "colors-border_active"),
        ("rice", "colors-muted"),
        ("rice", "colors-selection"),
        ("rice", "colors-selection_text"),
        ("rice", "colors-grid"),
        ("rice", "input-wheel_line_px"),
        ("rice", "io-convert_dir"),
        ("rice", "packages-require_signatures"),
        ("rice", "sue_paint-materials_dir"),
        ("rice", "sue_paint-touch_mode"),
        ("rice", "sue_paint_keys-window_quick_access_at_pointer"),
        ("rice", "sue_paint-pen_pressure"),
        ("rice", "sue_paint-shift_line"),
        ("rice", "sue_paint-two_finger_tap"),
        ("rice", "sue_paint-three_finger_tap"),
        ("rice", "sue_paint-finger_draws"),
        ("rice", "sue_paint-two_finger_swipe"),
        ("rice", "sue_paint-two_finger_pinch"),
        ("rice", "sue_paint-two_finger_rotation"),
        ("rice", "sue_paint-brush_cursor"),
        ("rice", "sue_paint-vertical_gutter"),
        ("rice", "sue_paint-horizontal_gutter"),
        ("rice", "sue_paint-selection_layer_opacity"),
        ("rice", "sue_paint-rotate_step"),
        ("rice", "sue_paint-language"),
        ("rice", "sue_paint-custom_key_1"),
        ("rice", "sue_paint-custom_key_2"),
        ("rice", "sue_paint-custom_key_3"),
        ("rice", "sue_paint-custom_key_4"),
        ("rice", "sue_paint-custom_key_5"),
        ("rice", "sue_paint-custom_key_6"),
        ("rice", "sue_paint-custom_key_7"),
        ("rice", "keys-command_palette"),
        ("rice", "keys-command_palette_alt"),
        ("rice", "keys-open_settings"),
        ("rice", "keys-open_file"),
        ("rice", "keys-redo_alt"),
        // Lines under a setting that said its name again read empty, and
        // Settings shows none (0.0.9).
        ("rice", "io-jpeg_quality"),
        ("rice", "audio-volume"),
        ("rice", "keys-save"),
        ("rice", "keys-quit"),
        ("rice", "keys-undo"),
        ("rice", "keys-redo"),
        // The Hub became Sue START, and the window title says Sue (0.0.9).
        ("wm", "hub"),
        ("wm", "sue-hub-every-studio-tool-files"),
        ("wm", "go-to-the-hub"),
        ("wm", "menu-back-to-hub"),
        ("settings", "sue-opens-hub-straight-into-studio"),
        ("settings", "hub-studios"),
        ("settings", "hub-tools"),
        ("settings", "sue-keeps-work-you-have-not"),
        ("paint", "back-to-the-hub"),
        // One name for Sue START everywhere (0.0.9).
        ("paint", "studio-return-home"),
        (
            "paint",
            "pref-sue-keeps-unsaved-work-this-often-and-the-hub-of",
        ),
        ("paint", "paint-window-title"),
        ("paint", "paint-window-title-empty"),
    ];

    /// The language files of every language but English, as (language,
    /// namespace, text).
    fn translations() -> Vec<(String, String, String)> {
        let locales =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/sue-lang/locales");
        let mut found = Vec::new();
        for language in std::fs::read_dir(&locales)
            .expect("the languages")
            .flatten()
        {
            let tag = language.file_name().to_string_lossy().into_owned();
            if tag == sue_lang::ENGLISH {
                continue;
            }
            for file in std::fs::read_dir(language.path())
                .expect("a language")
                .flatten()
            {
                let name = file.file_name().to_string_lossy().into_owned();
                if let Some(namespace) = name.strip_suffix(".ftl") {
                    let text = std::fs::read_to_string(file.path()).expect("a language file");
                    found.push((tag.clone(), namespace.to_owned(), text));
                }
            }
        }
        found
    }

    #[test]
    fn the_ledger_of_reworded_lines_names_english_lines_once() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        for (index, (namespace, key)) in REWORDED.iter().enumerate() {
            assert!(sue_lang::has(namespace, key), "{namespace} {key}");
            assert!(
                !REWORDED[..index].contains(&(*namespace, *key)),
                "{namespace} {key} twice"
            );
        }
    }

    /// The check of the translation pass: it fails while a language keeps
    /// a translation of words the English no longer says. Translation is
    /// off until the end of the release (owner note 13), so it runs then:
    /// `cargo test -p sue -- --ignored reworded`.
    #[test]
    #[ignore = "the translation pass at the end of the release runs it (owner note 13)"]
    fn a_reworded_line_keeps_no_translation_of_its_old_words() {
        let files = translations();
        assert!(files.len() >= 8 * 3, "the language files are found");
        let mut stale = Vec::new();
        for (namespace, key) in REWORDED {
            assert!(sue_lang::has(namespace, key), "{namespace} {key}");
            for (language, file, text) in &files {
                let defines = text.lines().any(|line| {
                    line.strip_prefix(key)
                        .is_some_and(|rest| rest.trim_start().starts_with('='))
                });
                if file == namespace && defines {
                    stale.push(format!("{language}/{namespace}.ftl: {key}"));
                }
            }
        }
        assert!(
            stale.is_empty(),
            "a translation of words the English no longer says:\n{}",
            stale.join("\n")
        );
    }

    /// Settings as Sue boots: every page, with what no page claims folded
    /// into Advanced.
    fn booted() -> (crate::engine::Engine, Vec<SettingsPage>, std::path::PathBuf) {
        let (host, root) = crate::engine::tests::temp_host("settings-pages");
        let engine = crate::engine::Engine::boot(&host).expect("Sue boots");
        let pages = all_pages(&engine.catalog, &engine.world.rice);
        (engine, pages, root)
    }

    #[test]
    fn no_setting_has_two_rows_and_every_setting_has_one() {
        let (engine, pages, root) = booted();
        let rice = &engine.world.rice;
        let mut rows: Vec<String> = Vec::new();
        for page in &pages {
            for item in page.claims() {
                rows.extend(
                    entries_of(rice, item)
                        .iter()
                        .map(|entry| entry.path().to_owned()),
                );
            }
        }
        for map in &engine.catalog.keymaps {
            rows.extend(
                rice.entries()
                    .iter()
                    .filter(|entry| entry.section() == map.section)
                    .map(|entry| entry.path().to_owned()),
            );
        }
        let mut twice: Vec<&String> = rows
            .iter()
            .filter(|path| rows.iter().filter(|other| other == path).count() > 1)
            .collect();
        twice.dedup();
        assert!(twice.is_empty(), "rows shown twice: {twice:?}");
        for entry in rice.entries() {
            assert!(
                rows.iter().any(|row| row == entry.path()),
                "{} has no row",
                entry.path()
            );
        }
        // Sue's own pages, the studios' own, then the rest; no MCP page.
        let ids: Vec<&str> = pages.iter().map(|page| page.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "general",
                "language",
                "appearance",
                "display",
                "audio",
                "files",
                sue_paint::ID,
                "keymaps",
                "packages",
                ADVANCED_PAGE,
            ]
        );
        // The deep links of before still open their pages.
        assert!(
            engine
                .catalog
                .page("studios")
                .is_some_and(|page| page.id == sue_paint::ID)
        );
        assert_eq!(
            pages.last().map(|page| page.groups.len()),
            Some(1),
            "nothing unclaimed"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_row_and_group_reads_english() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let (engine, pages, root) = booted();
        let rice = &engine.world.rice;
        for page in &pages {
            assert!(!page.title.trim().is_empty(), "{}", page.id);
            for group in &page.groups {
                assert!(
                    !group.title.trim().is_empty(),
                    "{} has a group with no title",
                    page.id
                );
                for item in &group.items {
                    for entry in entries_of(rice, item) {
                        assert!(
                            sue_lang::has("rice", &rice_message(entry.path())),
                            "{} has no English name",
                            entry.path()
                        );
                    }
                    if let SettingsItem::Keys(id) = item {
                        let map = engine.catalog.keymap(id).expect("its key map");
                        for command in map.commands() {
                            assert!(!command.label.trim().is_empty(), "{}", command.command);
                            assert_ne!(
                                command.label, command.command,
                                "{} reads as a name",
                                command.command
                            );
                        }
                    }
                }
            }
        }
        // The two studios' shortcuts are grouped as their menus are.
        let paint = engine
            .catalog
            .keymap(sue_paint::ID)
            .expect("Sue Paint's keys");
        let titles: Vec<&str> = paint
            .groups
            .iter()
            .map(|group| group.title.as_str())
            .collect();
        assert_eq!(titles.first(), Some(&"File"), "{titles:?}");
        assert!(
            titles.contains(&"Edit") && titles.contains(&"Tools"),
            "{titles:?}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_key_held_twice_is_marked_on_both_rows_and_can_be_taken_back() {
        let (engine, _, root) = booted();
        let mut rice = engine.world.rice.clone();
        let map = engine
            .catalog
            .keymap(sue_paint::ID)
            .expect("Sue Paint's keys")
            .clone();
        let maps = engine.catalog.keymaps.clone();
        let before = keys::resolve(&rice, &map, &maps);
        let r: sue_rice::Keybind = "R".parse().unwrap();
        assert!(keys::others(&before, "brush.bigger", &r).is_empty());
        // Bigger Brush on R as well as ]: both rows say who else holds it.
        let (path, value) = sue_wm::shortcuts::bind(
            &rice,
            &map.section,
            "brush.bigger",
            &"] or R".parse().unwrap(),
        );
        rice.set(&path, value).unwrap();
        let now = keys::resolve(&rice, &map, &maps);
        assert_eq!(
            keys::others(&now, "brush.bigger", &r),
            [keys::Holder::Command("tool.rotate".to_owned())]
        );
        assert_eq!(
            keys::others(&now, "tool.rotate", &r),
            [keys::Holder::Command("brush.bigger".to_owned())]
        );
        // The offer takes R from Rotate and leaves Bigger Brush whole.
        let other = keys::Holder::Command("tool.rotate".to_owned());
        let Some(Edit::Set(path, value)) = keys::take_from(&rice, &map, &maps, &other, &r) else {
            panic!("an edit");
        };
        rice.set(&path, value).unwrap();
        let after = keys::resolve(&rice, &map, &maps);
        assert!(keys::others(&after, "brush.bigger", &r).is_empty());
        let chords = |name: &str| {
            after
                .rows
                .iter()
                .find(|(command, _)| command == name)
                .map(|(_, chords)| chords.to_string())
        };
        assert_eq!(chords("tool.rotate").as_deref(), Some(""));
        assert_eq!(chords("brush.bigger").as_deref(), Some("] or R"));
        // A command that ships with no key can be given one, and its row
        // is marked like any other.
        let unkeyed = map
            .commands()
            .find(|command| command.defaults.is_empty())
            .expect("a command without a key")
            .command
            .clone();
        let (path, value) =
            sue_wm::shortcuts::bind(&rice, &map.section, &unkeyed, &"]".parse().unwrap());
        rice.set(&path, value).unwrap();
        let bracket: sue_rice::Keybind = "]".parse().unwrap();
        assert_eq!(
            keys::others(&keys::resolve(&rice, &map, &maps), &unkeyed, &bracket),
            [keys::Holder::Command("brush.bigger".to_owned())]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Sue's own keys run before a studio's, so a studio's command on one
    /// of them never runs: both rows say so, and either can let go.
    #[test]
    fn a_key_of_sue_and_of_a_studio_is_marked_on_both_rows() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let (engine, _, root) = booted();
        let rice = engine.world.rice.clone();
        let maps = engine.catalog.keymaps.clone();
        let sue = engine.catalog.keymap(SUE_KEYMAP).expect("Sue's keys");
        let paint = engine.catalog.keymap(sue_paint::ID).expect("Sue Paint's");
        assert_eq!(maps[0].id, SUE_KEYMAP, "Sue's own keys come first");
        let tab: sue_rice::Keybind = "Tab".parse().unwrap();
        // Tab ships as the command palette and as Hide All Palettes.
        let on_sue = keys::resolve(&rice, sue, &maps);
        let held = keys::others(&on_sue, "command_palette", &tab);
        let hide = keys::Holder::Other {
            map: sue_paint::ID.to_owned(),
            command: "window.hide_all".to_owned(),
        };
        assert_eq!(held, std::slice::from_ref(&hide));
        assert_eq!(
            keys::holder_label(&hide, sue, &maps),
            "Hide All Palettes in Sue Paint"
        );
        let on_paint = keys::resolve(&rice, paint, &maps);
        let palette = keys::Holder::Other {
            map: SUE_KEYMAP.to_owned(),
            command: "command_palette".to_owned(),
        };
        assert_eq!(keys::others(&on_paint, "window.hide_all", &tab), [palette]);
        // Taken from Sue Paint on Sue's row: Tab is the palette's alone.
        let Some(Edit::Set(path, value)) = keys::take_from(&rice, sue, &maps, &hide, &tab) else {
            panic!("an edit");
        };
        assert_eq!(path, "sue_paint_keys.window_hide_all");
        let mut after = rice.clone();
        after.set(&path, value).unwrap();
        assert!(
            keys::others(&keys::resolve(&after, sue, &maps), "command_palette", &tab).is_empty()
        );
        assert_eq!(
            after
                .get_keybind("keys.command_palette")
                .unwrap()
                .to_string(),
            "Ctrl+Enter or Tab"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_search_finds_a_command_by_its_name_or_its_key() {
        let keys: sue_rice::Keybinds = "Ctrl+E".parse().unwrap();
        assert!(keys::finds(
            "merge",
            "Layer",
            "Merge with Layer Below",
            "layer.merge_down",
            &keys
        ));
        assert!(keys::finds(
            "layer.merge",
            "Layer",
            "Merge",
            "layer.merge_down",
            &keys
        ));
        assert!(keys::finds(
            "ctrl+e",
            "Layer",
            "Merge",
            "layer.merge_down",
            &keys
        ));
        assert!(!keys::finds(
            "ctrl",
            "Layer",
            "Merge",
            "layer.merge_down",
            &keys
        ));
        assert!(keys::finds("", "Layer", "Merge", "layer.merge_down", &keys));
    }

    #[test]
    fn clip_studio_names_find_sue_paints_settings() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let (engine, pages, root) = booted();
        let words: Vec<(String, String)> = pages
            .iter()
            .flat_map(|page| page.search.iter().cloned())
            .collect();
        let cursor = engine
            .world
            .rice
            .entry("sue_paint.brush_cursor")
            .expect("a setting");
        assert!(matches(cursor, "brush-type cursor", &words));
        assert!(!matches(cursor, "brush-type cursor", &[]));
        let _ = std::fs::remove_dir_all(&root);
    }
}

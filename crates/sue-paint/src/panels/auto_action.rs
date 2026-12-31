//! The Auto Action palette: commands recorded into named actions and
//! played back, in sets that can be shared as files.
//!
//! The palette (gaps CTV-3, FGV-16, A25V-26 of the 0.0.8 plan) has a set
//! picker at the top, a row per action with a check box (an action that
//! is off cannot be played) and an arrow that unfolds its steps, each step
//! with a check box of its own (a step that is off is skipped), and
//! buttons at the bottom: Record (which turns into Stop while recording),
//! Play, Preview, New and Delete. New selects an empty action for naming.
//! Only Record starts capturing commands. The palette menu makes, deletes,
//! imports and exports sets. Every action can be given a key (Settings, Keyboard
//! Shortcuts, Auto Action): the key runs `auto.run.<id>`.
//!
//! Recording keeps every command flagged `RECORDABLE` that runs while it
//! lasts, wherever it was run from: the menus, a key, the command bar,
//! Quick Access or a palette's button (gap CT-33), and the strokes drawn
//! on the canvas and the layers dragged in the Layer palette (FGV-16).
//!
//! Each step has a second box: whether the step's dialog shows while the
//! action plays. With it ticked the action waits for the dialog, and
//! Cancel there stops the rest of the action; without it the dialog's
//! settings are taken as they come, as OK would.
//!
//! The sets live in `auto_actions.txt` in Sue Paint's data folder, in the
//! format `docs/paint-auto-action-files.md` describes; an exported set is
//! the same format in a `.sueactions` file. A file without the header
//! is not read.

use egui::{Rect, Ui, pos2, vec2};
use sue_wm::icons::Icon;
use sue_wm::keepsakes::{Keepsake, KeepsakeSource, file_name};
use sue_wm::ui::{Density, Space, Tip, TreeRow};
use sue_wm::{AppletContext, AppletId, FilePick, ShellRequest, Theme};

use crate::studio::SuePaint;

mod on_file;
pub(crate) mod preview;

/// The first line of an Auto Action file.
pub(crate) const HEADER: &str = "sue-auto-actions 1";

/// The extension of an exported set.
pub(crate) const EXTENSION: &str = "sueactions";

/// The family that plays an action by its id: `auto.run.<id>`.
pub(crate) const RUN_PREFIX: &str = "auto.run.";

/// The commands of the Auto Action palette's menu.
pub(crate) const MENU_COMMANDS: [&str; 9] = [
    "auto.preview",
    "auto.new_set",
    "auto.rename_set",
    "auto.delete_set",
    "auto.import_set",
    "auto.export_set",
    "auto.rename",
    "auto.duplicate",
    "auto.restore_defaults",
];

/// A named list of commands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AutoAction {
    pub name: String,
    pub steps: Vec<String>,
    /// What its key is kept under (`auto.run.<id>`): made from its name
    /// once and kept when it is renamed.
    pub id: String,
    /// It is turned off: it cannot be played.
    pub off: bool,
    /// Its steps that are turned off (skipped when played), by place;
    /// shorter than `steps` when the last ones are on.
    pub steps_off: Vec<bool>,
    /// Its steps whose dialog shows while it plays, by place; shorter
    /// than `steps` when the last ones show none.
    pub steps_dialog: Vec<bool>,
    /// The settings each step's dialog had when it was recorded, by
    /// place (empty: none kept); shorter than `steps` when the last ones
    /// keep none. Played, the step's dialog takes them.
    pub steps_settings: Vec<String>,
}

/// One step of an action as it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Step {
    /// The command it runs.
    pub command: String,
    /// Whether its dialog shows (the action waits for it).
    pub dialog: bool,
    /// The settings its dialog takes (see `auto_settings`).
    pub settings: Option<String>,
}

impl AutoAction {
    /// An action named `name` with `steps`, all on.
    pub(crate) fn new(name: &str, steps: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            steps: steps.iter().map(|step| (*step).to_owned()).collect(),
            id: slug(name),
            ..Self::default()
        }
    }

    /// Whether step `index` is on.
    pub(crate) fn step_on(&self, index: usize) -> bool {
        !self.steps_off.get(index).copied().unwrap_or(false)
    }

    /// Turns step `index` on or off.
    pub(crate) fn set_step(&mut self, index: usize, on: bool) {
        if index >= self.steps.len() {
            return;
        }
        if self.steps_off.len() <= index {
            self.steps_off.resize(index + 1, false);
        }
        self.steps_off[index] = !on;
        self.tidy();
    }

    /// Whether step `index` shows its dialog while the action plays.
    pub(crate) fn shows_dialog(&self, index: usize) -> bool {
        self.steps_dialog.get(index).copied().unwrap_or(false)
    }

    /// Has step `index` show its dialog while the action plays, or not.
    pub(crate) fn set_dialog(&mut self, index: usize, on: bool) {
        if index >= self.steps.len() {
            return;
        }
        if self.steps_dialog.len() <= index {
            self.steps_dialog.resize(index + 1, false);
        }
        self.steps_dialog[index] = on;
        self.tidy();
    }

    /// Takes step `index` out.
    pub(crate) fn remove_step(&mut self, index: usize) {
        if index < self.steps.len() {
            self.steps.remove(index);
            if index < self.steps_off.len() {
                self.steps_off.remove(index);
            }
            if index < self.steps_dialog.len() {
                self.steps_dialog.remove(index);
            }
            if index < self.steps_settings.len() {
                self.steps_settings.remove(index);
            }
            self.tidy();
        }
    }

    /// The steps that play, in order.
    #[cfg(test)]
    pub(crate) fn playing(&self) -> Vec<String> {
        self.playing_steps()
            .into_iter()
            .map(|step| step.command)
            .collect()
    }

    /// The steps that play, in order, each with whether its dialog shows
    /// and the settings it keeps for it.
    pub(crate) fn playing_steps(&self) -> Vec<Step> {
        self.steps
            .iter()
            .enumerate()
            .filter(|(index, _)| self.step_on(*index))
            .map(|(index, step)| Step {
                command: step.clone(),
                dialog: self.shows_dialog(index),
                settings: self.settings(index).map(str::to_owned),
            })
            .collect()
    }

    /// The settings step `index` keeps for its dialog, if any.
    pub(crate) fn settings(&self, index: usize) -> Option<&str> {
        self.steps_settings
            .get(index)
            .map(String::as_str)
            .filter(|settings| !settings.is_empty())
    }

    /// Has step `index` keep `settings` for its dialog (empty: none).
    pub(crate) fn set_settings(&mut self, index: usize, settings: &str) {
        if index >= self.steps.len() {
            return;
        }
        if self.steps_settings.len() <= index {
            self.steps_settings.resize(index + 1, String::new());
        }
        settings.clone_into(&mut self.steps_settings[index]);
        self.tidy();
    }

    /// Drops the marks past the last one that is set, so two actions
    /// that play alike compare alike.
    fn tidy(&mut self) {
        for marks in [&mut self.steps_off, &mut self.steps_dialog] {
            marks.truncate(self.steps.len());
            while marks.last() == Some(&false) {
                marks.pop();
            }
        }
        self.steps_settings.truncate(self.steps.len());
        while self.steps_settings.last().is_some_and(String::is_empty) {
            self.steps_settings.pop();
        }
    }
}

/// A named set of actions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ActionSet {
    pub name: String,
    pub actions: Vec<AutoAction>,
}

/// The auto actions and what is being recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AutoActions {
    /// The actions of the set in use.
    pub sets: Vec<AutoAction>,
    /// The action chosen in the palette.
    pub selected: usize,
    /// The action commands are being recorded into.
    pub recording: Option<usize>,
    pub loaded: bool,
    /// The name of the set in use.
    pub set_name: String,
    /// Every other set; the set in use stands at `in_use` among them.
    pub others: Vec<ActionSet>,
    /// The place of the set in use among every set.
    pub in_use: usize,
    /// The step chosen in the chosen action, if a step is.
    pub step: Option<usize>,
    /// The actions whose steps show, by id.
    pub open: Vec<String>,
    /// The action being renamed, and its name as typed.
    pub renaming: Option<(usize, String)>,
    /// The set being renamed, as typed.
    pub renaming_set: Option<String>,
    /// The steps of the action playing that are still to run, each with
    /// whether its dialog shows: the action waits here while one does.
    pub queue: std::collections::VecDeque<Step>,
    /// The step whose command was run, until all it does is done, with
    /// the undo step before it.
    under_way: Option<(Step, sue_core::NodeId)>,
    /// It waits for what that step still works out beside the interface,
    /// and goes on by itself once that is there.
    pub paused: bool,
    /// Also set during the last step when the queue is already empty.
    pub replaying: bool,
    /// While recording, the step whose command opened the dialog now
    /// open: OK keeps the dialog's settings with it, Cancel takes the
    /// step out again (it did nothing).
    pub dialog_step: Option<usize>,
}

/// An id made of `name`: lower case letters and digits, dashes between
/// words (`Flip Canvas and Fit` is `flip-canvas-and-fit`); `action` when
/// nothing of the name is left.
pub(crate) fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "action".to_owned()
    } else {
        out
    }
}

/// Reads the lines of one action (`id`, `off`, `step`, `dialog`,
/// `settings`) into `action`. A file of a Sue that knew no `dialog` or
/// `settings` line still reads; one such Sue reads a newer file and skips
/// the lines it does not know.
fn read_line(action: &mut AutoAction, line: &str) {
    if let Some(id) = line.strip_prefix("id ") {
        let id = id.trim();
        if sue_wm::shortcuts::SparseKeys::holds(&format!("{RUN_PREFIX}{id}")) {
            id.clone_into(&mut action.id);
        }
    } else if line == "off" {
        action.off = true;
    } else if let Some(step) = line.strip_prefix("step ") {
        let (on, command) = match step.strip_prefix("off ") {
            Some(command) => (false, command),
            None => (true, step),
        };
        action.steps.push(command.trim().to_owned());
        let index = action.steps.len() - 1;
        action.set_step(index, on);
    } else if line == "dialog"
        && let Some(index) = action.steps.len().checked_sub(1)
    {
        action.set_dialog(index, true);
    } else if let Some(settings) = line.strip_prefix("settings ")
        && let Some(index) = action.steps.len().checked_sub(1)
    {
        action.set_settings(index, settings.trim());
    }
}

impl AutoActions {
    /// The actions of an Auto Action file's first set.
    #[cfg(test)]
    #[must_use]
    pub fn parse(text: &str) -> Vec<AutoAction> {
        Self::read_sets(text)
            .0
            .into_iter()
            .next()
            .map(|set| set.actions)
            .unwrap_or_default()
    }

    /// Every set of an Auto Action file, and which one was in use; none
    /// when the text is not such a file.
    #[must_use]
    pub fn read_sets(text: &str) -> (Vec<ActionSet>, usize) {
        let mut sets: Vec<ActionSet> = Vec::new();
        let mut in_use = 0;
        if text.lines().next().map(str::trim) != Some(HEADER) {
            return (sets, 0);
        }
        for line in text.lines().skip(1) {
            let line = line.trim_end();
            if let Some(name) = line.strip_prefix("set ") {
                sets.push(ActionSet {
                    name: name.to_owned(),
                    actions: Vec::new(),
                });
            } else if line == "in-use" {
                in_use = sets.len().saturating_sub(1);
            } else if let Some(name) = line
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
            {
                if sets.is_empty() {
                    sets.push(ActionSet {
                        name: tr!("auto-set-sue-paint"),
                        actions: Vec::new(),
                    });
                }
                if let Some(set) = sets.last_mut() {
                    set.actions.push(AutoAction {
                        id: slug(name),
                        name: name.to_owned(),
                        ..AutoAction::default()
                    });
                }
            } else if let Some(action) = sets.last_mut().and_then(|set| set.actions.last_mut()) {
                read_line(action, line.trim_start());
            }
        }
        let in_use = in_use.min(sets.len().saturating_sub(1));
        (Self::unique(sets), in_use)
    }

    /// `sets` with every action's id told apart from the others' (a
    /// second `fit` becomes `fit-2`).
    fn unique(mut sets: Vec<ActionSet>) -> Vec<ActionSet> {
        let mut seen: Vec<String> = Vec::new();
        for action in sets.iter_mut().flat_map(|set| set.actions.iter_mut()) {
            let base = action.id.clone();
            let mut n = 2;
            while seen.contains(&action.id) {
                action.id = format!("{base}-{n}");
                n += 1;
            }
            seen.push(action.id.clone());
        }
        sets
    }

    /// One set as an Auto Action file.
    #[cfg(test)]
    #[must_use]
    pub fn write(actions: &[AutoAction]) -> String {
        Self::write_sets(
            &[ActionSet {
                name: tr!("auto-set-sue-paint"),
                actions: actions.to_vec(),
            }],
            0,
        )
    }

    /// `sets` as an Auto Action file, with the one at `in_use` marked.
    #[must_use]
    pub fn write_sets(sets: &[ActionSet], in_use: usize) -> String {
        let mut out = format!("{HEADER}\n");
        for (index, set) in sets.iter().enumerate() {
            out.push_str(&format!("set {}\n", one_line(&set.name)));
            if index == in_use && sets.len() > 1 {
                out.push_str("in-use\n");
            }
            for action in &set.actions {
                out.push_str(&format!("[{}]\n", one_line(&action.name)));
                out.push_str(&format!("id {}\n", action.id));
                if action.off {
                    out.push_str("off\n");
                }
                for (step, command) in action.steps.iter().enumerate() {
                    let off = if action.step_on(step) { "" } else { "off " };
                    out.push_str(&format!("step {off}{command}\n"));
                    if action.shows_dialog(step) {
                        out.push_str("dialog\n");
                    }
                    if let Some(settings) = action.settings(step) {
                        out.push_str(&format!("settings {settings}\n"));
                    }
                }
            }
        }
        out
    }

    /// The actions a new install starts with: nine of Sue Paint's own,
    /// each a short run of commands people repeat.
    #[must_use]
    pub fn builtin() -> Vec<AutoAction> {
        [
            (
                tr!("flip-canvas-and-fit"),
                &["canvas.flip_h", "view.fit"][..],
            ),
            (
                tr!("rotate-canvas-right"),
                &["canvas.rotate_right", "view.fit"][..],
            ),
            (
                tr!("auto-reset-the-view"),
                &["view.reset_turn", "view.fit"][..],
            ),
            (
                tr!("auto-new-clipped-layer"),
                &["layer.new", "layer.toggle.clip"][..],
            ),
            (
                tr!("auto-new-draft-layer"),
                &["layer.new", "layer.toggle.draft"][..],
            ),
            (
                tr!("auto-gray-copy"),
                &["layer.duplicate", "filter.grayscale"][..],
            ),
            (
                tr!("auto-fill-and-deselect"),
                &["edit.fill", "select.none"][..],
            ),
            (
                tr!("auto-clear-outside-and-deselect"),
                &["edit.clear_outside", "select.none"][..],
            ),
            (
                tr!("auto-merge-visible-to-new-layer"),
                &["layer.merge_visible"][..],
            ),
        ]
        .iter()
        .map(|(name, steps)| AutoAction::new(name, steps))
        .collect()
    }

    /// Every set in order, the set in use among them.
    #[must_use]
    pub fn all_sets(&self) -> Vec<ActionSet> {
        let mut sets = self.others.clone();
        sets.insert(
            self.in_use.min(sets.len()),
            ActionSet {
                name: self.set_name.clone(),
                actions: self.sets.clone(),
            },
        );
        sets
    }

    /// Takes `sets`, with the one at `in_use` in use.
    pub fn take_sets(&mut self, mut sets: Vec<ActionSet>, in_use: usize) {
        if sets.is_empty() {
            sets.push(ActionSet {
                name: tr!("auto-set-sue-paint"),
                actions: Self::builtin(),
            });
        }
        let in_use = in_use.min(sets.len() - 1);
        let chosen = sets.remove(in_use);
        self.set_name = chosen.name;
        self.sets = chosen.actions;
        self.others = sets;
        self.in_use = in_use;
        self.selected = 0;
        self.step = None;
        self.recording = None;
        self.renaming = None;
    }

    /// Reads them from the text of `auto_actions.txt`, or starts with Sue
    /// Paint's own set.
    pub fn load(&mut self, text: Option<&str>) {
        let (sets, in_use) = text.map(Self::read_sets).unwrap_or_default();
        self.take_sets(sets, in_use);
    }

    /// Them as the text of `auto_actions.txt`.
    #[must_use]
    pub fn to_text(&self) -> String {
        Self::write_sets(&self.all_sets(), self.in_use)
    }

    /// The actions a picture file can have done to it, for Batch Convert:
    /// the ones that are on, of every set, with only steps that change a
    /// picture. One whose name was used already says its set.
    pub(crate) fn picture_actions(&self, main: [u8; 3], sub: [u8; 3]) -> Vec<sue_wm::Treatment> {
        let paints = on_file::Paints { main, sub };
        let mut out: Vec<sue_wm::Treatment> = Vec::new();
        for set in self.all_sets() {
            for action in set.actions.iter().filter(|action| !action.off) {
                let Some(steps) = on_file::steps_of(&action.playing_steps()) else {
                    continue;
                };
                let name = if out.iter().any(|one| one.name == action.name) {
                    format!("{} ({})", action.name, set.name)
                } else {
                    action.name.clone()
                };
                out.push(sue_wm::Treatment {
                    name,
                    apply: std::sync::Arc::new(move |picture| {
                        on_file::play(&steps, paints, picture)
                    }),
                });
            }
        }
        out
    }

    /// The names of every set, in order.
    #[must_use]
    pub fn set_names(&self) -> Vec<String> {
        self.all_sets().into_iter().map(|set| set.name).collect()
    }

    /// Uses set `index` from now on.
    pub fn use_set(&mut self, index: usize) {
        if index != self.in_use {
            let sets = self.all_sets();
            self.take_sets(sets, index);
        }
    }

    /// Finish typing before a button or a shortcut uses the action. Names
    /// can change without changing the id that its shortcut plays.
    fn finish_name(&mut self) -> bool {
        let Some((index, typed)) = self.renaming.take() else {
            return false;
        };
        let Some(action) = self.sets.get_mut(index) else {
            return false;
        };
        let name = one_line(&typed);
        if name.is_empty() || name == action.name {
            return false;
        }
        action.name = name;
        true
    }

    /// An id for an action named `name` that no action of any set has.
    #[must_use]
    pub fn fresh_id(&self, name: &str) -> String {
        let base = slug(name);
        let taken: Vec<String> = self
            .all_sets()
            .into_iter()
            .flat_map(|set| set.actions)
            .map(|action| action.id)
            .collect();
        let mut id = base.clone();
        let mut n = 2;
        while taken.contains(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    /// The steps that play of the action `id`, in whichever set it is,
    /// and its name; none for an action that is off.
    #[must_use]
    pub(crate) fn steps_of(&self, id: &str) -> Option<(String, Vec<Step>)> {
        self.all_sets()
            .into_iter()
            .flat_map(|set| set.actions)
            .find(|action| action.id == id && !action.off)
            .map(|action| (action.name.clone(), action.playing_steps()))
    }
}

/// `text` on one line, for a file's `set` and `[name]` lines.
fn one_line(text: &str) -> String {
    text.replace(['\n', '\r', '[', ']'], " ").trim().to_owned()
}

impl SuePaint {
    fn try_save_auto(&self, cx: &AppletContext<'_>) -> Result<(), String> {
        let folder =
            crate::colorsets::folder(cx).ok_or_else(|| tr!("sue-paint-has-no-data-folder"))?;
        sue_platform::fs::create_dir_all(&folder)
            .and_then(|()| {
                sue_platform::write_atomic(
                    &folder.join(crate::extras::AUTO_FILE),
                    self.auto.to_text().as_bytes(),
                )
            })
            .map_err(|error| {
                tr!(
                    "cannot-keep-the-palettes-settings",
                    error = crate::why(&error.to_string())
                )
            })
    }

    /// Keeps the Auto Actions in Sue Paint's data folder.
    pub(crate) fn save_auto(&mut self, cx: &mut AppletContext<'_>) {
        if let Err(error) = self.try_save_auto(cx) {
            cx.fail(error);
        }
    }

    /// Plays auto action `index`: each of its steps that is on, in turn.
    pub(crate) fn play_auto(&mut self, index: usize, cx: &mut AppletContext<'_>) {
        let Some(steps) = self
            .auto
            .sets
            .get(index)
            .filter(|action| !action.off)
            .map(AutoAction::playing_steps)
        else {
            return;
        };
        self.play_steps(steps, cx);
    }

    /// Runs `steps` in turn, recording none of them. A step whose dialog
    /// shows waits for it: the rest runs once it is closed with OK
    /// ([`Self::auto_continue`]). An action played while another waits
    /// takes its place.
    pub(crate) fn play_steps(&mut self, steps: Vec<Step>, cx: &mut AppletContext<'_>) {
        // A shared set must obey the same rules as recording. Validate
        // the whole queue before any edits, including shortcut playback.
        if let Some(error) = preview::blocked_step(&steps) {
            self.auto.queue.clear();
            cx.fail(error);
            return;
        }
        self.auto.queue = steps.into();
        self.auto.under_way = None;
        self.auto_continue(cx);
    }

    /// Runs the steps still to run of the action playing, until one shows
    /// its dialog or is worked out beside the interface.
    pub(crate) fn auto_continue(&mut self, cx: &mut AppletContext<'_>) {
        let recording = self.auto.recording.take();
        self.auto.paused = false;
        loop {
            // Each step finds the one before it done.
            if self.has_later() {
                if !crate::studio::later::hurried() {
                    self.auto.paused = true;
                    break;
                }
                self.settle_later(cx);
            }
            if let Some((step, before)) = self.auto.under_way.take() {
                self.end_auto_step(&step, before, cx);
            } else if self.dialog.is_some() || !self.begin_auto_step(cx) {
                break;
            }
        }
        self.auto.recording = recording;
    }

    /// Ends the action playing where it is.
    pub(crate) fn end_auto(&mut self) {
        self.auto.queue.clear();
        self.auto.under_way = None;
        self.auto.paused = false;
    }

    /// Whether `command` merges cels of an animation.
    fn merges_cels(&self, command: &str, cx: &AppletContext<'_>) -> bool {
        matches!(command, "layer.merge_selected" | "layer.merge_down")
            && self
                .picture()
                .is_some_and(|id| crate::anim::timeline(&cx.world.arena, id).is_some())
    }

    /// Runs the command of the next step. `false` when there is none, or
    /// when the action ends here.
    fn begin_auto_step(&mut self, cx: &mut AppletContext<'_>) -> bool {
        let Some(step) = self.auto.queue.pop_front() else {
            return false;
        };
        // A cleanup action may smooth or recolor the drawing after
        // advancing or merging. Never apply that tail to the previous
        // drawing, or to whatever is selected on an empty timing.
        let advance = matches!(
            step.command.as_str(),
            "anim.cel.prev_drawing" | "anim.cel.next_drawing"
        );
        if !self.auto.queue.is_empty()
            && (advance || self.merges_cels(&step.command, cx))
            && !self.state(&step.command, &sue_wm::Facts::of(cx)).enabled
        {
            self.auto.queue.clear();
            cx.fail(if advance {
                tr!("auto-no-assigned-drawing")
            } else {
                tr!("auto-no-drawing-merge")
            });
            return false;
        }
        let before = cx.history.cursor();
        let was_replaying = std::mem::replace(&mut self.auto.replaying, true);
        self.run(&step.command, cx);
        self.auto.replaying = was_replaying;
        self.auto.under_way = Some((step, before));
        true
    }

    /// What is left of a step once its command has done all it does. Its
    /// dialog takes the settings the step kept when it was recorded; where
    /// that does not show, it goes on with them at once, as OK would.
    fn end_auto_step(&mut self, step: &Step, before: sue_core::NodeId, cx: &mut AppletContext<'_>) {
        // A nested lock can still reject an enabled merge. Its
        // error was already reported by the layer command.
        if cx.history.cursor() == before && self.merges_cels(&step.command, cx) {
            self.auto.queue.clear();
            return;
        }
        // A later step can alter the new shadow. It must never fall
        // through to the original art when the effect cannot run.
        if step.command == "edit.shading"
            && !matches!(self.dialog, Some(crate::dialogs::Dialog::Shade(_)))
        {
            self.auto.queue.clear();
            return;
        }
        if let (Some(settings), Some(dialog)) = (&step.settings, self.dialog.as_mut()) {
            super::auto_settings::apply(dialog, settings);
        }
        if !step.dialog
            && let Some(dialog) = self.dialog.take()
        {
            self.dialog_ok(cx, dialog);
        }
    }

    /// While recording: the dialog that just closed with OK (`kept`) or
    /// Cancel (`None`). OK keeps the dialog's settings with the step that
    /// opened it; Cancel takes that step out, as it did nothing.
    pub(crate) fn record_dialog_closed(&mut self, kept: Option<&crate::dialogs::Dialog>) {
        let Some(step) = self.auto.dialog_step.take() else {
            return;
        };
        let Some(action) = self
            .auto
            .recording
            .and_then(|index| self.auto.sets.get_mut(index))
        else {
            return;
        };
        match kept {
            Some(dialog) => {
                if let Some(settings) = super::auto_settings::of_dialog(dialog) {
                    action.set_settings(step, &settings);
                }
            }
            None => action.remove_step(step),
        }
    }

    /// Plays the action whose id is `id` (its key, `auto.run.<id>`).
    pub(crate) fn play_auto_id(&mut self, id: &str, cx: &mut AppletContext<'_>) {
        if let Some((_, steps)) = self.auto.steps_of(id) {
            self.play_steps(steps, cx);
        }
    }

    /// Keeps `command` in the auto action being recorded.
    pub(crate) fn record_auto(&mut self, command: &str) {
        if let Some(index) = self.auto.recording
            && crate::commands::registry()
                .flags(command)
                .has(sue_wm::Flags::RECORDABLE)
            && let Some(set) = self.auto.sets.get_mut(index)
        {
            set.steps.push(command.to_owned());
        }
    }

    /// Record, or Stop while recording: recording goes into the chosen
    /// action, or a new one when there is none.
    pub(crate) fn auto_record(&mut self, cx: &mut AppletContext<'_>) {
        if self.auto.recording.take().is_some() {
            self.save_auto(cx);
            return;
        }
        if self.auto.sets.get(self.auto.selected).is_none() {
            self.auto_new(cx);
        }
        if self.auto.finish_name() {
            self.save_auto(cx);
        }
        self.auto.recording = Some(self.auto.selected);
        if let Some(action) = self.auto.sets.get(self.auto.selected) {
            let id = action.id.clone();
            if !self.auto.open.contains(&id) {
                self.auto.open.push(id);
            }
        }
    }

    /// A new, idle action with its default name ready to type over.
    pub(crate) fn auto_new(&mut self, cx: &mut AppletContext<'_>) {
        self.auto.finish_name();
        let name = tr!("auto-action", value = self.auto.sets.len() + 1);
        let id = self.auto.fresh_id(&name);
        self.auto.selected = self.auto.sets.len();
        self.auto.step = None;
        self.auto.renaming = Some((self.auto.selected, name.clone()));
        self.auto.sets.push(AutoAction {
            name,
            id: id.clone(),
            ..AutoAction::default()
        });
        self.auto.open.push(id);
        self.save_auto(cx);
    }

    /// Deletes the chosen step, or the chosen action when no step is.
    pub(crate) fn auto_delete(&mut self, cx: &mut AppletContext<'_>) {
        let selected = self.auto.selected;
        match self.auto.step.take() {
            Some(step) => {
                if let Some(action) = self.auto.sets.get_mut(selected) {
                    action.remove_step(step);
                }
            }
            None if selected < self.auto.sets.len() => {
                self.auto.renaming = None;
                self.auto.sets.remove(selected);
                self.auto.selected = selected.saturating_sub(1);
                // Recording goes on into the action it was recording
                // into, unless that one is gone.
                self.auto.recording = match self.auto.recording {
                    Some(at) if at == selected => None,
                    Some(at) if at > selected => Some(at - 1),
                    other => other,
                };
            }
            None => return,
        }
        self.save_auto(cx);
    }

    /// A copy of the chosen action under it.
    pub(crate) fn auto_duplicate(&mut self, cx: &mut AppletContext<'_>) {
        self.auto.finish_name();
        let Some(mut copy) = self.auto.sets.get(self.auto.selected).cloned() else {
            return;
        };
        copy.name = tr!("auto-copy-of", name = copy.name);
        copy.id = self.auto.fresh_id(&copy.name);
        self.auto.sets.insert(self.auto.selected + 1, copy);
        // The action being recorded stays the one recorded into.
        if let Some(recording) = self.auto.recording.as_mut()
            && *recording > self.auto.selected
        {
            *recording += 1;
        }
        self.auto.selected += 1;
        self.auto.step = None;
        self.save_auto(cx);
    }

    /// A new, empty set, in use.
    pub(crate) fn auto_new_set(&mut self, cx: &mut AppletContext<'_>) {
        let mut sets = self.auto.all_sets();
        let name = tr!("auto-set-n", value = sets.len() + 1);
        sets.push(ActionSet {
            name,
            actions: Vec::new(),
        });
        let last = sets.len() - 1;
        self.auto.take_sets(sets, last);
        self.save_auto(cx);
    }

    /// Deletes the set in use, when it is not the only one.
    pub(crate) fn auto_delete_set(&mut self, cx: &mut AppletContext<'_>) {
        let mut sets = self.auto.all_sets();
        if sets.len() < 2 {
            return;
        }
        let at = self.auto.in_use.min(sets.len() - 1);
        sets.remove(at);
        self.auto.take_sets(sets, at.saturating_sub(1));
        self.save_auto(cx);
    }

    /// Puts Sue Paint's own actions back as a set of their own, in use.
    pub(crate) fn auto_restore(&mut self, cx: &mut AppletContext<'_>) {
        let mut sets = self.auto.all_sets();
        let name = tr!("auto-set-sue-paint");
        sets.retain(|set| set.name != name);
        sets.insert(
            0,
            ActionSet {
                name,
                actions: AutoActions::builtin(),
            },
        );
        self.auto.take_sets(AutoActions::unique(sets), 0);
        self.save_auto(cx);
    }

    /// Asks where to read a shared set from, or where to write the set in
    /// use.
    pub(crate) fn auto_file(&mut self, export: bool, cx: &mut AppletContext<'_>) {
        let me = AppletId::new(crate::studio::ID).ok();
        let pick = if export {
            FilePick::save(
                me,
                "auto-export",
                &tr!("auto-export-set"),
                &format!("{}.{EXTENSION}", self.auto.set_name),
            )
        } else {
            FilePick::open(me, "auto-import", &tr!("auto-import-set"))
        };
        cx.request(ShellRequest::PickFile(pick.extensions(&[EXTENSION, "txt"])));
    }

    /// The Auto Action sets that are not as Sue Paint brings them, as
    /// files Import Set takes, for the person's own copy of their things.
    pub(crate) fn keep_actions(&self, kept: &mut Vec<Keepsake>) {
        let builtin = AutoActions::builtin();
        for set in self.auto.all_sets() {
            if set.actions.is_empty() || set.actions == builtin {
                continue;
            }
            let text = AutoActions::write_sets(std::slice::from_ref(&set), 0);
            kept.push(Keepsake {
                group: tr!("keep-actions"),
                back: tr!("keep-actions-back"),
                name: format!("{}.{EXTENSION}", file_name(&set.name)),
                count: 1,
                source: KeepsakeSource::Bytes(text.into_bytes()),
            });
        }
    }

    /// Reads a shared set (`auto-import`), adding its sets after the
    /// others and using the first; or writes the set in use
    /// (`auto-export`). `true` when `purpose` was one of these.
    pub(crate) fn auto_picked(
        &mut self,
        purpose: &str,
        path: &std::path::Path,
        cx: &mut AppletContext<'_>,
    ) -> bool {
        match purpose {
            "auto-export" => {
                let set = ActionSet {
                    name: self.auto.set_name.clone(),
                    actions: self.auto.sets.clone(),
                };
                let text = AutoActions::write_sets(std::slice::from_ref(&set), 0);
                match sue_platform::write_atomic(path, text.as_bytes()) {
                    Ok(()) => cx.notify(tr!("auto-set-exported", name = set.name)),
                    Err(error) => cx.fail(tr!("auto-cannot-write", error = crate::why(&error))),
                }
                true
            }
            "auto-import" => {
                match sue_platform::fs::read_to_string(path) {
                    Ok(text) if text.lines().next().map(str::trim) == Some(HEADER) => {
                        let (read, _) = AutoActions::read_sets(&text);
                        let mut sets = self.auto.all_sets();
                        let first = sets.len();
                        let names: Vec<String> = read.iter().map(|set| set.name.clone()).collect();
                        sets.extend(read);
                        if names.is_empty() {
                            cx.fail(tr!("auto-not-a-set-file"));
                        } else {
                            self.auto.take_sets(AutoActions::unique(sets), first);
                            self.save_auto(cx);
                            cx.notify(tr!("auto-set-imported", name = names.join(", ")));
                        }
                    }
                    Ok(_) => cx.fail(tr!("auto-not-a-set-file")),
                    Err(error) => cx.fail(tr!("auto-cannot-read", error = crate::why(&error))),
                }
                true
            }
            _ => false,
        }
    }

    /// The keys people gave Auto Actions (`auto.run.<id>` in the
    /// studio's keys without a default): the actions whose key was
    /// pressed this frame, played.
    pub(crate) fn auto_keys(&mut self, ctx: &egui::Context, cx: &mut AppletContext<'_>) {
        let sparse = sue_wm::shortcuts::SparseKeys::read(cx.rice(), crate::studio::KEYS_SECTION);
        let ids: Vec<String> = self
            .auto
            .all_sets()
            .into_iter()
            .flat_map(|set| set.actions)
            .map(|action| action.id)
            .collect();
        let pressed: Vec<String> = ctx.input_mut(|input| {
            ids.into_iter()
                .filter(|id| {
                    sparse
                        .get(&format!("{RUN_PREFIX}{id}"))
                        .is_some_and(|chords| sue_wm::keys::consume(input, chords))
                })
                .collect()
        });
        for id in pressed {
            self.play_auto_id(&id, cx);
        }
    }
}

impl AutoActions {
    /// The Keyboard Shortcuts group of the Auto Actions, so each can be
    /// given a key in Settings.
    pub(crate) fn auto_key_group(&self) -> sue_wm::KeyGroup {
        sue_wm::KeyGroup {
            title: tr!("auto-actions"),
            commands: self
                .all_sets()
                .into_iter()
                .flat_map(|set| {
                    let set_name = set.name;
                    set.actions
                        .into_iter()
                        .map(move |action| sue_wm::KeyCommand {
                            command: format!("{RUN_PREFIX}{}", action.id),
                            label: tr!(
                                "auto-key-label",
                                set = set_name.clone(),
                                name = action.name
                            ),
                            defaults: sue_rice::Keybinds::default(),
                        })
                })
                .collect(),
        }
    }
}

impl SuePaint {
    /// The Auto Action palette.
    pub(crate) fn auto_tab(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        // A palette: Compact rows and controls.
        sue_wm::ui::Density::Compact.scope(ui, |ui| {
            self.auto_tab_body(ui, body, cx, theme);
        });
    }

    fn auto_tab_body(
        &mut self,
        ui: &mut Ui,
        body: Rect,
        cx: &mut AppletContext<'_>,
        theme: &Theme,
    ) {
        let density = Density::of(ui);
        let pad = density.padding().min(theme.space(Space::P8));
        let gap = density.gap();
        let body = body.shrink(pad);
        let control = density.control_height();
        let button = density.icon_button();
        let mut inner = crate::panels::child(ui, body, "auto-action");
        let mut changed = false;
        // The set picker, or the set's name being typed.
        let picker = Rect::from_min_size(body.min, vec2(body.width(), control));
        if let Some(mut typed) = self.auto.renaming_set.take() {
            let name = tr!("auto-set-name");
            let response = sue_wm::ui::text_field("sue-paint-auto-set-name", &mut typed)
                .label(&name)
                .show_at(&mut inner, picker, theme);
            // Looked at before focus is asked for again, so Enter, Tab or
            // a click elsewhere ends the typing.
            let lost = response.lost_focus();
            if !lost {
                response.request_focus();
            }
            if lost {
                let typed = typed.trim().to_owned();
                if !typed.is_empty() {
                    self.auto.set_name = typed;
                    changed = true;
                }
            } else {
                self.auto.renaming_set = Some(typed);
            }
        } else {
            let names = self.auto.set_names();
            let mut chosen = self.auto.in_use;
            let label = tr!("auto-set");
            let response = sue_wm::ui::dropdown("sue-paint-auto-set", &mut chosen, &names)
                .label(&label)
                .show_at(&mut inner, picker, theme);
            sue_wm::ui::tooltip(response, &Tip::new(&label), theme);
            if chosen != self.auto.in_use {
                self.auto.use_set(chosen);
                changed = true;
            }
        }
        // The actions, each with its steps when unfolded.
        let list = Rect::from_min_max(
            pos2(body.left(), picker.bottom() + gap),
            pos2(body.right(), body.bottom() - button - gap),
        );
        let mut list_ui = crate::panels::child(ui, list, "auto-action-list");
        let mut play = None;
        let recording = self.auto.recording;
        let recording_note = tr!("auto-recording");
        let off_note = tr!("auto-off");
        if self.auto.sets.is_empty() {
            sue_wm::ui::empty_state("sue-paint-auto-empty", &tr!("auto-empty"))
                .show(&mut list_ui, theme);
        }
        let menus = self.menus.clone();
        let row_height = sue_wm::ui::ListRow::height(theme, density, false);
        sue_wm::ui::ScrollView::vertical("sue-paint-auto")
            .on(theme.panel)
            .show(&mut list_ui, theme, |ui| {
                // Rows touch: one row height apart, as every palette list.
                ui.spacing_mut().item_spacing.y = egui::Vec2::ZERO.y;
                let auto = &mut self.auto;
                for index in 0..auto.sets.len() {
                    let action = &auto.sets[index];
                    let open = auto.open.contains(&action.id);
                    let chosen = index == auto.selected && auto.step.is_none();
                    let mut action_on = !action.off;
                    let mut toggled = false;
                    let mut clicked = false;
                    let mut double = false;
                    let renaming = auto
                        .renaming
                        .as_ref()
                        .filter(|(at, _)| *at == index)
                        .is_some();
                    ui.allocate_ui_with_layout(
                        vec2(ui.available_width(), row_height),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            let check = sue_wm::ui::checkbox(
                                ("sue-paint-auto-on", &action.id),
                                &action.name,
                                action_on,
                            )
                            .bare()
                            .show(ui, theme);
                            let check = sue_wm::ui::tooltip(
                                check,
                                &Tip::new(&tr!("auto-turn-on-off", name = action.name.clone())),
                                theme,
                            );
                            if check.clicked() {
                                action_on = !action_on;
                            }
                            if renaming {
                                if let Some((_, typed)) = auto.renaming.as_mut() {
                                    let response = sue_wm::ui::text_field(
                                        ("sue-paint-auto-rename", &action.id),
                                        typed,
                                    )
                                    .label(&tr!("auto-rename"))
                                    .show(ui, theme);
                                    clicked = response.lost_focus();
                                    if !clicked && !response.has_focus() {
                                        response.scroll_to_me(Some(egui::Align::Center));
                                        response.request_focus();
                                        if let Some(mut state) =
                                            egui::TextEdit::load_state(ui.ctx(), response.id)
                                        {
                                            state.cursor.set_char_range(Some(
                                                egui::text::CCursorRange::select_all_str(typed),
                                            ));
                                            state.store(ui.ctx(), response.id);
                                        }
                                    }
                                }
                                return;
                            }
                            let note = if recording == Some(index) {
                                Some(recording_note.as_str())
                            } else if action.off {
                                Some(off_note.as_str())
                            } else {
                                None
                            };
                            let output =
                                TreeRow::new(("sue-paint-auto-row", &action.id), &action.name)
                                    .expanded(open)
                                    .selected(chosen)
                                    .row(|row| match note {
                                        Some(note) => row.note(note),
                                        None => row,
                                    })
                                    .show(ui, theme);
                            toggled = output.toggled;
                            clicked = output.response.clicked();
                            double = output.response.double_clicked();
                        },
                    );
                    if renaming && clicked {
                        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                            auto.renaming = None;
                        } else {
                            changed |= auto.finish_name();
                        }
                        continue;
                    }
                    let id = auto.sets[index].id.clone();
                    if action_on == auto.sets[index].off {
                        auto.sets[index].off = !action_on;
                        changed = true;
                    }
                    if toggled {
                        if open {
                            auto.open.retain(|known| *known != id);
                        } else {
                            auto.open.push(id.clone());
                        }
                    }
                    if clicked {
                        auto.selected = index;
                        auto.step = None;
                    }
                    if double {
                        play = Some(index);
                    }
                    if open == toggled {
                        continue;
                    }
                    let steps = auto.sets[index].steps.clone();
                    for (step, command) in steps.iter().enumerate() {
                        let label = crate::menus::label_of(&menus, command)
                            .map(str::to_owned)
                            .or_else(|| crate::commands::registry().label(command))
                            .unwrap_or_else(|| command.clone());
                        let on = auto.sets[index].step_on(step);
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), row_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                let check = sue_wm::ui::checkbox(
                                    ("sue-paint-auto-step-on", &id, step),
                                    &label,
                                    on,
                                )
                                .bare()
                                .show(ui, theme);
                                let check = sue_wm::ui::tooltip(
                                    check,
                                    &Tip::new(&tr!("auto-turn-step-on-off", name = label.clone())),
                                    theme,
                                );
                                if check.clicked() {
                                    auto.sets[index].set_step(step, !on);
                                    changed = true;
                                }
                                // Whether its dialog shows while playing:
                                // only a step with a dialog (its command
                                // ends in "...", as menus show it) takes
                                // the box; the others show it dimmed.
                                let shows = auto.sets[index].shows_dialog(step);
                                let has_dialog = label.ends_with("...")
                                    || shows
                                    || auto.sets[index].settings(step).is_some();
                                let dialog_name = tr!("auto-show-dialog-of", name = label.clone());
                                let dialog = ui
                                    .add_enabled_ui(has_dialog, |ui| {
                                        sue_wm::ui::checkbox(
                                            ("sue-paint-auto-step-dialog", &id, step),
                                            "",
                                            shows,
                                        )
                                        .bare()
                                        .show(ui, theme)
                                    })
                                    .inner;
                                dialog.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::Role::CheckBox,
                                        has_dialog,
                                        shows,
                                        &dialog_name,
                                    )
                                });
                                let dialog = sue_wm::ui::tooltip(
                                    dialog,
                                    &Tip::new(&dialog_name).help(&tr!("auto-show-dialog-help")),
                                    theme,
                                );
                                if has_dialog && dialog.clicked() {
                                    auto.sets[index].set_dialog(step, !shows);
                                    changed = true;
                                }
                                let chosen = auto.selected == index && auto.step == Some(step);
                                let row = TreeRow::new(("sue-paint-auto-step", &id, step), &label)
                                    .depth(1)
                                    .selected(chosen)
                                    .row(|row| if on { row } else { row.note(&off_note) })
                                    .show(ui, theme);
                                if row.response.clicked() {
                                    auto.selected = index;
                                    auto.step = Some(step);
                                }
                            },
                        );
                    }
                }
            });
        // Keep Preview in the palette menu on narrow docks.
        let row = Rect::from_min_size(
            pos2(body.left(), body.bottom() - button),
            vec2(body.width(), button),
        );
        let buttons = crate::panels::child(ui, row, "auto-action-buttons");
        let mut x = row.left();
        let place = |x: f32| Rect::from_min_size(pos2(x, row.top()), vec2(button, button));
        {
            let look = self.command_look("auto.record", Icon::RadioOn, cx);
            let recording = self.auto.recording.is_some();
            let stop = tr!("stop");
            let (icon, name) = if recording {
                (Icon::Stop, &stop)
            } else {
                (Icon::RadioOn, &look.name)
            };
            // Keep the other buttons in place when Record becomes Stop.
            // A narrow palette keeps the same accessible name and shortcut.
            let id = "sue-paint-auto-record";
            let label_width = [&look.name, &stop]
                .into_iter()
                .map(|label| {
                    sue_wm::ui::button(id, label)
                        .icon(icon)
                        .size(buttons.painter(), theme, density)
                        .x
                })
                .fold(button, f32::max);
            let mut accent = theme.clone();
            if !recording {
                accent.text = theme.record_ink();
            }
            let response = if label_width + (button + gap) * 4.0 <= row.width() {
                let rect = Rect::from_min_size(row.min, vec2(label_width, button));
                sue_wm::ui::toggle_button(id, name, recording)
                    .ghost()
                    .icon(icon)
                    .enabled(look.enabled)
                    .shortcut(&look.keys)
                    .show_at(&buttons, rect, &accent)
            } else {
                sue_wm::ui::icon_button(id, icon, name)
                    .selected(recording)
                    .enabled(look.enabled)
                    .shortcut(&look.keys)
                    .show_at(&buttons, place(x), &accent)
            };
            if response.clicked() {
                self.run("auto.record", cx);
            }
            x = response.rect.right() + gap;
        }
        for (command, icon) in [
            ("auto.play", Icon::Play),
            ("auto.preview", Icon::Eye),
            ("auto.new", Icon::Plus),
            ("auto.delete", Icon::Delete),
        ] {
            if command == "auto.preview" && row.width() < button * 5.0 + gap * 4.0 {
                continue;
            }
            self.command_button(&buttons, place(x), command, icon, cx, theme);
            x += button + gap;
        }
        if let Some(index) = play {
            self.play_auto(index, cx);
        }
        if changed {
            self.save_auto(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_round_trip_with_their_ids_and_switches() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let mut off = AutoAction::new("Ink Prep", &["layer.new", "view.fit", "select.none"]);
        off.set_step(1, false);
        off.off = true;
        let sets = vec![
            ActionSet {
                name: "Sue Paint Actions".to_owned(),
                actions: AutoActions::builtin(),
            },
            ActionSet {
                name: "Mine".to_owned(),
                actions: vec![off.clone()],
            },
        ];
        let text = AutoActions::write_sets(&sets, 1);
        assert!(text.starts_with(HEADER));
        assert!(text.contains("step off view.fit"));
        // A step whose dialog shows keeps the mark on a line of its own.
        let mut shown = sets.clone();
        shown[1].actions[0].set_dialog(2, true);
        // And the settings its dialog had when it was recorded, too.
        shown[1].actions[0].set_settings(0, "filter:gaussian=12.5");
        let with_dialog = AutoActions::write_sets(&shown, 1);
        assert!(with_dialog.contains("step select.none\ndialog\n"));
        assert!(with_dialog.contains("step layer.new\nsettings filter:gaussian=12.5\n"));
        assert_eq!(AutoActions::read_sets(&with_dialog), (shown.clone(), 1));
        let step = |command: &str, dialog: bool, settings: Option<&str>| Step {
            command: command.to_owned(),
            dialog,
            settings: settings.map(str::to_owned),
        };
        assert_eq!(
            shown[1].actions[0].playing_steps(),
            [
                step("layer.new", false, Some("filter:gaussian=12.5")),
                step("select.none", true, None)
            ]
        );
        // Taking a step out takes its settings with it.
        shown[1].actions[0].remove_step(0);
        assert!(shown[1].actions[0].steps_settings.is_empty());
        let (back, in_use) = AutoActions::read_sets(&text);
        assert_eq!(back, sets);
        assert_eq!(in_use, 1);
        assert_eq!(back[1].actions[0].playing(), ["layer.new", "select.none"]);
        // Taken in, the set in use is Mine; every set comes back in order.
        let mut auto = AutoActions::default();
        auto.load(Some(&text));
        assert_eq!(auto.set_name, "Mine");
        assert_eq!(auto.sets, [off]);
        assert_eq!(auto.all_sets(), sets);
        assert_eq!(AutoActions::read_sets(&auto.to_text()), (sets, 1));
    }

    #[test]
    fn a_file_without_the_header_is_not_read() {
        let text = "[Fit]\nview.fit\n";
        assert_eq!(AutoActions::read_sets(text), (Vec::new(), 0));
    }

    #[test]
    fn the_nine_actions_of_sue_paint_play_recordable_commands() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        let actions = AutoActions::builtin();
        assert_eq!(actions.len(), 9);
        let registry = crate::commands::registry();
        for action in &actions {
            assert!(!action.steps.is_empty(), "{}", action.name);
            for step in &action.steps {
                assert!(registry.has(step), "{step} of {}", action.name);
                assert!(
                    registry.flags(step).has(sue_wm::Flags::RECORDABLE),
                    "{step} of {} is recordable",
                    action.name
                );
            }
            assert!(
                sue_wm::shortcuts::SparseKeys::holds(&format!("{RUN_PREFIX}{}", action.id)),
                "{} can be given a key",
                action.id
            );
        }
    }

    #[test]
    fn steps_turned_off_are_skipped_and_ids_stay_apart() {
        let mut action = AutoAction::new("A", &["a.one", "a.two", "a.three"]);
        action.set_step(2, false);
        action.set_step(2, true);
        assert!(action.steps_off.is_empty(), "all on again: no marks left");
        action.set_step(0, false);
        action.remove_step(0);
        assert_eq!(action.playing(), ["a.two", "a.three"]);
        assert_eq!(slug("Flip Canvas & Fit!"), "flip-canvas-fit");
        assert_eq!(slug("線画"), "action");
        let mut auto = AutoActions::default();
        auto.take_sets(Vec::new(), 0);
        let id = auto.fresh_id(&tr!("flip-canvas-and-fit"));
        assert_ne!(id, auto.sets[0].id);
    }
}

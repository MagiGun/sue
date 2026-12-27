//! One dialog for saving a picked motion, previewing it against a new
//! destination and managing the local preset library.

mod library;
mod view;

use crate::anim;
use crate::anim::editing::Selection;
use crate::anim::motion::presets::{Destination, Motion, Placement};
use crate::dialogs::{AnimDialog, Dialog};
use crate::studio::SuePaint;
use library::Change;
use sue_core::{EntityId, Preset, PresetLibrary};
use sue_wm::{AppletContext, FilePick, FileType, ShellRequest};

#[derive(Default)]
pub(crate) struct LibraryState {
    undo: Option<Change>,
    export: Option<Vec<u8>>,
    last: Option<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Apply,
    Save,
    Rename,
    Remove,
    Import,
    Export,
    Undo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Timing {
    Duration,
    Frames,
    Selection,
    Custom,
}

#[derive(Clone, Debug)]
pub(crate) struct Form {
    picture: EntityId,
    layer: String,
    playhead: Destination,
    picked: Destination,
    selection: Selection,
    source: Result<Motion, String>,
    library: PresetLibrary,
    names: Vec<String>,
    choice: usize,
    name: String,
    actions: Vec<Action>,
    action: usize,
    timing: Timing,
    frames: u32,
    relative: bool,
    resize: bool,
    confirmed: bool,
    undo_name: Option<String>,
    preview: view::Preview,
    error: Option<String>,
}

impl Form {
    fn action(&self) -> Action {
        self.actions[self.action]
    }

    fn target(&self) -> &'static str {
        Motion::target(self.playhead.camera())
    }

    fn destination(&self) -> &Destination {
        if self.timing == Timing::Selection {
            &self.picked
        } else {
            &self.playhead
        }
    }

    fn selected(&self) -> Result<&Preset, String> {
        self.names
            .get(self.choice)
            .and_then(|name| self.library.get(self.target(), name))
            .ok_or_else(|| tr!("motion-choose"))
    }

    fn projected(&self, motion: &Motion) -> Result<Motion, String> {
        let target = self.destination();
        let frames = match self.timing {
            Timing::Duration => motion.same_duration(target),
            Timing::Frames => motion.frames(),
            Timing::Selection => self.selection.span(),
            Timing::Custom => self.frames,
        };
        motion.project(
            target,
            Placement {
                frames,
                relative: self.relative,
                resize: self.resize,
            },
        )
    }

    fn change(&self) -> Result<Change, String> {
        match self.action() {
            Action::Save => {
                let source = self.source.as_ref().map_err(Clone::clone)?;
                Ok(Change::add(source.preset(&self.name)?))
            }
            Action::Rename => {
                let old = self.selected()?;
                let new = Motion::from_preset(old)?.preset(&self.name)?;
                if old.name == new.name {
                    return Err(tr!("motion-name-required"));
                }
                Ok(Change {
                    before: Some(old.clone()),
                    after: Some(new),
                })
            }
            Action::Remove if self.confirmed => Ok(Change {
                before: Some(self.selected()?.clone()),
                after: None,
            }),
            _ => Err(tr!("motion-confirm-remove")),
        }
    }
}

impl SuePaint {
    fn motion_form(&self, cx: &AppletContext<'_>) -> Result<Form, String> {
        let arena = &cx.world.arena;
        let picture = self.picture().ok_or_else(|| tr!("motion-select-one"))?;
        let sequence = anim::timeline(arena, picture).ok_or_else(|| tr!("motion-select-one"))?;
        let selection = self.timeline_selection(arena, sequence);
        let [index] = selection.tracks.as_slice() else {
            return Err(tr!("motion-select-one"));
        };
        let frame = self.doc().map_or(selection.start, |doc| doc.frame);
        let playhead = Destination::new(arena, picture, *index, frame)?;
        // A cel can have keys in the graph without having its own track.
        // Never silently save or apply a preset to the fallback track.
        if self.anim_ui.graph.open && self.timeline_key_layer(arena) != Some(playhead.layer()) {
            return Err(tr!("motion-select-one"));
        }
        let picked = Destination::new(arena, picture, *index, selection.start)?;
        let source = Motion::capture(arena, picture, &selection);
        let target = Motion::target(playhead.camera());
        let layer = arena
            .get_by_id(playhead.layer())
            .map_err(|_| tr!("motion-select-one"))?
            .name()
            .to_owned();
        let library = library::load(cx)?;
        let mut names: Vec<_> = library
            .for_target(target)
            .map(|preset| preset.name.clone())
            .collect();
        names.sort_by_cached_key(|name| name.to_lowercase());
        let last = self
            .anim_ui
            .motion
            .last
            .as_ref()
            .filter(|(kind, _)| kind == target);
        let choice = last
            .and_then(|(_, name)| names.iter().position(|n| n == name))
            .unwrap_or(0);
        let name = library::available(&library, target, &layer);
        let undo_name = self.anim_ui.motion.undo.as_ref().map(Change::name);
        let mut actions = Vec::new();
        if !names.is_empty() && !playhead.locked() {
            actions.push(Action::Apply);
        }
        if source.is_ok() || names.is_empty() {
            actions.push(Action::Save);
        }
        actions.push(Action::Import);
        if !names.is_empty() {
            actions.extend([Action::Export, Action::Rename, Action::Remove]);
        }
        if undo_name.is_some() {
            actions.push(Action::Undo);
        }
        let frames = source.as_ref().map_or(12, Motion::frames);
        let timing = if selection.span() > 1 {
            Timing::Selection
        } else {
            Timing::Duration
        };
        Ok(Form {
            picture,
            layer,
            playhead,
            picked,
            selection,
            source,
            library,
            names,
            choice,
            name,
            actions,
            action: 0,
            timing,
            frames,
            relative: true,
            resize: true,
            confirmed: false,
            undo_name,
            preview: Default::default(),
            error: None,
        })
    }

    pub(crate) fn ask_motion(&mut self, cx: &mut AppletContext<'_>) {
        match self.motion_form(cx) {
            Ok(form) => {
                self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Motion(Box::new(form)))))
            }
            Err(error) => cx.fail(error),
        }
    }

    pub(crate) fn motion_ok(&mut self, cx: &mut AppletContext<'_>, mut form: Box<Form>) {
        if let Err(error) = self.finish_motion(cx, &form) {
            form.error = Some(error);
            self.dialog = Some(Dialog::Anim(Box::new(AnimDialog::Motion(form))));
        }
    }

    fn finish_motion(&mut self, cx: &mut AppletContext<'_>, form: &Form) -> Result<(), String> {
        let id = || Some(sue_wm::AppletId::new(crate::ID).expect("valid applet id"));
        match form.action() {
            Action::Apply => {
                if self.picture() != Some(form.picture) {
                    return Err(tr!("motion-target-changed"));
                }
                let preset = form.selected()?;
                let motion = form.projected(&Motion::from_preset(preset)?)?;
                let target = form.destination();
                let edit = target.apply(&cx.world.arena, &motion)?;
                if Self::apply(cx, edit) {
                    self.anim_ui.motion.last = Some((preset.target.clone(), preset.name.clone()));
                    self.anim_ui.selection_picture = Some(form.picture);
                    self.anim_ui.selection = Some(Selection {
                        tracks: form.selection.tracks.clone(),
                        start: target.start(),
                        end: target.start() + motion.frames(),
                    });
                    self.go_to_frame(&cx.world.arena, i64::from(target.start()));
                }
            }
            Action::Import => {
                cx.request(ShellRequest::PickFile(
                    FilePick::open(id(), "anim-motion-read", &tr!("motion-import"))
                        .extensions(&["suemotion"])
                        .starting_in(self.last_dir.clone()),
                ));
            }
            Action::Export => {
                let preset = form.selected()?;
                self.anim_ui.motion.export = Some(anim::motion::presets::encode(preset)?);
                cx.request(ShellRequest::PickFile(
                    FilePick::save(
                        id(),
                        "anim-motion-write",
                        &tr!("motion-export"),
                        &library::filename(&preset.name),
                    )
                    .types(vec![FileType::new(&tr!("motion-file"), &["suemotion"])])
                    .starting_in(self.last_dir.clone()),
                ));
            }
            Action::Undo => {
                let undo = self
                    .anim_ui
                    .motion
                    .undo
                    .as_ref()
                    .ok_or_else(|| tr!("motion-library-changed"))?;
                library::commit(cx, undo)?;
                self.anim_ui.motion.undo = None;
                cx.notify(tr!("motion-undone"));
            }
            Action::Save | Action::Rename | Action::Remove => {
                let change = form.change()?;
                self.update_library(cx, change)?;
            }
        }
        Ok(())
    }
}

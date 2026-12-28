//! The color commands that are no tool key: Color Settings on the drawing
//! color (a double click on a color opens the same dialog), New Color Set
//! and Edit Color Sets (the Color Set palette's wrench has them). They are
//! here so that the command palette offers them and a key can be given to
//! them in Settings (none has one by default, as in Clip Studio Paint).
//!
//! Project Colors uses a dedicated palette history for shared edits.
//! Linking fills is a picture or story edit.

use sue_wm::{AppletContext, Call, Command, Facts, Flags, ItemState};

use crate::doc;
use crate::studio::SuePaint;

fn project_color(paint: &mut SuePaint, cx: &mut AppletContext<'_>, call: Call<'_>) {
    paint.project_color_action(cx, call.name);
}

fn project_state(paint: &SuePaint, facts: &Facts<'_>, call: Call<'_>) -> ItemState {
    let colors = &paint.project_colors;
    let selected = colors
        .selected
        .filter(|id| doc::swatches::color(facts.arena, *id).is_some());
    let fill = || {
        paint
            .layer()
            .and_then(|id| facts.arena.get_by_id(id).ok())
            .filter(|entity| {
                entity.class() == doc::FILL_LAYER && !sue_model::picture::is_locked(entity)
            })
    };
    super::when(match call.name {
        "color.project.show" | "color.project.add" | "color.project.copy_set" => true,
        "color.project.copy" => paint
            .color_sets
            .picked()
            .and_then(|i| paint.color_sets.cells().get(i))
            .is_some_and(Option::is_some),
        "color.project.undo" => colors.history.undo_label().is_some(),
        "color.project.redo" => colors.history.redo_label().is_some(),
        "color.project.new_fill" => selected.is_some() && paint.picture().is_some(),
        "color.project.animate" => {
            paint.project_frame(facts.arena).is_some() && colors.has_entries(facts.arena)
        }
        "color.project.key"
        | "color.project.unkey"
        | "color.project.previous_key"
        | "color.project.next_key" => {
            selected
                .zip(paint.project_frame(facts.arena))
                .is_some_and(|(id, at)| match call.name {
                    "color.project.key" => true,
                    "color.project.unkey" => {
                        doc::swatches::animation::exact(facts.arena, id, at.time()).is_some()
                    }
                    _ => at
                        .neighbor(facts.arena, id, call.name == "color.project.next_key")
                        .is_some(),
                })
        }
        "color.project.link" => {
            selected.is_some()
                && fill().is_some_and(|entity| doc::swatches::link(entity) != selected)
        }
        "color.project.unlink" => fill().and_then(doc::swatches::link).is_some(),
        _ => selected.is_some(),
    })
}

const fn project(name: &'static str, label: &'static str, icon: &'static str) -> Command<SuePaint> {
    Command::new(name, label, "color", project_color)
        .with(Flags::PALETTE)
        .icon(icon)
        .state(project_state)
}

pub(super) const COMMANDS: &[Command<SuePaint>] = &[
    project("color.project.show", "project-colors", "palette-color-set"),
    project("color.project.add", "project-color-add-current", "plus"),
    project("color.project.copy", "project-color-copy", "copy"),
    project("color.project.copy_set", "project-color-copy-set", "copy"),
    project(
        "color.project.use",
        "project-color-use",
        "palette-color-wheel",
    ),
    project("color.project.edit", "project-color-edit", "edit"),
    project("color.project.replace", "project-color-replace", "reload"),
    project("color.project.rename", "project-color-rename", "rename"),
    project("color.project.remove", "project-color-remove", "delete"),
    project("color.project.undo", "project-color-undo", "undo"),
    project("color.project.redo", "project-color-redo", "redo"),
    project(
        "color.project.new_fill",
        "project-color-new-fill",
        "tool-fill",
    ),
    project("color.project.link", "project-color-link", "link"),
    project("color.project.unlink", "project-color-unlink", "link"),
    project("color.project.animate", "swatch-time-open", "keyframes"),
    project(
        "color.project.key",
        "swatch-time-drawing-key",
        "keyframe-add",
    ),
    project("color.project.unkey", "swatch-time-delete", "delete"),
    project(
        "color.project.previous_key",
        "swatch-time-previous",
        "frame-prev",
    ),
    project("color.project.next_key", "swatch-time-next", "frame-next"),
    Command::new(
        "color.settings",
        "color-settings",
        "color",
        |paint: &mut SuePaint, _, _| paint.open_drawing_color_settings(),
    )
    .with(Flags::PALETTE)
    .icon("palette-color-wheel"),
    // The Color Set palette's wrench has these too.
    Command::new(
        "color.new_set",
        "new-color-set",
        "color",
        |paint: &mut SuePaint, _, _| paint.open_set_name(None),
    )
    .with(Flags::PALETTE)
    .icon("plus"),
    Command::new(
        "color.edit_sets",
        "edit-color-sets",
        "color",
        |paint: &mut SuePaint, _, _| paint.open_edit_sets(),
    )
    .with(Flags::PALETTE)
    .icon("palette-color-set"),
];

#[cfg(test)]
mod tests {
    use super::COMMANDS;

    #[test]
    fn the_color_commands_are_offered_with_their_labels_and_icons() {
        let _english = sue_lang::scope(sue_lang::ENGLISH);
        for command in COMMANDS {
            assert!(sue_lang::has("paint", command.label), "{}", command.name);
            assert!(command.flags.has(sue_wm::Flags::PALETTE));
            assert!(command.chords.is_empty(), "no key of its own");
            assert!(sue_wm::icons::Icon::from_name(command.icon).is_some());
        }
    }
}

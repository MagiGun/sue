//! What can be done on an endless canvas.
//!
//! It holds lines and pixels of any depth and no sheet of pixels, so most
//! of what works on a picture has nothing to work on there. This is the one
//! list of what does work: any command that is not on it, one added later
//! too, says that it does not before it can do anything
//! ([`SuePaint::run`]).

use sue_core::Arena;
use sue_wm::AppletContext;

use crate::studio::SuePaint;

/// Whole groups that do not touch the picture.
const GROUPS: &[&str] = &[
    "app.",
    "brush.",
    "help.",
    "info.",
    "sub_tool.",
    "subtool.",
    "subview.",
    "tool.",
    "tool_palette.",
    "touch.",
    "window.",
];

/// What of those does.
const BUT: &[&str] = &[
    // A second view of the same picture, or notes on it.
    "window.new",
    "window.review",
    // A picture as it is, sent to another device.
    "window.companion",
    "sub_tool.register_shape",
    "subview.eyedropper",
];

const COMMANDS: &[&str] = &[
    "auto.delete",
    "auto.delete_set",
    "auto.duplicate",
    "auto.export_set",
    "auto.import_set",
    "auto.new",
    "auto.new_set",
    "auto.rename",
    "auto.rename_set",
    "auto.restore_defaults",
    "color.edit_sets",
    "color.new_set",
    "color.settings",
    "color.swap",
    "color.transparent",
    "edit.clear",
    "edit.clear_history",
    "edit.copy",
    "edit.cut",
    "edit.flip_h",
    "edit.flip_v",
    "edit.paste",
    "edit.paste_here",
    "edit.redo",
    "edit.rotate180",
    "edit.screen_color",
    "edit.screen_color_hidden",
    "edit.undo",
    "file.close",
    "file.command_bar",
    "file.export.png",
    "file.fonts",
    "file.leave",
    "file.modifiers",
    "file.new",
    "file.new_avatar",
    "file.new_clipboard",
    "file.new_endless",
    "file.new_from_movie",
    "file.open",
    "file.preferences",
    "file.pressure",
    "file.recent.clear",
    "file.save",
    "file.save_as",
    "file.shared_folder",
    "file.shortcuts",
    "file.show_in_folder",
    "file.start_page",
    "item_bank.keep_sub_tool",
    "layer.collapse_all",
    "layer.delete",
    "layer.delete_hidden",
    "layer.duplicate",
    "layer.new",
    "layer.new.paper",
    "layer.new.raster_top",
    "layer.new.vector",
    "layer.order.back",
    "layer.order.down",
    "layer.order.front",
    "layer.order.up",
    "layer.palette_on_canvas",
    "layer.properties",
    "layer.rasterize",
    "layer.rename",
    "layer.reveal_active",
    "layer.select_above",
    "layer.select_all",
    "layer.select_below",
    "layer.select_none",
    "layer.toggle.clip",
    "layer.toggle.lock",
    "layer.toggle.visible",
    "material.delete",
    "material.export_pack",
    "material.favorite",
    "material.import_pack",
    "material.select_multiple",
    "select.all",
    "select.none",
    "view.actual",
    "view.double",
    "view.fit",
    "view.fit_navigator",
    "view.flip_h",
    "view.flip_v",
    "view.paper",
    "view.places",
    "view.reset_display",
    "view.reset_turn",
    "view.rotate_180",
    "view.rotate_270",
    "view.rotate_90",
    "view.rotate_left",
    "view.rotate_reset",
    "view.rotate_right",
    "view.zoom_in",
    "view.zoom_out",
];

/// Families whose names end in what they are for.
const FAMILIES: &[&str] = &[
    "file.recent.open.",
    "layer.palette_color.",
    "material.folder.",
    "material.size_",
    "material.sort_",
];

/// Whether `command` works on an endless canvas.
#[must_use]
pub fn allows(command: &str) -> bool {
    if BUT.contains(&command) {
        return false;
    }
    COMMANDS.contains(&command)
        || GROUPS
            .iter()
            .chain(FAMILIES)
            .any(|start| command.starts_with(start))
}

impl SuePaint {
    /// Whether `command` cannot be done on the picture in front because it
    /// is an endless canvas.
    pub(crate) fn endless_bars(&self, arena: &Arena, command: &str) -> bool {
        !allows(command) && self.endless(arena)
    }

    /// Says that what was asked for does not work on an endless canvas,
    /// when the picture in front is one; `true` then. For what comes to a
    /// picture on another way than a command: things dropped and pasted.
    pub(crate) fn endless_refuses(&self, cx: &mut AppletContext<'_>) -> bool {
        let endless = self.endless(&cx.world.arena);
        if endless {
            cx.notify(tr!("endless-only-lines"));
        }
        endless
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_on_the_list_is_a_command() {
        let registry = crate::commands::registry();
        for command in COMMANDS.iter().chain(BUT) {
            assert!(registry.has(command), "{command}");
        }
        for start in GROUPS.iter().chain(FAMILIES) {
            assert!(
                registry
                    .iter()
                    .any(|command| command.name.starts_with(start) || command.name == *start),
                "{start}"
            );
        }
    }

    #[test]
    fn what_works_on_pixels_is_not_on_it() {
        for command in [
            "edit.clear_outside",
            "edit.transform.free",
            "edit.canvas_size",
            "edit.cut_paste",
            "filter.blur.gaussian",
            "layer.delete_empty",
            "layer.flatten",
            "layer.merge_down",
            "layer.new.folder",
            "select.invert",
            "canvas.flip_h",
            "anim.new_timeline",
            "file.export.psd",
            "file.export.jpg",
            "auto.play",
            "color.project.animate",
            "a command there is not",
        ] {
            assert!(!allows(command), "{command}");
        }
    }
}

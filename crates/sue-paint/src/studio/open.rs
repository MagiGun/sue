//! A transform box or a puppet warp left open while something else is
//! done. The pixels under it are not the ones the history knows, so
//! nothing may change the picture or its history until it has ended:
//! Undo takes it back and is done; any other command keeps it first, as
//! Enter does; and one on a canvas no longer in front is kept there, in
//! that canvas's own history.

use sue_core::EntityId;
use sue_wm::AppletContext;

use super::SuePaint;

/// The commands that leave a box open: they set how it is drawn, how the
/// canvas is looked at and what the tools do, or belong to the box.
const MEANWHILE: &[&str] = &[
    "edit.transform.",
    "brush.",
    "color.swap",
    "color.transparent",
    "help.",
    "info.",
    "sub_tool.",
    "subview.",
    "tool.",
    "tool_palette.",
    "touch.",
    "view.",
    "window.",
];

/// Those among them that show another canvas.
const ANOTHER: &[&str] = &[
    "window.canvas.",
    "window.float",
    "window.next_tab",
    "window.prev_tab",
];

/// The flips turn the box itself when it holds vector lines.
const FLIPS: &[&str] = &["edit.flip_h", "edit.flip_v", "edit.rotate180"];

fn starts(command: &str, with: &[&str]) -> bool {
    with.iter().any(|start| command.starts_with(start))
}

impl SuePaint {
    /// The picture a box or a warp is open on.
    fn open_on(&self) -> Option<EntityId> {
        let transform = self.transform.as_ref().map(|session| session.picture);
        transform.or_else(|| self.warp.as_ref().map(|warp| warp.picture))
    }

    /// Ends what is open on its own canvas, whichever is in front: kept
    /// as Enter does, or taken back as Esc does.
    fn end_open(&mut self, cx: &mut AppletContext<'_>, keep: bool) {
        let front = self.active;
        while let Some(picture) = self.open_on() {
            let at = |doc: &super::Doc| doc.picture == picture;
            if self.picture() != Some(picture)
                && let Some(index) = self.docs.iter().position(at)
            {
                self.active = index;
            }
            if self.transform.is_some() {
                self.finish_transform(cx, keep);
            } else {
                self.finish_warp(cx, keep);
            }
            self.active = front;
        }
    }

    /// Keeps what is open, as Enter does.
    pub(crate) fn keep_open_box(&mut self, cx: &mut AppletContext<'_>) {
        self.end_open(cx, true);
    }

    /// Keeps what is open on a canvas that is no longer in front.
    pub(crate) fn keep_left_behind(&mut self, cx: &mut AppletContext<'_>) {
        if self.open_on().is_some_and(|on| self.picture() != Some(on)) {
            self.end_open(cx, true);
        }
    }

    /// `command` is about to run: keeps what is open unless the two go
    /// together.
    pub(crate) fn before_command(&mut self, command: &str, cx: &mut AppletContext<'_>) {
        let lines = (self.transform.as_ref()).is_some_and(|session| session.holds_lines());
        let together = starts(command, MEANWHILE) && !starts(command, ANOTHER)
            || lines && FLIPS.contains(&command);
        if !together {
            self.keep_open_box(cx);
        }
    }

    /// Undo or Redo while something is open. Undo takes it back: that was
    /// the last thing done. Redo has nothing to go on to once the box was
    /// moved. `true` when that is all there is to do.
    pub(crate) fn step_open(&mut self, cx: &mut AppletContext<'_>, redo: bool) -> bool {
        if self.open_on().is_none() {
            return false;
        }
        let moved = (self.transform.as_ref()).is_some_and(|session| !session.at_rest())
            || (self.warp.as_ref()).is_some_and(super::WarpSession::changed);
        if redo && moved {
            return true;
        }
        self.end_open(cx, false);
        !redo
    }
}

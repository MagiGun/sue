//! Recover demonstrably lost emphasis on an older Clip Studio import.
//! Cache the checked list for the lifetime of the dialog.
use super::{Outcome, note};
use crate::{clip_io::lettering, studio::SuePaint};
use egui::Ui;
use sue_wm::{AppletContext, Theme};

pub(super) fn body(ui: &mut Ui, preview: &lettering::Preview, theme: &Theme) -> Outcome {
    if preview.changes.is_empty() {
        note(ui, &tr!("lettering-original-none"), theme);
    } else {
        note(
            ui,
            &tr!("lettering-original-summary", count = preview.changes.len()),
            theme,
        );
        for change in &preview.changes {
            let style = match (change.bold, change.italic) {
                (true, true) => tr!("lettering-original-both"),
                (true, false) => tr!("lettering-original-bold"),
                (false, true) => tr!("lettering-original-italic"),
                _ => continue,
            };
            note(
                ui,
                &tr!(
                    "lettering-original-row",
                    name = change.name.clone(),
                    style = style
                ),
                theme,
            );
        }
    }
    if preview.protected > 0 || preview.edited > 0 {
        note(
            ui,
            &tr!(
                "lettering-original-skip",
                edited = preview.edited,
                protected = preview.protected
            ),
            theme,
        );
    }
    Outcome::Open
}

impl SuePaint {
    pub(super) fn recover_lettering_ok(
        &mut self,
        cx: &mut AppletContext<'_>,
        preview: &lettering::Preview,
    ) {
        if preview.changes.is_empty() {
            return;
        }
        if self.picture() != Some(preview.picture) {
            return cx.fail(tr!("lettering-original-stale"));
        }
        match lettering::restore(&cx.world.arena, preview) {
            Ok(edit) => {
                if Self::apply(cx, edit) {
                    cx.notify(tr!(
                        "lettering-original-done",
                        count = preview.changes.len()
                    ));
                }
            }
            Err(message) => cx.fail(message),
        }
    }
}

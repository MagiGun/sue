//! Back is a navigation request. Only a popup or editor that already
//! owns dismissal gets Escape. Leaving a page never closes its artwork.

use egui::{Context, Event, Key, Modifiers, Popup};
use sue_platform::time::Instant;

use super::{Shell, ShellIo, ShellRequest, touch::Tab};

/// Deliver the dismissal to the existing modal, sheet or menu, including
/// its own Cancel handling. It is a one-pass command, never a held key.
fn cancel(ctx: &Context) {
    ctx.input_mut(|input| {
        input.events.push(Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        });
    });
}

impl Shell {
    /// Route one system Back on the next UI pass. Coalesce duplicates
    /// before they can cancel one surface and leave the next.
    pub fn request_system_back(&mut self) {
        self.pending_back = true;
        self.touch();
    }

    pub(in crate::shell) fn route_system_back(
        &mut self,
        ctx: &Context,
        io: &mut ShellIo<'_>,
        now: Instant,
    ) {
        ctx.request_repaint();
        // A release still belongs to the current drag or stroke. A
        // cancelled edge swipe sends PointerGone without button-up.
        if ctx.input(|input| input.pointer.any_down() && input.pointer.latest_pos().is_some()) {
            return;
        }
        if Popup::is_any_open(ctx) {
            Popup::close_all(ctx);
            return;
        }
        if self.sue_menu_open()
            || crate::ui::MenuState::visible_last_pass(ctx)
            || self.quitting()
            || self.recovery.is_some()
            || self.shared.is_some()
            || self.shared_question.is_some()
            || self.about.is_some()
            || self.hub.library.editing()
            || ctx.memory(|memory| memory.top_modal_layer().is_some())
        {
            cancel(ctx);
            return;
        }
        if self.palette_open() {
            self.dismiss_overlays();
            return;
        }
        let editing = ctx.text_edit_focused();
        if editing {
            ctx.memory_mut(|memory| memory.stop_text_input());
        }
        // A phone's Settings window fills the page without a modal layer.
        if self.window_open {
            if !editing {
                self.close_window();
            }
            return;
        }
        if self.hub_open() && self.start_projects() && !self.hub.search.is_empty() {
            self.hub.search.clear();
            self.hub.library.extra = 0;
            return;
        }
        if editing {
            return;
        }
        if let Some(key) = self.views().last() {
            self.close_view(key, io, now);
            return;
        }
        if let Some(id) = self.page.as_ref() {
            if let Some(applet) = io.applets.get_mut(id) {
                if applet.captures_keys() {
                    cancel(ctx);
                    return;
                }
                // A page can own an internal route such as New Canvas.
                if applet.navigate("back") {
                    return;
                }
            }
            io.requests.push(ShellRequest::Hub);
        } else if self.hub.tab != Tab::Home {
            self.hub.tab = Tab::Home;
        } else {
            // The runtime settles edits and asks about unsaved work and
            // exports. Never issue the command that bypasses that check.
            io.requests
                .push(ShellRequest::Command("app.quit".to_owned()));
        }
    }
}

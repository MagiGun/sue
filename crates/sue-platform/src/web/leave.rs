//! Ask the browser to guard reload and navigation while Sue has
//! unsaved edits. Keep clean tabs eligible for the back/forward cache.

use std::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::Event;

type Listener = Closure<dyn FnMut(Event)>;

thread_local! {
    static GUARD: RefCell<Option<Listener>> = const { RefCell::new(None) };
}

/// Sync the browser's native leave prompt with the desktop quit check.
/// Some mobile browsers can suspend or close without this event. The
/// recovery save remains independent of browser navigation.
pub fn protect_unsaved(dirty: bool) {
    GUARD.with_borrow_mut(|listener| {
        if listener.is_some() == dirty {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        if let Some(guard) = listener.as_ref() {
            if window
                .remove_event_listener_with_callback("beforeunload", guard.as_ref().unchecked_ref())
                .is_ok()
            {
                *listener = None;
            }
        } else {
            let guard = Listener::new(|event: Event| {
                event.prevent_default();
                // Older browsers also check returnValue.
                let _ = js_sys::Reflect::set(
                    event.as_ref(),
                    &JsValue::from_str("returnValue"),
                    &JsValue::TRUE,
                );
            });
            if window
                .add_event_listener_with_callback("beforeunload", guard.as_ref().unchecked_ref())
                .is_ok()
            {
                *listener = Some(guard);
            }
        }
    });
}

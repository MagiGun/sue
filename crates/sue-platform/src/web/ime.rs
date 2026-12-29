//! Touch-only text input for the main browser canvas. The DOM endpoint
//! exists only during an edit. Keep native text and selection in egui.
use egui::{Context, Event, Id, ImeEvent, Key, Modifiers, PlatformOutput, RawInput};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use winit::event::{ElementState, TouchPhase, WindowEvent};

#[wasm_bindgen(module = "/src/web/ime.js")]
extern "C" {
    #[wasm_bindgen(js_name = installIme)]
    fn install(callback: &js_sys::Function) -> bool;
    #[wasm_bindgen(js_name = imeTap)]
    fn tap() -> bool;
    #[wasm_bindgen(js_name = imeOwnsFocus)]
    fn owns_focus() -> bool;
    #[wasm_bindgen(js_name = imeTarget)]
    fn target(event: &JsValue) -> bool;
    #[wasm_bindgen(js_name = imeUpdate)]
    fn update(flags: u32, left: f32, top: f32, right: f32, bottom: f32, x: f32, y: f32);
}

#[derive(Default)]
struct Input {
    installed: bool,
    tapped: bool,
    owner: Option<Id>,
    events: Vec<Event>,
    dismiss: bool,
}
thread_local! {
    static INPUT: RefCell<Input> = RefCell::new(Input::default());
}

pub(super) fn connect(wake: fn()) {
    if INPUT.with_borrow(|i| i.installed) {
        return;
    }
    let handler = Closure::<dyn Fn(String, String, u32)>::new(
        move |kind: String, text: String, flags: u32| {
            let changed = INPUT.with_borrow_mut(|state| {
                if state.owner.is_none() {
                    return false;
                }
                if kind == "blur" {
                    state.dismiss = true;
                } else {
                    event(&mut state.events, &kind, text, flags);
                }
                true
            });
            if changed {
                wake();
            }
        },
    );
    if install(handler.as_ref().unchecked_ref()) {
        INPUT.with_borrow_mut(|i| i.installed = true);
        handler.forget();
    }
}

// DOM default actions generate text. Only commands and navigation arrive
// as key events. Pair every press with a release even if Enter removes
// the input before an actual keyup.
fn event(events: &mut Vec<Event>, kind: &str, text: String, flags: u32) {
    match kind {
        "text" if !text.is_empty() => events.push(Event::Text(text)),
        "paste" if !text.is_empty() => events.push(Event::Paste(text)),
        "copy" => events.push(Event::Copy),
        "cut" => events.push(Event::Cut),
        "preedit" => events.push(Event::Ime(ImeEvent::Preedit {
            text,
            active_range_chars: None,
        })),
        "commit" => events.push(Event::Ime(ImeEvent::Commit(text))),
        "key" => {
            let Some(key) = Key::from_name(&text) else {
                return;
            };
            let modifiers = Modifiers {
                ctrl: flags & 1 != 0,
                mac_cmd: flags & 2 != 0,
                command: flags & 3 != 0,
                shift: flags & 4 != 0,
                alt: flags & 8 != 0,
            };
            for pressed in [true, false] {
                events.push(Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: pressed && flags & 16 != 0,
                    modifiers,
                });
            }
        }
        _ => {}
    }
}

/// Window clipboard shortcuts must not handle the same physical event.
pub(super) fn handles(event: &JsValue) -> bool {
    INPUT.with_borrow(|i| i.installed) && target(event)
}

/// iOS requires focus during the trusted user gesture. This is false for
/// mouse, pen, cancelled touches, drags and non-primary contacts.
pub(crate) fn tap_frame(event: &WindowEvent) -> bool {
    let tapped = matches!(event, WindowEvent::Touch(t) if t.phase == TouchPhase::Ended)
        && INPUT.with_borrow(|i| i.installed)
        && tap();
    INPUT.with_borrow_mut(|i| i.tapped = tapped);
    tapped
}

/// A newly focused edit may only have a cursor on the next pass. Number
/// fields first draw a drag target and turn into an edit after the tap.
/// Finish that transition before returning to the browser, without
/// replaying the tap or painting the first pass.
pub(crate) fn finish_tap(ctx: &Context) {
    if !INPUT.with_borrow(|i| i.tapped)
        || ctx.current_pass_index() > 0
        || ctx.output(|o| o.ime.is_some())
    {
        return;
    }
    if let Some(id) = ctx.memory(|m| m.focused())
        && let Some(response) = ctx.read_response(id)
        && (ctx.text_edit_focused() || response.sense.senses_drag())
    {
        ctx.request_discard("focus the tapped field before the soft keyboard opens");
    }
}

/// A quick tap can otherwise deliver an old composition to the next
/// field when a redraw is still pending.
pub(crate) fn before_pointer(event: &WindowEvent) -> bool {
    let pressed = match event {
        WindowEvent::Touch(t) => t.phase == TouchPhase::Started,
        WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
        _ => false,
    };
    pressed && INPUT.with_borrow(|i| !i.events.is_empty())
}

pub(crate) fn input(ctx: &Context, raw: &mut RawInput) {
    if !INPUT.with_borrow(|i| i.installed) {
        return;
    }
    if owns_focus() {
        // winit reports the canvas blur even though our temporary input
        // still has keyboard focus in the same document.
        raw.focused = true;
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .focused = Some(true);
        raw.events
            .retain(|e| !matches!(e, Event::WindowFocused(false)));
    }
    let focused = ctx.memory(|m| m.focused());
    INPUT.with_borrow_mut(|i| {
        if i.owner != focused || focused.is_none() {
            i.events.clear();
            i.dismiss = false;
            return;
        }
        if !i.events.is_empty() {
            raw.events.append(&mut i.events);
            if i.dismiss {
                ctx.request_repaint();
            }
        } else if std::mem::take(&mut i.dismiss)
            && let Some(id) = focused
        {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
    });
}

pub(crate) fn output(ctx: &Context, out: &PlatformOutput) {
    if !INPUT.with_borrow(|i| i.installed) {
        return;
    }
    let owner = ctx.memory(|m| m.focused()).filter(|_| out.ime.is_some());
    let (changed, tapped) = INPUT.with_borrow_mut(|i| {
        let changed = i.owner != owner;
        if changed {
            i.events.clear();
            i.dismiss = false;
            i.owner = owner;
        }
        (changed, std::mem::take(&mut i.tapped))
    });
    let Some((_, ime)) = owner.zip(out.ime) else {
        update(0, 0., 0., 0., 0., 0., 0.);
        return;
    };
    let zoom = ctx.zoom_factor();
    let password = ime.purpose == egui::IMEPurpose::Password;
    let flags = 1
        | (u32::from(changed) << 1)
        | (u32::from(password) << 2)
        | (u32::from(ime.should_interrupt_composition) << 3);
    // An empty search and the space after a short name are still
    // editable. The IME rectangle alone can cover only the glyphs.
    let rect = owner
        .filter(|_| tapped)
        .and_then(|id| ctx.read_response(id))
        .map_or(ime.rect, |response| {
            let transform = ctx
                .layer_transform_to_global(response.layer_id)
                .unwrap_or_default();
            ime.rect.union(transform * response.interact_rect)
        })
        .expand(6.);
    update(
        flags,
        rect.left() * zoom,
        rect.top() * zoom,
        rect.right() * zoom,
        rect.bottom() * zoom,
        ime.cursor_rect.left() * zoom,
        ime.cursor_rect.top() * zoom,
    );
}

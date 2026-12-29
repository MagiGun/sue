//! Keep the page canvas at the origin. The canvas buffer, pen, touch
//! and file drops all use window coordinates, even on a notched phone.
use crate::SafeAreaInsets;
use js_sys::Reflect;
use std::cell::Cell;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{EventTarget, Window};

thread_local! {
    // Only read layout after a viewport change, never on each pen sample.
    static CACHE: Cell<Option<([f32;2],SafeAreaInsets)>> = const { Cell::new(None) };
}

pub(crate) fn bars(size: [f32; 2]) -> SafeAreaInsets {
    if let Some((previous, bars)) = CACHE.get()
        && size == previous
    {
        return bars;
    }
    let bars = web_sys::window()
        .map(|w| measure(&w, size))
        .unwrap_or_default();
    CACHE.set(Some((size, bars)));
    bars
}

fn viewport(window: &Window) -> Option<EventTarget> {
    Reflect::get(window, &JsValue::from_str("visualViewport"))
        .ok()?
        .dyn_into()
        .ok()
}

fn measure(window: &Window, [width, height]: [f32; 2]) -> SafeAreaInsets {
    let style = window
        .document()
        .and_then(|d| d.document_element())
        .and_then(|root| window.get_computed_style(&root).ok().flatten());
    let px = |name: &str| -> f32 {
        style
            .as_ref()
            .and_then(|s| s.get_property_value(name).ok())
            .and_then(|s| s.trim().strip_suffix("px")?.parse().ok())
            .filter(|v: &f32| v.is_finite() && *v >= 0.)
            .unwrap_or_default()
    };
    let mut bars = SafeAreaInsets {
        top: px("--sue-top"),
        right: px("--sue-right"),
        bottom: px("--sue-bottom"),
        left: px("--sue-left"),
    };
    // A soft keyboard may shrink the visual viewport alone. Dynamic
    // canvas height can already reflect it. Only exclude the overlap.
    let Some(view) = viewport(window) else {
        return bars;
    };
    let metric = |name: &str| {
        Reflect::get(&view, &JsValue::from_str(name))
            .ok()
            .and_then(|v| v.as_f64())
            .map(|n| n as f32)
            .filter(|v| v.is_finite())
    };
    if let (Some(scale), Some(w), Some(h)) = (metric("scale"), metric("width"), metric("height"))
        && (scale - 1.).abs() < 0.01
        && (w - width).abs() <= 1.
        && h > 0.
        && h < height - 1.
    {
        let top = metric("offsetTop")
            .unwrap_or_default()
            .clamp(0., height - h);
        bars.top = bars.top.max(top);
        bars.bottom = bars.bottom.max(height - h - top);
    }
    bars
}

pub(super) fn connect(window: &Window) {
    let changed = |_: JsValue| {
        CACHE.set(None);
        super::wake();
    };
    for kind in ["resize", "orientationchange", "pageshow"] {
        super::listen(window, kind, false, changed);
    }
    if let Some(view) = viewport(window) {
        for kind in ["resize", "scroll"] {
            super::listen(&view, kind, false, changed);
        }
    }
}

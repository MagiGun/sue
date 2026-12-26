//! Winit receives the points in a browser's coalesced move. Pair them
//! with the pressure, tilt, twist and device time of each corresponding
//! sample. The parent event summarizes the batch and mustn't be added
//! a second time.

use crate::stylus::{DeviceClock, Reading, queue_reading};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::PointerEvent;

fn history(event: &PointerEvent) -> Option<js_sys::Array> {
    // Optional even on recent browsers (e.g. insecure contexts).
    let method = js_sys::Reflect::get(event, &JsValue::from_str("getCoalescedEvents"))
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    method.call0(event).ok()?.dyn_into().ok()
}

pub(super) fn read(clock: &mut DeviceClock, event: &PointerEvent, lifts: bool) {
    let now = crate::time::since_start().as_secs_f64();
    let mut take = |p: &PointerEvent| {
        let age = (event.time_stamp() - p.time_stamp()).max(0.0) / 1000.0;
        let time = clock.seconds_of(p.time_stamp(), now - age);
        let eraser = p.buttons() & 32 != 0 || p.button() == 5;
        let mut reading = Reading::of_browser_pen(
            time,
            !lifts && (p.buttons() & 1 != 0 || eraser),
            p.pressure(),
            [p.tilt_x(), p.tilt_y()],
            p.twist(),
            [p.client_x(), p.client_y()],
        );
        reading.eraser = eraser;
        queue_reading(reading);
    };
    if event.type_() == "pointermove"
        && let Some(points) = history(event)
    {
        let mut sent = false;
        for point in points.iter() {
            if let Some(p) = point.dyn_ref::<PointerEvent>()
                && p.pointer_id() == event.pointer_id()
                && p.pointer_type() == "pen"
            {
                take(p);
                sent = true;
            }
        }
        if sent {
            return;
        }
    }
    take(event);
}

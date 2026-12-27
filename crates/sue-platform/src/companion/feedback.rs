//! Common wire data for the LAN listener and browser-local controller.
//! Only numeric controls, RGB values and flags. No labels, paths, names,
//! history entries or canvas content can enter a status or tap response.

use crate::time::Instant;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

/// Small, fixed set of controls displayed on the paired pad. The tool is
/// an index into the localized controls supplied with the static page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readout {
    pub tool: u8,
    pub size: f32,
    pub locked: bool,
    pub main: [u8; 3],
    pub sub: [u8; 3],
    pub sub_active: bool,
    pub transparent: bool,
    pub zoom: f32,
    pub flipped: bool,
    pub frame: u32,
    pub frames: u32,
    pub playing: bool,
    pub undo: bool,
    pub redo: bool,
}

/// One fresh tap, consumed exactly once by the host. The controller's
/// serial stays in the transport, never in a command or applet.
#[derive(Debug)]
pub struct Tap {
    pub word: String,
    pub(super) serial: u32,
    pub(super) session: Arc<()>,
}

/// What the host actually observed after dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultCode {
    Changed,
    Unchanged,
    Blocked,
    Expired,
}

#[derive(Default)]
pub(super) struct Display(Option<(Instant, Readout)>);

impl Display {
    pub(super) fn update(&mut self, now: Instant, data: Readout) {
        self.0 = Some((now, data));
    }

    pub(super) fn response(
        &self,
        now: Instant,
        approved: bool,
        result: Option<ResultCode>,
    ) -> Value {
        if !approved {
            return json!({"status":"pending"});
        }
        let mut body = json!({"status":"connected"});
        if let Some(code) = result {
            body["result"] = Value::from(match code {
                ResultCode::Changed => "changed",
                ResultCode::Unchanged => "unchanged",
                ResultCode::Blocked => "blocked",
                ResultCode::Expired => "expired",
            });
        }
        // The event loop may have stalled, or a tab may be suspended.
        // Do not keep presenting an old readout as current.
        if let Some((at, d)) = self.0
            && now.saturating_duration_since(at) < Duration::from_secs(2)
        {
            body["pad"] = json!({
                "tool":d.tool, "size":d.size, "locked":d.locked,
                "main":d.main, "sub":d.sub, "subActive":d.sub_active,
                "transparent":d.transparent, "zoom":d.zoom, "flipped":d.flipped,
                "frame":d.frame, "frames":d.frames, "playing":d.playing,
                "undo":d.undo, "redo":d.redo,
            });
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readouts_are_bounded_fresh_and_only_for_approved_pads() {
        let now = Instant::now();
        let mut display = Display::default();
        display.update(
            now,
            Readout {
                tool: 2,
                size: 4.5,
                locked: false,
                main: [0, 32, 255],
                sub: [255; 3],
                sub_active: true,
                transparent: false,
                zoom: 1.5,
                flipped: true,
                frame: 1,
                frames: 12,
                playing: true,
                undo: true,
                redo: false,
            },
        );
        assert_eq!(
            display.response(now, false, Some(ResultCode::Changed)),
            json!({"status":"pending"})
        );
        let body = display.response(now, true, Some(ResultCode::Unchanged));
        assert_eq!(body["result"], "unchanged");
        assert_eq!(body["pad"]["main"], json!([0, 32, 255]));
        assert_eq!(body["pad"]["frame"], 1);
        assert!(body.to_string().len() < 460);
        assert_eq!(
            display.response(now + Duration::from_secs(2), true, None),
            json!({"status":"connected"})
        );
    }
}

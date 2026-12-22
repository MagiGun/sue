//! Native Android classifies each pointer independently, including a
//! finger and an inverted stylus with exactly the same pressure. The APK
//! adapter in packaging/android/winit_input.py carries this information
//! just until this boundary. Everything downstream sees ordinary touches.

use winit::event::{Touch, TouchPhase};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Finger,
    Stylus,
    Eraser,
    Palm,
    Unknown,
}

impl Tool {
    fn pen(self) -> Option<bool> {
        match self {
            Self::Finger => Some(false),
            Self::Stylus | Self::Eraser => Some(true),
            Self::Palm | Self::Unknown => None,
        }
    }
}

// Android pointer numbers are nonnegative i32s. A stock winit build
// has no marker, so its original pressure-based fallback still works.
fn decode(id: u64) -> (u64, Tool, bool) {
    if id >> 40 != 0x53_55_45 {
        return (id, Tool::Unknown, false);
    }
    let flags = (id >> 32) as u8;
    let tool = match flags & 0x7f {
        1 => Tool::Finger,
        2 => Tool::Stylus,
        3 => Tool::Eraser,
        4 => Tool::Palm,
        // A mouse or unknown source stays on the existing route.
        _ => Tool::Unknown,
    };
    (id & 0xffff_ffff, tool, flags & 0x80 != 0)
}

#[derive(Clone, Copy, Debug)]
struct Contact {
    native: u64,
    tool: Tool,
    touch: Touch,
}

impl Contact {
    fn cancel(self) -> Touch {
        Touch {
            phase: TouchPhase::Cancelled,
            force: None,
            ..self.touch
        }
    }

    fn announce(self, stream: &mut crate::stylus::Stream) {
        if self.touch.phase == TouchPhase::Started {
            stream.android_contact(self.touch.id, self.tool.pen(), self.tool == Tool::Eraser);
        }
    }
}

#[derive(Default)]
pub(super) struct Contacts {
    active: Vec<Contact>,
    serial: u32,
}

#[derive(Default)]
struct Routed {
    cancelled: Vec<Touch>,
    forward: Option<Contact>,
}

impl Contacts {
    fn clear(&mut self) -> Vec<Touch> {
        self.active.drain(..).map(Contact::cancel).collect()
    }

    pub(super) fn eraser(&self, id: u64) -> bool {
        self.active
            .iter()
            .any(|p| p.touch.id == id && p.tool == Tool::Eraser)
    }

    fn allocate(&mut self) -> u64 {
        // Android frequently reuses pointer zero within a single UI
        // frame. A fresh public ID keeps both tools' identities intact
        // until egui and the canvas have read the entire event batch.
        loop {
            self.serial = self.serial.wrapping_add(1);
            let id = u64::from(self.serial);
            if !self.active.iter().any(|p| p.touch.id == id) {
                return id;
            }
        }
    }

    fn route(&mut self, mut touch: Touch) -> Routed {
        let mut out = Routed::default();
        let (native, tool, rejected) = decode(touch.id);
        let known = self.active.iter().position(|contact| {
            contact.native == native && contact.touch.device_id == touch.device_id
        });
        // A suppressed finger must not move or lift a pen that now
        // owns its old pointer number. Explicit system cancels win.
        if matches!(tool, Tool::Finger | Tool::Palm)
            && touch.phase != TouchPhase::Cancelled
            && !rejected
            && known.is_some_and(|index| self.active[index].tool.pen() == Some(true))
        {
            return out;
        }
        if rejected || tool == Tool::Palm || touch.phase == TouchPhase::Cancelled {
            // A palm may first be reported as an ordinary finger. End
            // that contact as a cancellation, never a completed tap.
            if let Some(index) = known {
                out.cancelled.push(self.active.remove(index).cancel());
            }
            return out;
        }
        if touch.phase == TouchPhase::Started {
            let pen = tool.pen() == Some(true);
            if !pen && self.active.iter().any(|p| p.tool.pen() == Some(true)) {
                return out;
            }
            if pen {
                // Do not let a resting hand own egui's primary pointer
                // when the pen lands. A later finger needs a fresh Down.
                out.cancelled = self.clear();
            } else if let Some(index) = known {
                out.cancelled.push(self.active.remove(index).cancel());
            }
            if self.active.len() >= 32 {
                return out;
            }
            touch.id = self.allocate();
            let contact = Contact {
                native,
                tool,
                touch,
            };
            self.active.push(contact);
            out.forward = Some(contact);
        } else if let Some(index) = known {
            let contact = &mut self.active[index];
            touch.id = contact.touch.id;
            contact.touch = touch;
            out.forward = Some(*contact);
            if touch.phase == TouchPhase::Ended {
                self.active.remove(index);
            }
        }
        out
    }
}

#[cfg(target_os = "android")]
impl super::DesktopHost {
    fn cancel_android_touch(&mut self, touch: Touch) {
        let event = super::OsWindowEvent::Touch(touch);
        self.route_pointer(&event);
        let _ = self.egui.on_window_event(&self.window, &event);
        self.window.request_redraw();
    }

    pub(super) fn cancel_android_contacts(&mut self) {
        for touch in self.android_contacts.clear() {
            self.cancel_android_touch(touch);
        }
    }

    /// Filter before both the stylus router and egui. Dropping a palm
    /// from only one stream could still start a pan or a two-finger undo.
    pub(super) fn android_event(
        &mut self,
        event: super::OsWindowEvent,
    ) -> Option<super::OsWindowEvent> {
        match event {
            super::OsWindowEvent::Touch(touch) => {
                let routed = self.android_contacts.route(touch);
                for cancelled in routed.cancelled {
                    self.cancel_android_touch(cancelled);
                }
                let contact = routed.forward?;
                if contact.touch.phase == TouchPhase::Started {
                    crate::stylus::real(|stream| contact.announce(stream));
                }
                Some(super::OsWindowEvent::Touch(contact.touch))
            }
            super::OsWindowEvent::Focused(false) => {
                self.cancel_android_contacts();
                Some(event)
            }
            _ => Some(event),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    use winit::event::{DeviceId, Force};

    fn touch(tool: u8, id: u32, phase: TouchPhase) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            id: 0x5355_4500_0000_0000 | (u64::from(tool) << 32) | u64::from(id),
            phase,
            location: winit::dpi::PhysicalPosition::new(37., 48.),
            force: Some(Force::Normalized(0.625)),
        }
    }

    #[test]
    fn android_input_distinguishes_equal_pressure_and_pointer_reuse_in_one_frame() {
        let mut contacts = Contacts::default();
        let mut stream = crate::stylus::Stream::new();
        let finger = contacts.route(touch(1, 0, Started)).forward.unwrap();
        finger.announce(&mut stream);
        let mut motion = touch(1, 0, Moved);
        motion.force = Some(Force::Normalized(0.912));
        let moved = contacts.route(motion).forward.unwrap();
        assert_eq!(moved.touch.id, finger.touch.id);
        assert_eq!(moved.touch.force, motion.force);
        assert_eq!(
            contacts.route(touch(1, 0, Ended)).forward.unwrap().touch.id,
            finger.touch.id
        );
        let pen = contacts.route(touch(2, 0, Started)).forward.unwrap();
        pen.announce(&mut stream);
        assert_ne!(finger.touch.id, pen.touch.id);
        assert_eq!(pen.touch.id >> 32, 0);
        assert_eq!(finger.touch.force, pen.touch.force);
        assert_eq!(stream.touch_kind(finger.touch.id), Some(false));
        assert_eq!(stream.touch_kind(pen.touch.id), Some(true));
        assert!(!contacts.eraser(pen.touch.id));
        let eraser = contacts.route(touch(3, 0, Started)).forward.unwrap();
        eraser.announce(&mut stream);
        assert!(contacts.eraser(eraser.touch.id));
        assert_eq!(stream.touch_kind(eraser.touch.id), Some(true));
        assert!(stream.tool().1);
        let tip = contacts.route(touch(2, 0, Started)).forward.unwrap();
        tip.announce(&mut stream);
        assert!(!stream.tool().1);
    }

    #[test]
    fn android_input_excludes_palms_and_keeps_the_stylus_primary() {
        let mut contacts = Contacts::default();
        assert!(contacts.route(touch(4, 0, Started)).forward.is_none());
        let first = contacts.route(touch(1, 0, Started)).forward.unwrap();
        let other = contacts.route(touch(1, 1, Started)).forward.unwrap();
        assert_ne!(first.touch.id, other.touch.id);
        let pen = contacts.route(touch(2, 2, Started));
        assert_eq!(pen.cancelled.len(), 2);
        assert!(
            pen.cancelled
                .iter()
                .all(|t| t.phase == Cancelled && t.force.is_none())
        );
        assert!(contacts.route(touch(1, 3, Started)).forward.is_none());
        assert!(contacts.route(touch(1, 1, Moved)).forward.is_none());
        assert!(contacts.route(touch(4, 1, Moved)).forward.is_none());
        for phase in [Started, Moved, Ended] {
            for tool in [1, 4] {
                let stale = contacts.route(touch(tool, 2, phase));
                assert!(stale.cancelled.is_empty() && stale.forward.is_none());
            }
        }
        let up = contacts.route(touch(2, 2, Ended)).forward.unwrap();
        assert_eq!(up.touch.id, pen.forward.unwrap().touch.id);
        assert!(contacts.route(touch(1, 3, Ended)).forward.is_none());
        assert!(contacts.route(touch(1, 3, Started)).forward.is_some());
    }

    #[test]
    fn android_input_reclassification_cancel_and_suspend_finish_each_contact_once() {
        let mut contacts = Contacts::default();
        for (tool, phase) in [(4, Moved), (0x81, Ended), (1, Cancelled)] {
            let finger = contacts.route(touch(1, 7, Started)).forward.unwrap();
            let rejected = contacts.route(touch(tool, 7, phase));
            assert!(rejected.forward.is_none());
            assert_eq!(rejected.cancelled, vec![finger.cancel()]);
            assert!(contacts.route(touch(1, 7, Ended)).forward.is_none());
        }
        let down = contacts.route(touch(3, 7, Started)).forward.unwrap();
        assert_eq!(contacts.clear(), vec![down.cancel()]);
        assert!(contacts.clear().is_empty());
        assert!(!contacts.eraser(down.touch.id));
        assert!(contacts.route(touch(3, 7, Moved)).forward.is_none());
    }

    #[test]
    fn android_input_stock_winit_and_unknown_tools_do_not_claim_a_pen_identity() {
        let mut contacts = Contacts::default();
        for id in [
            0,
            1,
            u64::from(u32::MAX),
            0x5355_4500_0000_0000,
            0x5355_4505_0000_0001,
        ] {
            let mut original = touch(0, 0, Started);
            original.id = id;
            let contact = contacts.route(original).forward.unwrap();
            assert_eq!(contact.tool.pen(), None);
            assert_eq!(contact.touch.force, original.force);
            assert_eq!(contact.touch.id >> 32, 0);
            original.phase = Ended;
            assert_eq!(
                contacts.route(original).forward.unwrap().touch.id,
                contact.touch.id
            );
        }
    }
}

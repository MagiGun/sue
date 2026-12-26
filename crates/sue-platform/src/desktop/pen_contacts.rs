//! A positively identified pen takes over from fingers. Both egui and
//! the stylus stream must see the old contacts end before the press,
//! even if winit emulated a mouse for the pen but not for the palm.

use winit::event::{Touch, TouchPhase};

#[derive(Default)]
pub(super) struct Contacts {
    active: Vec<Touch>,
    ink: Option<u64>,
    browser_down: bool,
    #[cfg(any(target_arch = "wasm32", test))]
    eraser_button: bool,
}

impl Contacts {
    fn cancel(&mut self) -> Vec<Touch> {
        self.ink = None;
        self.active
            .drain(..)
            .map(|touch| Touch {
                phase: TouchPhase::Cancelled,
                force: None,
                ..touch
            })
            .collect()
    }

    /// None drops the event. Never forward a move or release for a
    /// contact that was suppressed, even after the pen lifts.
    fn touch(&mut self, touch: Touch, identified: bool) -> Option<Vec<Touch>> {
        let mut cancelled = Vec::new();
        if touch.phase == TouchPhase::Started {
            if self.ink.is_some() || self.browser_down {
                return None;
            }
            if identified {
                cancelled = self.cancel();
                self.ink = Some(touch.id);
            }
            self.active.push(touch);
        } else {
            let index = self.active.iter().position(|current| {
                current.id == touch.id && current.device_id == touch.device_id
            })?;
            if touch.phase == TouchPhase::Moved {
                self.active[index] = touch;
            } else {
                self.active.remove(index);
                if self.ink == Some(touch.id) {
                    self.ink = None;
                }
            }
        }
        Some(cancelled)
    }

    #[cfg(any(target_arch = "wasm32", test))]
    fn browser(
        &mut self,
        event: &mut super::OsWindowEvent,
        reading: Option<crate::stylus::Reading>,
    ) -> Vec<Touch> {
        use winit::event::{ElementState, MouseButton, WindowEvent};

        if let Some(packet) = reading {
            self.browser_down = packet.pressure.is_some();
        }
        // PointerEvent button 5 is the eraser end. Winit maps it to an
        // extra mouse button, which egui ignores. Pair only a confirmed
        // pen press and its release. Leave real extra mouse buttons alone.
        if let WindowEvent::MouseInput { state, button, .. } = event
            && *button == MouseButton::Other(5)
        {
            let pressed = *state == ElementState::Pressed;
            if (pressed && reading.is_some_and(|r| r.eraser && r.pressure.is_some()))
                || (!pressed && self.eraser_button)
            {
                self.eraser_button = pressed;
                *button = MouseButton::Left;
            }
        }
        if self.browser_down && !self.active.is_empty() {
            self.cancel()
        } else {
            Vec::new()
        }
    }
}

#[cfg(any(target_os = "windows", target_arch = "wasm32"))]
impl super::DesktopHost {
    fn cancel_before_pen(&mut self, cancelled: Vec<Touch>, now: f64) {
        if !cancelled.is_empty() {
            crate::stylus::real(|stream| self.pen.cancel_touch(stream, now));
            for touch in cancelled {
                let event = super::OsWindowEvent::Touch(touch);
                let _ = self.egui.on_window_event(&self.window, &event);
            }
        }
    }

    pub(super) fn route_contact(&mut self, touch: Touch, identified: bool, now: f64) -> bool {
        let Some(cancelled) = self.pen_contacts.touch(touch, identified) else {
            return false;
        };
        self.cancel_before_pen(cancelled, now);
        if touch.phase == TouchPhase::Started {
            crate::stylus::real(|stream| stream.mark_touch(touch.id, identified));
        }
        true
    }

    pub(super) fn cancel_pen_contacts(&mut self) {
        let now = crate::time::since_start().as_secs_f64();
        let cancelled = std::mem::take(&mut self.pen_contacts).cancel();
        self.cancel_before_pen(cancelled, now);
        #[cfg(target_arch = "wasm32")]
        {
            self.pen.flush_frame();
            crate::stylus::real(|stream| {
                let browser = crate::stylus::PenSource::Browser;
                if stream.touches(browser) {
                    stream.push_unplaced(browser, now, None, (None, false));
                }
            });
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn browser_input(
        &mut self,
        mut event: super::OsWindowEvent,
    ) -> Option<super::OsWindowEvent> {
        let reading = self.pen.browser_reading();
        let cancelled = self.pen_contacts.browser(&mut event, reading);
        if let Some(packet) = reading {
            self.cancel_before_pen(cancelled, packet.time);
            // Hover cannot drag a finger's emulated primary pointer.
            if !self.pen_contacts.active.is_empty()
                && matches!(event, super::OsWindowEvent::CursorMoved { .. })
            {
                return None;
            }
            // A finger may land immediately after the pen lifts and
            // before the next redraw. Place that lift first.
            if !self.pen_contacts.browser_down
                && matches!(&event, super::OsWindowEvent::Touch(t) if t.phase == TouchPhase::Started)
            {
                self.pen.flush_frame();
            }
        }
        Some(event)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stylus::Reading;
    use TouchPhase::{Cancelled, Ended, Moved, Started};
    use winit::event::{DeviceId, ElementState, Force, MouseButton, WindowEvent};

    fn touch(id: u64, phase: TouchPhase) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            id,
            phase,
            location: winit::dpi::PhysicalPosition::new(42., 56.),
            force: Some(Force::Normalized(0.5)),
        }
    }

    fn two_fingers(contacts: &mut Contacts) {
        for phase in [Started, Moved] {
            for id in [1, 2] {
                assert!(contacts.touch(touch(id, phase), false).unwrap().is_empty());
            }
        }
    }

    fn cancelled_both(cancelled: &[Touch]) {
        assert_eq!(cancelled.len(), 2);
        for (id, contact) in [1, 2].into_iter().zip(cancelled) {
            assert_eq!(contact.id, id);
            assert_eq!(contact.phase, Cancelled);
            assert_eq!(contact.force, None);
        }
    }

    #[test]
    fn ink_cancels_every_finger_and_quarantines_old_releases() {
        let mut contacts = Contacts::default();
        two_fingers(&mut contacts);
        cancelled_both(&contacts.touch(touch(3, Started), true).unwrap());
        assert!(contacts.touch(touch(4, Started), false).is_none());
        assert!(contacts.touch(touch(1, Moved), false).is_none());
        assert!(contacts.touch(touch(3, Moved), true).is_some());
        assert!(contacts.touch(touch(3, Ended), false).is_some());
        assert!(contacts.touch(touch(2, Ended), false).is_none());
        assert!(contacts.touch(touch(4, Ended), false).is_none());
        two_fingers(&mut contacts);
    }

    #[test]
    fn browser_hover_allows_multitouch_and_eraser_is_a_paired_primary_press() {
        let mut contacts = Contacts::default();
        let packet = Reading::of_browser_pen(0., false, 0., [0, 0], 0, [1, 1]);
        let button = |state| WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            button: MouseButton::Other(5),
            state,
        };
        let mut press = button(ElementState::Pressed);
        assert!(contacts.browser(&mut press, Some(packet)).is_empty());
        assert_eq!(press, button(ElementState::Pressed));
        two_fingers(&mut contacts);
        let eraser = Reading {
            pressure: Some(0.),
            eraser: true,
            ..packet
        };
        cancelled_both(&contacts.browser(&mut press, Some(eraser)));
        assert!(matches!(
            press,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                ..
            }
        ));
        assert!(contacts.touch(touch(3, Started), false).is_none());
        let mut lift = button(ElementState::Released);
        contacts.browser(&mut lift, Some(packet));
        assert!(matches!(
            lift,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                ..
            }
        ));
        assert!(contacts.touch(touch(1, Ended), false).is_none());
        two_fingers(&mut contacts);
        assert!(contacts.browser(&mut press, Some(packet)).is_empty());
        for id in [1, 2] {
            assert!(contacts.touch(touch(id, Ended), false).is_some());
        }
    }
}

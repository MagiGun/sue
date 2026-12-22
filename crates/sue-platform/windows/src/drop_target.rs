//! OLE file and image drops. A single IDropTarget owns a window, so it
//! must accept Explorer paths as well as virtual files from browsers.
//! All calls stay in the window thread's single-threaded apartment.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use windows::Win32::Foundation::{HWND, POINTL};
use windows::Win32::System::Com::IDataObject;
use windows::Win32::System::Ole::{
    DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE, IDropTarget, IDropTarget_Impl, OleInitialize,
    OleUninitialize, RegisterDragDrop, RevokeDragDrop,
};
use windows::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
use windows::core::{Ref, Result, implement};

mod data;

/// The application accepts at most one representation of the same drop.
pub enum Event {
    /// Explorer paths hovering over the window.
    Hover(Vec<PathBuf>),
    /// An updated OLE cursor location during a drag.
    Move,
    /// Clear the hover even if the drop yielded no readable data.
    Leave,
    /// The original file paths, in order.
    Files(Vec<PathBuf>),
    /// A virtual file or PNG. The application must check the content.
    Bytes(Vec<u8>),
    /// A CF_HTML fragment, including the clipboard header.
    Html(Vec<u8>),
    /// A Unicode URL offered by the source.
    Url(String),
}

/// Revoke before destroying the window. HWND keeps this on the registering thread.
pub struct Registration(HWND);

impl Registration {
    /// Register on the thread that owns the window. The callback gets
    /// physical screen coordinates and answers whether it took the event.
    /// An unrecognized representation lets the next one be tried.
    #[allow(unsafe_code, reason = "OLE window registration")]
    pub fn install(
        hwnd: HWND,
        receive: impl Fn([i32; 2], Event) -> bool + 'static,
    ) -> Option<Self> {
        // SAFETY: null reserved argument. Both successful initialization
        // results are balanced on this same thread by Registration::drop.
        unsafe { OleInitialize(None) }.ok()?;
        let target: IDropTarget = Target {
            receive: Box::new(receive),
            accepts: Cell::new(false),
        }
        .into();
        // SAFETY: OLE validates the handle and takes its own COM reference.
        // A failed registration leaves the previous target alone.
        if unsafe { RegisterDragDrop(hwnd, &target) }.is_err() {
            // SAFETY: balance our successful OleInitialize without
            // revoking a registration which was never ours.
            unsafe { OleUninitialize() };
            return None;
        }
        Some(Self(hwnd))
    }
}

impl Drop for Registration {
    #[allow(unsafe_code, reason = "balance OLE registration and initialization")]
    fn drop(&mut self) {
        // SAFETY: one registration per guard. The guard cannot move to
        // another thread, and is dropped before the window.
        unsafe {
            let _ = RevokeDragDrop(self.0);
            OleUninitialize();
        }
    }
}

// SAFETY: windows-rs generates the COM vtable, reference counting and
// ABI thunks here. OLE dispatches this non-agile object only on its STA.
#[allow(unsafe_code, reason = "windows-rs generated IDropTarget ABI")]
mod abi {
    use super::*;
    #[implement(IDropTarget, Agile = false)]
    pub(super) struct Target {
        pub(super) receive: Box<dyn Fn([i32; 2], Event) -> bool>,
        pub(super) accepts: Cell<bool>,
    }
}
use abi::{Target, Target_Impl};

impl Target {
    fn deliver(&self, pt: &POINTL, event: Event) -> bool {
        (self.receive)([pt.x, pt.y], event)
    }

    /// Never agree to delete or move the original. Catch callback panics
    /// before they could cross the COM boundary.
    #[allow(unsafe_code, reason = "IDropTarget passes the effect by address")]
    fn effect(&self, effect: *mut DROPEFFECT, accept: impl FnOnce() -> bool) {
        // SAFETY: called only from IDropTarget methods. OLE supplies one
        // writable in/out value, read before dispatch and updated on return.
        unsafe {
            if !effect.is_null() {
                let copy = *effect & DROPEFFECT_COPY;
                *effect = if copy == DROPEFFECT_COPY
                    && catch_unwind(AssertUnwindSafe(accept)).unwrap_or(false)
                {
                    copy
                } else {
                    DROPEFFECT_NONE
                };
            }
        }
    }
}

#[allow(non_snake_case)]
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepts.set(false);
        self.effect(effect, || {
            let Some(data) = data.as_ref() else {
                return false;
            };
            let accepts = if let Some(paths) = data::files(data) {
                self.deliver(pt, Event::Hover(paths))
            } else {
                data::has_image_offer(data)
            };
            self.accepts.set(accepts);
            accepts
        });
        Ok(())
    }

    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, pt: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        self.effect(effect, || {
            if !self.accepts.get() {
                return false;
            }
            // The target may have no hover indicator for this format.
            // A duplicate location does not invalidate the drop.
            self.deliver(pt, Event::Move);
            true
        });
        Ok(())
    }

    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(false);
        let _ = catch_unwind(AssertUnwindSafe(|| (self.receive)([0; 2], Event::Leave)));
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let accepted = self.accepts.replace(false);
        self.DragLeave()?;
        self.effect(effect, || {
            accepted
                && data
                    .as_ref()
                    .is_some_and(|data| data::deliver(data, |event| self.deliver(pt, event)))
        });
        Ok(())
    }
}

#[test]
fn never_moves_the_source_and_rejects_a_cancelled_drop() {
    use windows::Win32::System::Ole::DROPEFFECT_MOVE;
    let target = Target {
        receive: Box::new(|_, _| true),
        accepts: Cell::new(true),
    };
    let mut both = DROPEFFECT_MOVE | DROPEFFECT_COPY;
    target.effect(&mut both, || true);
    assert_eq!(both, DROPEFFECT_COPY);
    let mut only_move = DROPEFFECT_MOVE;
    target.effect(&mut only_move, || {
        panic!("should not deliver a move-only drop")
    });
    assert_eq!(only_move, DROPEFFECT_NONE);
    target.effect(&mut both, || false);
    assert_eq!(both, DROPEFFECT_NONE);
}

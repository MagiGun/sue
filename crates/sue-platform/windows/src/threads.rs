//! Which thread Windows serves first when all cores are busy.
//!
//! `SetThreadPriority` is a plain Win32 call with no safe route in the
//! `windows` crate; each block below says why it is sound.

use windows::Win32::System::Threading::{
    GetCurrentThread, GetThreadPriority, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};

/// Puts the calling thread one step above the ordinary priority, so it
/// gets a core before the program's other threads. `false` if Windows
/// refuses.
#[allow(
    unsafe_code,
    reason = "a thread's priority is a Win32 call with no safe route (standing approval, rule 13)"
)]
pub fn serve_first() -> bool {
    // SAFETY: GetCurrentThread answers a handle that always means the
    // calling thread and needs no closing; the call takes no pointer.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) }.is_ok()
}

/// The calling thread's steps above (or below) the ordinary priority.
#[must_use]
#[allow(
    unsafe_code,
    reason = "a thread's priority is a Win32 call with no safe route (standing approval, rule 13)"
)]
pub fn priority() -> i32 {
    // SAFETY: as in `serve_first`.
    unsafe { GetThreadPriority(GetCurrentThread()) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_thread_can_go_first() {
        // A thread of its own: the test runner keeps the others.
        std::thread::spawn(|| {
            assert_eq!(super::priority(), 0);
            assert!(super::serve_first());
            assert_eq!(super::priority(), 1);
        })
        .join()
        .unwrap();
    }
}

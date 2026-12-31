//! Which of Sue's threads the system serves first: the interface's.
//!
//! On a computer with few cores the brush, the previews and the exports
//! can keep every core busy. The interface's thread then waits for its
//! turn, a whole time slice of the system each frame, and the pointer
//! and the canvas stutter although a frame takes a few milliseconds.

/// Has the interface's thread, the one that calls this, served before
/// Sue's own background work (the workers of every
/// [`sue_core::JobPool`]).
///
/// - Windows: this thread goes one step above the ordinary priority; the
///   workers keep theirs, so other programs do not hold up the brush.
/// - Linux and Android: a program may only step back, so the workers do,
///   by a few steps of niceness.
/// - Elsewhere the system knows the main thread by itself (macOS, iOS),
///   has no priority for one thread (the BSDs) or no threads (the
///   browser): nothing to do.
pub fn serve_interface_first() {
    #[cfg(target_os = "windows")]
    let _ = sue_windows::threads::serve_first();
    #[cfg(any(target_os = "linux", target_os = "android"))]
    sue_core::before_first_job(|| {
        // No process id means the calling thread, on Linux.
        let _ = rustix::process::setpriority_process(None, WORKERS_STEP_BACK);
    });
}

/// How far the workers step back there: about half the share of a
/// busy core another thread gets, so they are never starved.
#[cfg(any(target_os = "linux", target_os = "android"))]
const WORKERS_STEP_BACK: i32 = 3;

#[cfg(test)]
mod tests {
    #[test]
    fn the_interface_goes_first_and_work_still_runs() {
        super::serve_interface_first();
        let pool = sue_core::JobPool::new(2);
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let step = || rustix::process::getpriority_process(None).ok();
            let here = step();
            let there = pool.spawn("step", move |_| Ok(step())).wait().unwrap();
            assert_eq!(
                there,
                here.map(|step| (step + super::WORKERS_STEP_BACK).min(19))
            );
        }
        assert_eq!(pool.spawn("sum", |_| Ok(2 + 2)).wait(), Ok(4));
    }
}

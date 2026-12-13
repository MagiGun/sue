//! The clock: `sue_core::clock`, the one source of the time in Sue,
//! which reads the page's clock in the browser, where std's panics.

pub use sue_core::clock::{
    Instant, SystemTime, UNIX_EPOCH, since_epoch, system_elapsed, system_now,
};

use std::sync::OnceLock;
use std::time::Duration;

/// The time since Sue first asked, on the monotonic clock: a plain
/// function for code below the platform that times its work (ingest).
#[must_use]
pub fn since_start() -> Duration {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_only_moves_forward() {
        let first = since_start();
        let second = since_start();
        assert!(second >= first);
        assert!(system_now().duration_since(UNIX_EPOCH).is_ok());
    }
}

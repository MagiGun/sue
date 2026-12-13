//! The wall clock and the monotonic clock, one source for all of Sue.
//!
//! std's clock panics in the browser (wasm32-unknown-unknown has none),
//! so nothing in Sue calls `std::time::Instant::now` or
//! `std::time::SystemTime::now`: `clippy.toml` refuses them, and code
//! reads the time here instead. [`Instant`] is std's on every system but
//! the browser, where it is the page's clock (`web-time`); [`system_now`]
//! gives std's own `SystemTime` (the type files and dates use) read from
//! the page's clock there.

use std::ops::{Add, AddAssign, Sub, SubAssign};
use std::time::Duration;

pub use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(not(target_arch = "wasm32"))]
#[allow(
    clippy::disallowed_types,
    reason = "the one place that holds std's clock"
)]
type Inner = std::time::Instant;
#[cfg(target_arch = "wasm32")]
type Inner = web_time::Instant;

/// The moment type of the clock underneath [`Instant`]: std's, or the
/// page's (`web-time`) in the browser.
pub type RawInstant = Inner;

/// A moment on the monotonic clock, to time work and pace frames. The
/// same methods as `std::time::Instant`, and the browser has it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(Inner);

impl Instant {
    /// Now.
    #[must_use]
    #[allow(
        clippy::disallowed_methods,
        reason = "the one place that reads the clock"
    )]
    pub fn now() -> Self {
        Self(Inner::now())
    }

    /// How long ago this was.
    #[must_use]
    pub fn elapsed(&self) -> Duration {
        Self::now().0.saturating_duration_since(self.0)
    }

    /// How long after `earlier` this is, zero if it is not after it.
    #[must_use]
    pub fn duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_duration_since(earlier.0)
    }

    /// How long after `earlier` this is, zero if it is not after it.
    #[must_use]
    pub fn saturating_duration_since(&self, earlier: Self) -> Duration {
        self.0.saturating_duration_since(earlier.0)
    }

    /// How long after `earlier` this is, `None` if it is not after it.
    #[must_use]
    pub fn checked_duration_since(&self, earlier: Self) -> Option<Duration> {
        self.0.checked_duration_since(earlier.0)
    }

    /// The clock's own moment underneath (std's, the page's in the
    /// browser), for libraries that take it (winit's control flow).
    #[must_use]
    pub fn raw(self) -> RawInstant {
        self.0
    }

    /// `duration` later, `None` past what the clock holds.
    #[must_use]
    pub fn checked_add(&self, duration: Duration) -> Option<Self> {
        self.0.checked_add(duration).map(Self)
    }

    /// `duration` earlier, `None` before what the clock holds.
    #[must_use]
    pub fn checked_sub(&self, duration: Duration) -> Option<Self> {
        self.0.checked_sub(duration).map(Self)
    }
}

impl Add<Duration> for Instant {
    type Output = Self;
    fn add(self, duration: Duration) -> Self {
        Self(self.0 + duration)
    }
}

impl AddAssign<Duration> for Instant {
    fn add_assign(&mut self, duration: Duration) {
        self.0 += duration;
    }
}

impl Sub<Duration> for Instant {
    type Output = Self;
    fn sub(self, duration: Duration) -> Self {
        Self(self.0 - duration)
    }
}

impl SubAssign<Duration> for Instant {
    fn sub_assign(&mut self, duration: Duration) {
        self.0 -= duration;
    }
}

impl Sub for Instant {
    type Output = Duration;
    fn sub(self, earlier: Self) -> Duration {
        self.0.saturating_duration_since(earlier.0)
    }
}

/// The wall clock now, as std's `SystemTime`.
#[must_use]
#[allow(
    clippy::disallowed_methods,
    reason = "the one place that reads the clock"
)]
pub fn system_now() -> SystemTime {
    #[cfg(not(target_arch = "wasm32"))]
    {
        SystemTime::now()
    }
    #[cfg(target_arch = "wasm32")]
    {
        let since = web_time::SystemTime::now()
            .duration_since(web_time::UNIX_EPOCH)
            .unwrap_or_default();
        UNIX_EPOCH + since
    }
}

/// How long ago `then` was on the wall clock (zero for a time to come).
#[must_use]
pub fn system_elapsed(then: SystemTime) -> Duration {
    system_now().duration_since(then).unwrap_or_default()
}

/// The wall clock as a duration since 1970.
#[must_use]
pub fn since_epoch() -> Duration {
    system_now().duration_since(UNIX_EPOCH).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_monotonic_clock_moves_forward_and_adds_up() {
        let first = Instant::now();
        let later = first + Duration::from_millis(5);
        assert_eq!(later - first, Duration::from_millis(5));
        assert_eq!(first - later, Duration::ZERO);
        assert!(later > first);
        assert_eq!(
            later.checked_duration_since(first),
            Some(Duration::from_millis(5))
        );
        assert_eq!(first.checked_duration_since(later), None);
        assert!(Instant::now() >= first);
        assert!(first.elapsed() < Duration::from_secs(60));
    }

    #[test]
    fn the_wall_clock_is_after_2020() {
        assert!(since_epoch() > Duration::from_secs(1_577_836_800));
        assert!(system_elapsed(UNIX_EPOCH) > Duration::from_secs(1_577_836_800));
    }
}

//! Work that goes on a little at a time.
//!
//! In the browser there are no threads: a tile is painted on the one that
//! also answers the pen and the mouse. So what takes long is written to
//! [`rest`] now and then. On a worker that does nothing ([`at_once`]);
//! in the browser it stops there when its time is over ([`Bits`]), and
//! goes on from that very place in the next frame.

use std::cell::Cell;
use std::fmt;
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use sue_core::clock::Instant;

thread_local! {
    /// By when the work at hand is to stop, if it is to.
    static UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// A time to stop by, as long as this is there.
struct Until(Option<Instant>);

impl Until {
    fn set(until: Option<Instant>) -> Self {
        Self(UNTIL.replace(until))
    }
}

impl Drop for Until {
    fn drop(&mut self) {
        UNTIL.set(self.0);
    }
}

/// Whether the work at hand is done in bits.
pub(super) fn in_bits() -> bool {
    UNTIL.get().is_some()
}

fn is_over() -> bool {
    UNTIL.get().is_some_and(|until| Instant::now() >= until)
}

/// A place where work may stop until there is time again.
pub(super) async fn rest() {
    let mut stopped = false;
    poll_fn(|_| {
        // Once it goes on it gets somewhere, however little time it has.
        if stopped || !is_over() {
            return Poll::Ready(());
        }
        stopped = true;
        Poll::Pending
    })
    .await;
}

/// What `work` comes to, or `None` when that is not known by `until`.
pub(super) async fn within<T>(until: Option<Instant>, work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    poll_fn(|cx| match work.as_mut().poll(cx) {
        Poll::Ready(out) => Poll::Ready(Some(out)),
        Poll::Pending if until.is_some_and(|until| Instant::now() > until) => Poll::Ready(None),
        Poll::Pending => Poll::Pending,
    })
    .await
}

/// Does all of `work` here and now.
pub fn at_once<T>(work: impl Future<Output = T>) -> T {
    let _all = Until::set(None);
    let mut work = pin!(work);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = work.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

/// Work that is done in bits.
pub struct Bits<T>(Pin<Box<dyn Future<Output = T> + Send>>);

impl<T> Bits<T> {
    pub fn new(work: impl Future<Output = T> + Send + 'static) -> Self {
        Self(Box::pin(work))
    }

    /// Goes on with it `until` then, or a moment longer. `Some` when it is
    /// done: there is no more of it after that.
    pub fn go_on(&mut self, until: Instant) -> Option<T> {
        let _bit = Until::set(Some(until));
        let mut cx = Context::from_waker(Waker::noop());
        match self.0.as_mut().poll(&mut cx) {
            Poll::Ready(out) => Some(out),
            Poll::Pending => None,
        }
    }
}

impl<T> fmt::Debug for Bits<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Bits")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn count(to: u32) -> u32 {
        let mut at = 0;
        while at < to {
            at += 1;
            rest().await;
        }
        at
    }

    #[test]
    fn work_stops_when_its_time_is_over_and_goes_on_there() {
        let mut bits = Bits::new(count(5));
        let now = Instant::now();
        // One step each time, as there is no time at all.
        for _ in 0..5 {
            assert_eq!(bits.go_on(now), None);
        }
        assert_eq!(bits.go_on(now), Some(5));
        let soon = now + std::time::Duration::from_secs(60);
        assert_eq!(Bits::new(count(5)).go_on(soon), Some(5));
    }

    #[test]
    fn what_has_to_be_there_at_once_is() {
        // In the middle of other work too, which has no time left.
        let mut bits = Bits::new(async {
            let all = at_once(count(7));
            rest().await;
            all
        });
        let now = Instant::now();
        assert_eq!(bits.go_on(now), None);
        assert_eq!(bits.go_on(now), Some(7));
    }

    #[test]
    fn nobody_waits_longer_than_wanted() {
        let now = Instant::now();
        let mut bits = Bits::new(within(Some(now), count(1000)));
        std::thread::sleep(std::time::Duration::from_millis(1));
        assert_eq!(bits.go_on(now), Some(None));
        assert_eq!(at_once(within(Some(now), count(1000))), Some(1000));
        assert_eq!(at_once(within(None, count(3))), Some(3));
    }
}

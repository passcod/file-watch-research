//! A clock which only moves when told to. It replaces the debouncer's own.

pub use notify_types::debouncer_full::Instant;
use std::{cell::Cell, sync::LazyLock, time::Duration};

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

thread_local! {
    static ELAPSED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

pub fn now() -> Instant {
    *START + ELAPSED.get()
}

pub fn reset() {
    ELAPSED.set(Duration::ZERO);
}

pub fn advance(duration: Duration) {
    ELAPSED.set(ELAPSED.get() + duration);
}

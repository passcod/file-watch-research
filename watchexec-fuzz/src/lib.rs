//! The part of Watchexec that gathers events into batches, with a fake clock.

#[cfg(not(own_channel))]
pub use async_priority_channel as priority;
#[cfg(own_channel)]
pub use watchexec::priority_channel as priority;

pub mod gather {
    use super::priority;
    use std::{sync::Arc, time::Duration};
    // The original uses the system's clock. This one can be paused.
    use tokio::{
        sync::mpsc,
        time::{Instant, timeout},
    };
    use watchexec::{
        Config,
        error::{CriticalError, RuntimeError},
        filter::Filterer,
    };
    use watchexec_events::{Event, Priority};

    macro_rules! trace {
        ($($ignored:tt)*) => {};
    }

    include!(concat!(env!("OUT_DIR"), "/throttle_collect.rs"));
}

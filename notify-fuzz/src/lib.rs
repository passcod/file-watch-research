//! Fuzzing Notify against its working contract:
//!
//! > Events may be late or duplicated, but once things go quiet, following them gives the real
//! > tree, or there was a rescan notice.

pub mod args;
pub mod follow;
pub mod ops;
pub mod probe;
pub mod rng;
pub mod shape;

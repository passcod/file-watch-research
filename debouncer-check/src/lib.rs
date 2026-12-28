//! The parts of Notify which are checked, and what they are checked with.

pub mod clock;
pub mod daemon;
#[allow(dead_code, unused_imports, unexpected_cfgs, clippy::all)]
pub mod debouncer {
    include!(concat!(env!("OUT_DIR"), "/lib.rs"));
}
pub mod disk;
pub mod follower;
/// How Notify translates the flags of FSEvents.
#[allow(dead_code, clippy::all)]
pub mod fsevent {
    use notify::event::*;
    include!(concat!(env!("OUT_DIR"), "/fsevent.rs"));
}

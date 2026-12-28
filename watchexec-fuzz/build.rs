//! Takes `throttle_collect` out of Watchexec's source, so that it can run with a fake clock.
//!
//! `WATCHEXEC_SRC` is a checkout of Watchexec. It has to be close enough to the version in
//! Cargo.toml for the function to build.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo::rerun-if-env-changed=WATCHEXEC_SRC");
    let source = env::var("WATCHEXEC_SRC").expect("WATCHEXEC_SRC: a checkout of Watchexec");
    let worker = Path::new(&source).join("crates/lib/src/action/worker.rs");
    println!("cargo::rerun-if-changed={}", worker.display());
    let worker = fs::read_to_string(worker).unwrap();
    let start = worker.find("pub async fn throttle_collect(").unwrap();
    let end = start + worker[start..].find("\n}\n").unwrap() + 3;
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("throttle_collect.rs");
    fs::write(out, &worker[start..end]).unwrap();
}

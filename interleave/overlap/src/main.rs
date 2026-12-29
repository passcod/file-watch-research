//! What `interleave --watches` found for kqueue, on a real system: does adding a watch hide something from
//! another one?

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::{fs, sync::mpsc, time::Duration};

/// Whether the watch on `kept` hears of a new entry, if `other` begins to be watched right after it's made.
fn is_reported(kept: &str, new: &str, other: &str, mode: RecursiveMode) -> (bool, bool) {
    let directory = tempfile::tempdir().unwrap();
    let base = directory.path().canonicalize().unwrap();
    let join = |path: &str| {
        if path.is_empty() {
            base.clone()
        } else {
            base.join(path)
        }
    };
    fs::create_dir(base.join("a")).unwrap();
    let (events, received) = mpsc::channel::<Event>();
    let (busy, wait_busy) = mpsc::channel();
    let (start, made) = (join(kept).join("start"), join(new));
    let mut watcher = RecommendedWatcher::new(
        move |event: notify::Result<Event>| {
            let Ok(event) = event else { return };
            if event.kind.is_create() && event.paths == [start.clone()] {
                // The watcher waits here, until the other watch is asked for.
                fs::create_dir(&made).unwrap();
                busy.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(30));
            }
            let _ = events.send(event);
        },
        Config::default(),
    )
    .unwrap();
    watcher
        .watch(&join(kept), RecursiveMode::Recursive)
        .unwrap();
    fs::write(join(kept).join("start"), "").unwrap();
    wait_busy.recv().unwrap();
    watcher.watch(&join(other), mode).unwrap();
    let hears_of = |path: std::path::PathBuf| {
        std::iter::from_fn(|| received.recv_timeout(Duration::from_millis(700)).ok())
            .any(|event| event.paths.contains(&path))
    };
    let created = hears_of(join(new));
    watcher.unwatch(&join(other)).unwrap();
    let file = join(new).join("file");
    fs::write(&file, "").unwrap();
    (created, hears_of(file))
}

fn main() {
    println!("{:?}", RecommendedWatcher::kind());
    for (kept, new, other, mode) in [
        ("a", "a/new", "", RecursiveMode::Recursive),
        ("", "new", "new", RecursiveMode::Recursive),
        ("", "new", "new", RecursiveMode::NonRecursive),
    ] {
        let tries = 20;
        let all: Vec<_> = (0..tries)
            .map(|_| is_reported(kept, new, other, mode))
            .collect();
        println!(
            "watching {kept:?}, {new:?} is made, then {other:?} is watched ({mode:?}): reported {} of {tries}, \
             and a file in it after the unwatch {} of {tries}",
            all.iter().filter(|each| each.0).count(),
            all.iter().filter(|each| each.1).count(),
        );
    }
}

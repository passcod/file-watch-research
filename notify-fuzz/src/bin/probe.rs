//! Prints what this platform reports for a few operations, to compare with `shape.rs`.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use notify_fuzz::{
    follow::{Follower, describe, difference, list},
    probe::cases,
};
use std::{
    fs,
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};

fn main() {
    let cases = cases();
    let base = std::env::temp_dir().join(format!("notify-probe-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(base).unwrap();
    for (index, (name, before, then)) in cases.iter().enumerate() {
        for gap in [0, 300] {
            if gap > 0 && then.len() == 1 {
                continue;
            }
            let root = base.join(format!("{index}-{gap}"));
            fs::create_dir(&root).unwrap();
            for op in before {
                op.apply(&root).unwrap();
            }
            // FSEvents can report changes from shortly before the watch.
            sleep(Duration::from_millis(500));

            let received = Arc::new(Mutex::new((Follower::new(&root), Vec::<Event>::new())));
            let handler = received.clone();
            let mut watcher = RecommendedWatcher::new(
                move |result: notify::Result<Event>| {
                    let event = result.unwrap();
                    if !matches!(event.kind, EventKind::Access(_)) {
                        let mut received = handler.lock().unwrap();
                        received.0.follow(&event);
                        received.1.push(event);
                    }
                },
                notify::Config::default(),
            )
            .unwrap();
            watcher.watch(&root, RecursiveMode::Recursive).unwrap();
            for op in then {
                op.apply(&root).unwrap();
                sleep(Duration::from_millis(gap));
            }
            sleep(Duration::from_millis(500));

            println!("\n{name}, {gap} ms apart");
            let received = received.lock().unwrap();
            for event in &received.1 {
                println!("    {}", describe(&root, event));
            }
            let disk = list(&root);
            if received.0.tree != disk {
                println!("  WRONG: {}", difference(&root, &received.0.tree, &disk));
            }
        }
    }
    let _ = fs::remove_dir_all(&base);
}

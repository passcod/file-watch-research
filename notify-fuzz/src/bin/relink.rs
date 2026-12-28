//! Removes a file and puts the same file back at the same path, through a hard link.
//!
//! On macOS, notifications seem to be merged by file as well as path. If so, this is a case where
//! a removal and a later creation become one, and Notify reports the removal last.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use notify_fuzz::follow::{Follower, describe, difference, list};
use std::{
    fs,
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};

fn main() {
    let base = std::env::temp_dir().join(format!("notify-relink-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(base).unwrap();
    for (index, gap) in [0, 300].into_iter().enumerate() {
        let root = base.join(index.to_string());
        fs::create_dir(&root).unwrap();
        // The other name of the file is outside, so that only one path is reported.
        let other = base.join(format!("other-{index}"));
        fs::write(&other, b"content").unwrap();
        fs::hard_link(&other, root.join("a")).unwrap();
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
        fs::remove_file(root.join("a")).unwrap();
        sleep(Duration::from_millis(gap));
        fs::hard_link(&other, root.join("a")).unwrap();
        sleep(Duration::from_millis(1000));

        println!("\nunlink a file and link it again, {gap} ms apart");
        let received = received.lock().unwrap();
        for event in &received.1 {
            println!("    {}", describe(&root, event));
        }
        let disk = list(&root);
        if received.0.tree == disk {
            println!("  right");
        } else {
            println!("  WRONG: {}", difference(&root, &received.0.tree, &disk));
        }
    }
    let _ = fs::remove_dir_all(&base);
}

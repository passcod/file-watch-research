//! Prints what this platform reports for a few operations, to compare with `shape.rs`.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use notify_fuzz::{
    follow::{Follower, describe, difference, list},
    ops::Op,
};
use std::{
    fs,
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};

fn main() {
    let mkdir = |path: &str| Op::Mkdir(path.into());
    let write = |path: &str| Op::Write(path.into());
    let remove = |path: &str| Op::Remove(path.into());
    let rename = |from: &str, to: &str| Op::Rename(from.into(), to.into());
    let file = [write("a")];
    let files = [write("a"), write("b")];
    let directory = [mkdir("d"), write("d/f")];
    let cases: &[(&str, &[Op], &[Op])] = &[
        ("create a file", &[], &[write("a")]),
        (
            "create a directory and a file in it",
            &[],
            &[mkdir("d"), write("d/f")],
        ),
        ("write to a file", &file, &[write("a")]),
        (
            "delete a file and create it again",
            &file,
            &[remove("a"), write("a")],
        ),
        (
            "create, delete, and create",
            &[],
            &[write("a"), remove("a"), write("a")],
        ),
        ("create and delete", &[], &[write("a"), remove("a")]),
        (
            "replace a file by a directory",
            &file,
            &[remove("a"), mkdir("a")],
        ),
        ("rename a file", &file, &[rename("a", "b")]),
        ("rename over a file", &files, &[rename("a", "b")]),
        (
            "rename over a file, then rename it",
            &files,
            &[rename("a", "b"), rename("b", "c")],
        ),
        (
            "rename a file there and back",
            &file,
            &[rename("a", "b"), rename("b", "a")],
        ),
        ("rename a directory", &directory, &[rename("d", "e")]),
        ("delete a directory", &directory, &[remove("d")]),
        (
            "create a directory and rename it",
            &[],
            &[mkdir("d"), write("d/f"), rename("d", "e")],
        ),
    ];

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
            for op in *before {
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
            for op in *then {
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

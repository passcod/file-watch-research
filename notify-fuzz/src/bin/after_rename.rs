//! Which path does a file get if it's created just after its directory is renamed?

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::{fs, sync::mpsc, thread::sleep, time::Duration};

fn main() {
    let base = std::env::temp_dir().join(format!("notify-after-rename-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(base).unwrap();
    for gap in [0, 1000, 20_000] {
        let (mut new, mut old, mut neither) = (0, 0, 0);
        for run in 0..100 {
            let root = base.join(format!("{gap}-{run}"));
            fs::create_dir_all(root.join("old")).unwrap();
            let (sender, events) = mpsc::channel();
            let mut watcher = RecommendedWatcher::new(sender, notify::Config::default()).unwrap();
            watcher.watch(&root, RecursiveMode::Recursive).unwrap();

            fs::rename(root.join("old"), root.join("new")).unwrap();
            if gap > 0 {
                sleep(Duration::from_micros(gap));
            }
            fs::write(root.join("new/file"), b"content").unwrap();
            sleep(Duration::from_millis(100));

            let paths: Vec<_> = events
                .try_iter()
                .flatten()
                .filter(|event| event.kind.is_create())
                .flat_map(|event| event.paths)
                .collect();
            if paths.contains(&root.join("old/file")) {
                old += 1;
            } else if paths.contains(&root.join("new/file")) {
                new += 1;
            } else {
                neither += 1;
            }
        }
        println!("{gap} us later: new path {new}, old path {old}, neither {neither}");
    }
    let _ = fs::remove_dir_all(&base);
}

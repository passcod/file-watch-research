//! What `LinuxWatcher` chooses for each directory, and whether that works: fanotify-choice DIRECTORY...
use notify::*;
use std::{fs, path::Path, sync::mpsc, time::Duration};

fn main() {
    let read = |path| fs::read_to_string(path).unwrap_or_default();
    let status = read("/proc/self/status");
    let field = |name| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or("")
            .trim()
    };
    let user = field("Uid:").split_whitespace().next().unwrap().to_owned();
    println!(
        "kernel {}, user {user}",
        read("/proc/sys/kernel/osrelease").trim()
    );
    for directory in std::env::args().skip(1) {
        let root = Path::new(&directory).join(format!("choice-{}", std::process::id()));
        // A directory with a mount in it is watched itself.
        let root = if Path::new(&directory).join("mounted").exists() {
            directory.clone().into()
        } else {
            root
        };
        if let Err(error) = fs::create_dir_all(root.join("a/b")) {
            println!("{directory}: {error}");
            continue;
        }
        let (tx, rx) = mpsc::channel();
        let mut watcher =
            LinuxWatcher::new(tx, Config::default().with_event_kinds(EventKindMask::CORE)).unwrap();
        if let Err(error) = watcher.watch(&root, RecursiveMode::Recursive) {
            println!("{directory}: {error}");
            continue;
        }
        let wait = |path: &Path| loop {
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Ok(event)) if event.paths.iter().any(|found| found == path) => return true,
                Ok(Err(error)) => println!("  {error}"),
                Ok(_) => {}
                Err(_) => return false,
            }
        };
        let mut missing = vec![];
        let mut check = |what: &'static str, path: &str| {
            if !wait(&root.join(path)) {
                missing.push(what);
            }
        };
        fs::write(root.join("a/b/old"), "x").unwrap();
        check("a file in a directory that was there", "a/b/old");
        fs::create_dir(root.join("a/new")).unwrap();
        check("a new directory", "a/new");
        fs::write(root.join("a/new/file"), "x").unwrap();
        check("a file in it", "a/new/file");
        fs::rename(root.join("a"), root.join("c")).unwrap();
        check("a rename", "c");
        fs::write(root.join("c/new/file"), "y").unwrap();
        check("a file after the rename", "c/new/file");
        fs::remove_dir_all(root.join("c")).unwrap();
        check("a removal", "c");
        if root.join("mounted").exists() && fs::write(root.join("mounted/file"), "x").is_ok() {
            check("a file in what is mounted inside", "mounted/file");
        }
        let choice = watcher.choices()[0].1;
        println!(
            "{directory}: {choice:?}, {}",
            if missing.is_empty() {
                "works".into()
            } else {
                format!("MISSING {missing:?}")
            }
        );
        if !root.join("mounted").exists() {
            let _ = fs::remove_dir_all(&root);
        }
    }
}

//! Checks what `Watcher::sync` promises: when it returns, the changes from before it have been
//! reported. Prints how often one wasn't, and how late it came.
//!
//! sync-check [ROUNDS] [BUSY THREADS]

use std::{
    collections::HashSet,
    fs, hint,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use notify::{Config, Event, PollWatcher, RecommendedWatcher, RecursiveMode, Watcher};

/// Makes a change in a directory, after preparing for it. Returns the paths which must be reported.
type Change = (&'static str, fn(&Path), fn(&Path) -> Vec<PathBuf>);

const CHANGES: &[Change] = &[
    (
        "create",
        |_| (),
        |dir| {
            fs::write(dir.join("file"), "x").unwrap();
            vec![dir.join("file")]
        },
    ),
    (
        "modify",
        |dir| fs::write(dir.join("file"), "x").unwrap(),
        |dir| {
            fs::write(dir.join("file"), "longer").unwrap();
            vec![dir.join("file")]
        },
    ),
    (
        "remove",
        |dir| fs::write(dir.join("file"), "x").unwrap(),
        |dir| {
            fs::remove_file(dir.join("file")).unwrap();
            vec![dir.join("file")]
        },
    ),
    (
        "rename",
        |dir| fs::write(dir.join("file"), "x").unwrap(),
        |dir| {
            fs::rename(dir.join("file"), dir.join("other")).unwrap();
            vec![dir.join("file"), dir.join("other")]
        },
    ),
    (
        "new folder",
        |_| (),
        |dir| {
            fs::create_dir_all(dir.join("a/b/c")).unwrap();
            fs::write(dir.join("a/file"), "x").unwrap();
            fs::write(dir.join("a/b/c/file"), "x").unwrap();
            vec![dir.join("a"), dir.join("a/file"), dir.join("a/b/c/file")]
        },
    ),
    (
        "300 files",
        |_| (),
        |dir| {
            let paths: Vec<_> = (0..300).map(|n| dir.join(format!("file{n}"))).collect();
            for path in &paths {
                fs::write(path, "x").unwrap();
            }
            paths
        },
    ),
];

/// Takes paths off the list as they are reported, until a time.
fn hear(events: &Receiver<notify::Result<Event>>, missing: &mut HashSet<PathBuf>, until: Instant) {
    while !missing.is_empty() {
        let event = match until.checked_duration_since(Instant::now()) {
            Some(left) => events.recv_timeout(left).ok(),
            None => events.try_recv().ok(),
        };
        match event {
            Some(Ok(event)) => event.paths.iter().for_each(|path| {
                missing.remove(path);
            }),
            Some(Err(error)) => println!("error: {error}"),
            None => return,
        }
    }
}

fn check<W: Watcher>(name: &str, config: Config, rounds: usize, sync: bool) {
    println!(
        "{name}{}:",
        if sync { "" } else { ", without calling sync" }
    );
    for (change, prepare, make) in CHANGES {
        let (mut early, mut late, mut lost) = (0, vec![], 0);
        let mut took = vec![];
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let (sender, events) = channel();
        let mut watcher = W::new(sender, config.clone()).unwrap();
        watcher.watch(&root, RecursiveMode::Recursive).unwrap();
        for round in 0..rounds {
            let dir = root.join(round.to_string());
            fs::create_dir(&dir).unwrap();
            prepare(&dir);
            // What came before mustn't count, nor be merged with the change.
            thread::sleep(Duration::from_millis(if round < 3 { 300 } else { 40 }));
            watcher.sync().unwrap();
            while events.try_recv().is_ok() {}

            let mut missing: HashSet<_> = make(&dir).into_iter().collect();
            let start = Instant::now();
            if sync {
                watcher.sync().unwrap();
            }
            took.push(start.elapsed());
            let synced = Instant::now();
            hear(&events, &mut missing, synced);
            if missing.is_empty() {
                early += 1;
                continue;
            }
            hear(&events, &mut missing, synced + Duration::from_secs(3));
            if missing.is_empty() {
                late.push(synced.elapsed());
            } else {
                lost += 1;
            }
        }
        took.sort();
        late.sort();
        println!(
            "  {change:<11} in time {early:>4}, late {:>4}{}, never {lost}; sync took {:.1?}, at most {:.1?}",
            late.len(),
            late.last().map_or(String::new(), |most| format!(
                " (by {:.1?}, at most {most:.1?})",
                late[late.len() / 2]
            )),
            took[took.len() / 2],
            took[took.len() - 1],
        );
    }
}

fn main() {
    let mut args = std::env::args().skip(1).map(|arg| arg.parse().unwrap());
    let rounds = args.next().unwrap_or(200);
    let busy = args.next().unwrap_or(0);
    let stop = AtomicBool::new(false);
    println!("{rounds} rounds, {busy} busy threads");
    thread::scope(|scope| {
        for _ in 0..busy {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    hint::spin_loop();
                }
            });
        }
        let name = format!("{:?}", RecommendedWatcher::kind());
        check::<RecommendedWatcher>(&name, Config::default(), rounds, false);
        check::<RecommendedWatcher>(&name, Config::default(), rounds, true);
        let config = Config::default().with_manual_polling();
        check::<PollWatcher>("PollWatcher", config, rounds.min(20), true);
        stop.store(true, Ordering::Relaxed);
    });
}

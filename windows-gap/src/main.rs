//! Loses events on purpose, and checks what Notify says afterwards.
//!
//!     windows-gap random DIRECTORY RUNS    does a program that only looks where it's told get everything right?
//!     windows-gap cost DIRECTORY           how long that takes, next to reading everything again
use notify::*;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering::SeqCst},
        mpsc,
    },
    time::{Duration, Instant},
};

/// None for a directory, or what is in the file.
type Tree = BTreeMap<PathBuf, Option<Vec<u8>>>;

fn look(path: &Path) -> Option<Option<Vec<u8>>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if metadata.is_dir() {
        Some(None)
    } else {
        fs::read(path).ok().map(Some)
    }
}

fn add(tree: &mut Tree, path: &Path) {
    let Some(content) = look(path) else { return };
    let is_dir = content.is_none();
    tree.insert(path.to_owned(), content);
    if is_dir {
        for entry in fs::read_dir(path).into_iter().flatten().flatten() {
            add(tree, &entry.path());
        }
    }
}

fn remove(tree: &mut Tree, path: &Path) {
    tree.retain(|known, _| !known.starts_with(path));
}

#[derive(Default)]
struct Counts {
    full: usize,
    directed: usize,
    directories: usize,
    files: usize,
}

fn follow(root: &Path, tree: &mut Tree, event: &Event, counts: &mut Counts) {
    if event.need_rescan() {
        if event.paths.is_empty() {
            counts.full += 1;
            tree.clear();
            add(tree, root);
            return;
        }
        counts.directed += 1;
        counts.directories += event.paths.len();
        for directory in &event.paths {
            let here: Vec<_> = fs::read_dir(directory)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .collect();
            let gone: Vec<_> = tree
                .keys()
                .filter(|known| known.parent() == Some(directory) && !here.contains(known))
                .cloned()
                .collect();
            for path in gone {
                remove(tree, &path);
            }
            for path in here {
                match look(&path) {
                    // Known, and not named itself, so it's the same one.
                    Some(None) if tree.get(&path) == Some(&None) => {}
                    _ => {
                        remove(tree, &path);
                        add(tree, &path);
                    }
                }
            }
        }
        return;
    }
    let Some(path) = event.paths.first() else {
        return;
    };
    match event.kind {
        EventKind::Create(_)
        | EventKind::Modify(event::ModifyKind::Name(event::RenameMode::To)) => {
            remove(tree, path);
            add(tree, path);
        }
        EventKind::Remove(_)
        | EventKind::Modify(event::ModifyKind::Name(event::RenameMode::From)) => remove(tree, path),
        // Only what changed: a directory isn't read for this.
        EventKind::Modify(_) => {
            counts.files += 1;
            match look(path) {
                Some(None) => {
                    tree.entry(path.clone()).or_insert(None);
                }
                Some(content) => {
                    tree.insert(path.clone(), content);
                }
                None => {}
            }
        }
        _ => {}
    }
}

struct Random(u64);
impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
}

fn name(random: &mut Random) -> String {
    // Long, so that it doesn't take many to fill the queue.
    format!(
        "{}{}",
        ["a", "b", "c", "d"][random.below(4)],
        "-long".repeat(12)
    )
}

fn operate(root: &Path, outside: &Path, random: &mut Random, index: usize) {
    let place = |random: &mut Random| {
        let mut path = root.to_owned();
        for _ in 0..random.below(3) {
            path.push(name(random));
        }
        path.push(name(random));
        path
    };
    let path = place(random);
    let _ = match random.below(10) {
        0 | 1 => fs::create_dir(&path),
        2..=5 => fs::write(&path, format!("{index}")),
        6 => fs::rename(&path, place(random)),
        7 => {
            if path.is_dir() {
                fs::remove_dir_all(&path)
            } else {
                fs::remove_file(&path)
            }
        }
        8 => fs::rename(&path, outside.join(name(random))),
        _ => fs::rename(outside.join(name(random)), &path),
    };
}

fn random(base: &Path, runs: usize) {
    let mut wrong = 0;
    let (mut lost, mut directed, mut shown) = (0, 0, 0);
    let mut average = (0, 0);
    for run in 0..runs {
        let mut random = Random(run as u64 * 7919 + 1);
        let (root, outside) = (
            base.join(format!("{run}")),
            base.join(format!("{run}-outside")),
        );
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        for index in 0..40 {
            operate(&root, &outside, &mut random, index);
        }
        std::thread::sleep(Duration::from_millis(20));
        let slow = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();
        let wait = slow.clone();
        let mut watcher = RecommendedWatcher::new(
            move |event| {
                // Now and then the program is busy, and Windows can only keep 64 KB.
                let ms = wait.swap(0, SeqCst);
                std::thread::sleep(Duration::from_millis(ms));
                let _ = tx.send(event);
            },
            Config::default().with_event_kinds(EventKindMask::CORE),
        )
        .unwrap();
        watcher.watch(&root, RecursiveMode::Recursive).unwrap();
        let mut tree = Tree::new();
        add(&mut tree, &root);
        let mut index = 100;
        for _ in 0..3 {
            for _ in 0..random.below(30) {
                operate(&root, &outside, &mut random, index);
                index += 1;
            }
            slow.store(1000, SeqCst);
            for _ in 0..500 + random.below(1500) {
                operate(&root, &outside, &mut random, index);
                index += 1;
            }
        }
        slow.store(0, SeqCst);
        std::thread::sleep(Duration::from_millis(1100));
        // Until nothing comes any more.
        let mut counts = Counts::default();
        let mut log = vec![];
        while let Ok(event) = rx.recv_timeout(Duration::from_millis(400)) {
            match event {
                Ok(event) => {
                    if log.len() < 100_000 {
                        log.push(format!(
                            "{:?} rescan {} {}",
                            event.kind,
                            event.need_rescan(),
                            event.paths.len()
                        ));
                    }
                    follow(&root, &mut tree, &event, &mut counts);
                }
                Err(error) => println!("run {run}: {error}"),
            }
        }
        let mut disk = Tree::new();
        add(&mut disk, &root);
        lost += counts.full + counts.directed;
        directed += counts.directed;
        average.0 += counts.directories;
        average.1 += counts.files;
        if tree != disk {
            wrong += 1;
            if shown < 3 {
                shown += 1;
                println!(
                    "run {run}: {} full, {} directed",
                    counts.full, counts.directed
                );
                let short = |path: &Path| {
                    path.strip_prefix(&root)
                        .unwrap()
                        .display()
                        .to_string()
                        .replace("-long", "")
                };
                for (path, content) in &disk {
                    if tree.get(path) != Some(content) {
                        println!(
                            "  on the disk {} {:?}, known {:?}",
                            short(path),
                            content.as_ref().map(|c| String::from_utf8_lossy(c)),
                            tree.get(path)
                                .map(|c| c.as_ref().map(|c| String::from_utf8_lossy(c)))
                        );
                    }
                }
                for path in tree.keys() {
                    if !disk.contains_key(path) {
                        println!("  gone from the disk {}", short(path));
                    }
                }
            }
        }
        drop(watcher);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }
    println!(
        "{runs} runs, {wrong} wrong. Events were lost {lost} times, and {directed} times the notice said where to look ({} directories, {} file events in all)",
        average.0, average.1
    );
}

fn cost(base: &Path) {
    let root = base.join("tree");
    if !root.exists() {
        for group in 0..20 {
            for dir in 0..500 {
                let path = root.join(format!("g{group}/directory{dir}"));
                fs::create_dir_all(&path).unwrap();
                for file in 0..8 {
                    fs::write(path.join(format!("file{file}.txt")), b"text").unwrap();
                }
            }
        }
    }
    let time = Instant::now();
    let mut found = 0;
    let mut pending = vec![root.clone()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).unwrap().flatten() {
            found += 1;
            let _ = entry.metadata();
            if entry.file_type().unwrap().is_dir() {
                pending.push(entry.path());
            }
        }
    }
    println!(
        "reading all {found} entries again: {:.0} ms",
        time.elapsed().as_secs_f64() * 1e3
    );
    for (files, dirs) in [(2_000, 10), (20_000, 100), (45_000, 100)] {
        let (tx, rx) = mpsc::channel();
        let first = Arc::new(AtomicUsize::new(0));
        let is_first = first.clone();
        let started = Arc::new(Mutex::new(None::<Instant>));
        let begun = started.clone();
        let mut watcher = RecommendedWatcher::new(
            move |event: notify::Result<Event>| {
                // Busy until all of it is over.
                if is_first.fetch_add(1, SeqCst) == 0 {
                    while begun.lock().unwrap().is_none() {
                        std::thread::sleep(Duration::from_millis(1));
                    }
                }
                let _ = tx.send((Instant::now(), event));
            },
            Config::default().with_event_kinds(EventKindMask::CORE),
        )
        .unwrap();
        watcher.watch(&root, RecursiveMode::Recursive).unwrap();
        for file in 0..files {
            fs::write(
                root.join(format!(
                    "g{}/directory{}/new-file-{file}.txt",
                    file % 5,
                    file % dirs
                )),
                b"x",
            )
            .unwrap();
        }
        *started.lock().unwrap() = Some(Instant::now());
        let start = started.lock().unwrap().unwrap();
        let (mut events, mut notice, mut last, mut named) = (0, None, start, 0);
        while let Ok((when, event)) = rx.recv_timeout(Duration::from_millis(1500)) {
            events += 1;
            last = when;
            if let Ok(event) = event
                && event.need_rescan()
            {
                notice = Some(when);
                named = event.paths.len();
            }
        }
        println!(
            "{files} new files in {dirs} directories: notice after {:?} ms names {named} directories, last of {events} events after {:.0} ms",
            notice.map(|when| (when - start).as_millis()),
            (last - start).as_secs_f64() * 1e3
        );
        drop(watcher);
        for file in 0..files {
            let _ = fs::remove_file(root.join(format!(
                "g{}/directory{}/new-file-{file}.txt",
                file % 5,
                file % dirs
            )));
        }
    }
    // Every read asks for the position, so this is what it costs when nothing is lost.
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    let mut watcher = RecommendedWatcher::new(
        move |_| {
            counter.fetch_add(1, SeqCst);
        },
        Config::default(),
    )
    .unwrap();
    watcher.watch(&root, RecursiveMode::Recursive).unwrap();
    let file = root.join("g0/directory0/one");
    let mut waits: Vec<_> = (0..500)
        .map(|_| {
            std::thread::sleep(Duration::from_millis(2));
            let n = count.load(SeqCst);
            let time = Instant::now();
            fs::write(&file, b"x").unwrap();
            while count.load(SeqCst) == n && time.elapsed().as_secs() < 5 {}
            time.elapsed()
        })
        .collect();
    waits.sort();
    println!("one change is reported in {:?}", waits[250]);
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let base = Path::new(&args[2]);
    fs::create_dir_all(base).unwrap();
    let base = &std::path::absolute(base).unwrap();
    match args[1].as_str() {
        "random" => random(base, args[3].parse().unwrap()),
        _ => cost(base),
    }
}

//! What polling costs and what it gets wrong. Usage: poll-lab cost DIR [DIRS FILES] | wrong DIR | check DIR [RACY_MS] | outage DIR CUT RESTORE

mod scan;

use notify::{Config, Event, PollWatcher, RecursiveMode, Watcher};
use scan::{Names, Tree};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

fn cpu() -> Duration {
    let mut usage = std::mem::MaybeUninit::<libc::rusage>::uninit();
    let usage = unsafe {
        libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr());
        usage.assume_init()
    };
    let time = |t: libc::timeval| Duration::new(t.tv_sec as u64, t.tv_usec as u32 * 1000);
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// The best of some runs.
fn measure(name: &str, mut run: impl FnMut() -> String) {
    let (mut best, mut best_cpu, mut note) = (Duration::MAX, Duration::MAX, String::new());
    for _ in 0..5 {
        let (start, start_cpu) = (Instant::now(), cpu());
        note = run();
        best = best.min(start.elapsed());
        best_cpu = best_cpu.min(cpu() - start_cpu);
    }
    println!("{name:<44} {:>9.1} ms {:>9.1} ms CPU  {note}", best.as_secs_f64() * 1e3, best_cpu.as_secs_f64() * 1e3);
}

fn poller(root: &Path) -> (PollWatcher, mpsc::Receiver<notify::Result<Event>>) {
    let (tx, rx) = mpsc::channel();
    let mut watcher = PollWatcher::new(tx, Config::default().with_manual_polling()).unwrap();
    watcher.watch(root, RecursiveMode::Recursive).unwrap();
    (watcher, rx)
}

fn cost(root: &Path, dirs: usize, files: usize) {
    if !root.exists() {
        for dir in 0..dirs {
            let dir = root.join(format!("group{}", dir / 50)).join(format!("some-directory-{dir}"));
            fs::create_dir_all(&dir).unwrap();
            for file in 0..files {
                fs::write(dir.join(format!("source_file_{file}.rs")), "x").unwrap();
            }
        }
    }
    // So that no directory is too young to be skipped.
    std::thread::sleep(Duration::from_millis(2500));
    println!("{dirs} directories with {files} files each:");
    let (watcher, _rx) = poller(root);
    measure("Notify's PollWatcher", || {
        watcher.poll_blocking().unwrap();
        String::new()
    });
    drop(watcher);
    let mut tree = Tree::new(root);
    for threads in [1, 4, 16] {
        measure(&format!("read each directory, {threads} threads"), || format!("{:?}", tree.scan(Names::Read, threads)));
    }
    for threads in [1, 4, 16, 64] {
        measure(&format!("skip unchanged directories, {threads} threads"), || format!("{:?}", tree.scan(Names::Skip, threads)));
    }
    let hot = tree.dirs.len() / 50;
    measure(&format!("the {hot} directories that changed last"), || {
        let mut total = Default::default();
        scan::scan_all(&mut tree.dirs[..hot], Names::Skip, 1, &mut total);
        format!("{total:?}")
    });
}

/// Runs `act` between two scans, and returns the events for it.
fn events(root: &Path, act: impl FnOnce()) -> Vec<String> {
    let (watcher, rx) = poller(root);
    watcher.poll_blocking().unwrap();
    rx.try_iter().for_each(drop);
    act();
    watcher.poll_blocking().unwrap();
    rx.try_iter()
        .map(|event| match event {
            Ok(event) => {
                let paths: Vec<_> = event.paths.iter().map(|path| path.strip_prefix(root).unwrap().display().to_string()).collect();
                format!("{:?} {}", event.kind, paths.join(" "))
            }
            Err(error) => format!("error {:?}", error.kind),
        })
        .collect()
}

fn wrong(base: &Path) {
    let fresh = |name: &str| -> PathBuf {
        let root = base.join(name);
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root.canonicalize().unwrap()
    };
    let old = SystemTime::now() - Duration::from_secs(5000);
    let write_old = |path: &Path, text: &str| {
        fs::write(path, text).unwrap();
        fs::File::options().write(true).open(path).unwrap().set_modified(old).unwrap();
    };
    let show = |name: &str, events: Vec<String>| println!("{name}:\n    {}", if events.is_empty() { "NOTHING".into() } else { events.join("\n    ") });

    let root = fresh("same");
    write_old(&root.join("a"), "one");
    show("written with the same size, and its time put back", events(&root, || write_old(&root.join("a"), "two")));

    let root = fresh("replace");
    write_old(&root.join("a"), "one");
    write_old(&root.join("b"), "two");
    show("another file of the same size and time renamed over `a`", events(&root, || fs::rename(root.join("b"), root.join("a")).unwrap()));

    let root = fresh("chmod");
    fs::write(root.join("a"), "one").unwrap();
    show("chmod", events(&root, || fs::set_permissions(root.join("a"), fs::Permissions::from_mode(0o600)).unwrap()));

    let root = fresh("kind");
    fs::write(root.join("a"), "one").unwrap();
    show("a file replaced by a directory", events(&root, || {
        fs::remove_file(root.join("a")).unwrap();
        fs::create_dir(root.join("a")).unwrap();
        fs::write(root.join("a/b"), "").unwrap();
    }));

    let root = fresh("dirs");
    fs::create_dir(root.join("a")).unwrap();
    show("a directory removed and made again, empty both times", events(&root, || {
        fs::remove_dir(root.join("a")).unwrap();
        fs::create_dir(root.join("a")).unwrap();
    }));

    if unsafe { libc::geteuid() } != 0 {
        let root = fresh("unreadable");
        fs::create_dir(root.join("a")).unwrap();
        for index in 0..3 {
            fs::write(root.join(format!("a/{index}")), "").unwrap();
        }
        let set = |mode| fs::set_permissions(root.join("a"), fs::Permissions::from_mode(mode)).unwrap();
        show("a directory that can't be read for a moment, its files are still there", events(&root, || set(0)));
        set(0o700);
    }

    // Writes that fall into the same tick as the one before the scan.
    let root = fresh("racy");
    let file = root.join("a");
    fs::write(&file, "0").unwrap();
    let (watcher, rx) = poller(&root);
    let mut missed = 0;
    let mut same = 0;
    for round in 0..2000 {
        fs::write(&file, ((round * 2) % 10).to_string()).unwrap();
        watcher.poll_blocking().unwrap();
        let before = file.metadata().unwrap();
        rx.try_iter().for_each(drop);
        fs::write(&file, ((round * 2 + 1) % 10).to_string()).unwrap();
        let after = file.metadata().unwrap();
        same += usize::from((before.mtime(), before.mtime_nsec()) == (after.mtime(), after.mtime_nsec()));
        watcher.poll_blocking().unwrap();
        missed += usize::from(rx.try_iter().count() == 0);
    }
    println!("a write of the same size right after a scan: {missed} of 2000 never reported, {same} have the same time as before");

    // Files that move while the scan runs.
    let root = fresh("moving");
    for dir in 0..200 {
        fs::create_dir(root.join(format!("d{dir}"))).unwrap();
        for file in 0..20 {
            fs::write(root.join(format!("d{dir}/f{file}")), "").unwrap();
        }
    }
    fs::write(root.join("d0/moving"), "").unwrap();
    let (watcher, rx) = poller(&root);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let (mut lost, mut scans) = (0, 0);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut at = 0;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let to = (at * 7 + 13) % 200;
                if to != at {
                    fs::rename(root.join(format!("d{at}/moving")), root.join(format!("d{to}/moving"))).unwrap();
                }
                at = to;
                std::thread::sleep(Duration::from_micros(500));
            }
        });
        for _ in 0..500 {
            watcher.poll_blocking().unwrap();
            scans += 1;
            let mut change = 0;
            for event in rx.try_iter().flatten() {
                if event.paths.iter().any(|path| path.ends_with("moving")) {
                    change += i32::from(event.kind.is_create()) - i32::from(event.kind.is_remove());
                }
            }
            lost += usize::from(change != 0);
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    println!("one file moving about while {scans} scans run: seen in no place or in two after {lost} of them");
}

/// Compares a tree that skips directories with one from scratch, after random changes.
///
/// Every other round waits, so that some directories are old enough to be skipped.
fn check(base: &Path, racy: usize) {
    scan::RACY.store(racy as u64, std::sync::atomic::Ordering::Relaxed);
    let _ = fs::remove_dir_all(base);
    fs::create_dir_all(base).unwrap();
    let root = base.canonicalize().unwrap();
    let mut seed = 1u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 20) as usize % below
    };
    let mut tree = Tree::new(&root);
    let (mut wrong, mut read, mut all, rounds) = (0, 0, 0, 3000);
    let list = |tree: &Tree| {
        let mut all: Vec<_> = tree.dirs.iter().flat_map(|dir| dir.entries.iter().map(|(name, stamp)| (scan::child(&dir.path, name), *stamp))).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    };
    for round in 0..rounds {
        if round % 2 == 0 {
            std::thread::sleep(Duration::from_millis(racy as u64 + random(10) as u64));
        }
        for _ in 0..random(4) {
            let mut path = |deep: usize| (0..=random(deep)).fold(root.clone(), |path, _| path.join(random(4).to_string()));
            let (a, b) = (path(3), path(3));
            let _ = match random(5) {
                0 => fs::create_dir(&a),
                1 | 2 => fs::write(&a, random(10).to_string()),
                3 => fs::rename(&a, &b),
                _ => fs::remove_file(&a).or_else(|_| fs::remove_dir_all(&a)),
            };
        }
        let counts = tree.scan(Names::Skip, 1);
        read += counts.reads;
        all += tree.dirs.len();
        if list(&tree) != list(&Tree::new(&root)) {
            wrong += 1;
            if wrong == 1 {
                println!("first wrong in round {round}");
            }
            tree = Tree::new(&root);
        }
    }
    println!("skipping unchanged directories, unless changed in the {racy} ms before: {wrong} of {rounds} scans wrong, {read} of {all} directories read");
}

/// Scans before, during, and after an outage. `cut` and `restore` are shell commands.
fn outage(base: &Path, cut: &str, restore: &str) {
    let root = base.join("outage");
    for file in 0..200 {
        let dir = root.join(format!("d{}", file % 10));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("f{file}")), "").unwrap();
    }
    let root = root.canonicalize().unwrap();
    let (watcher, rx) = poller(&root);
    let scan = |name: &str| {
        let start = Instant::now();
        watcher.poll_blocking().unwrap();
        let mut counts = std::collections::BTreeMap::new();
        for event in rx.try_iter() {
            let kind = match event {
                Ok(event) => format!("{:?}", event.kind).split('(').next().unwrap().to_owned(),
                Err(error) => format!("error {:?}", error.kind),
            };
            *counts.entry(kind).or_insert(0) += 1;
        }
        println!("  {name}: {counts:?}, {:.1} s", start.elapsed().as_secs_f32());
    };
    let shell = |command: &str| assert!(std::process::Command::new("sh").args(["-c", command]).status().unwrap().success());
    scan("before");
    shell(cut);
    scan("cut off");
    shell(restore);
    std::thread::sleep(Duration::from_secs(5));
    scan("back");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&args[1]);
    let number = |index: usize, default| args.get(index).map_or(default, |value| value.parse().unwrap());
    match args[0].as_str() {
        "cost" => cost(&root, number(2, 5000), number(3, 20)),
        "wrong" => wrong(&root),
        "outage" => outage(&root, &args[2], &args[3]),
        "check" => check(&root, number(2, 20)),
        other => panic!("{other}?"),
    }
}

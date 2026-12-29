//! Acts out what https://github.com/shulaoda/pathwatch/issues/1 says about (a fork of) Notify, and
//! prints what this version of Notify does. The numbers are those of the list.
//!
//! pathwatch-claims [NUMBER...]

use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, channel},
    thread::sleep,
    time::{Duration, Instant},
};

use notify::{
    Config, Event, EventKind, PathOp, PollWatcher, RecommendedWatcher, RecursiveMode,
    Result as NotifyResult, Watcher, event::EventKindMask,
};

const LINUX: bool = cfg!(target_os = "linux");
const WINDOWS: bool = cfg!(windows);

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A temporary directory, with a watcher and what it has reported.
struct Scene<W: Watcher = RecommendedWatcher> {
    _dir: tempfile::TempDir,
    root: PathBuf,
    watcher: W,
    events: Receiver<NotifyResult<Event>>,
}

impl Scene {
    fn new() -> Self {
        Self::with(Config::default())
    }
}

impl<W: Watcher> Scene<W> {
    fn with(config: Config) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        // Windows spells this with a prefix that other programs don't expect.
        let root = match root.to_str().unwrap().strip_prefix(r"\\?\") {
            Some(plain) => plain.into(),
            None => root,
        };
        let (sender, events) = channel();
        Self {
            _dir: dir,
            root,
            watcher: W::new(sender, config).unwrap(),
            events,
        }
    }

    fn at(&self, path: &str) -> PathBuf {
        path.split('/')
            .fold(self.root.clone(), |at, name| at.join(name))
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn watch(&mut self, path: &str) -> NotifyResult<()> {
        let path = self.at(path);
        self.watcher.watch(&path, RecursiveMode::Recursive)
    }

    /// Lets everything from before go by.
    fn settle(&self) {
        while self.events.recv_timeout(ms(400)).is_ok() {}
    }

    /// What is reported until nothing comes for a while, as short text.
    fn heard(&self) -> Vec<String> {
        let mut heard = vec![];
        while let Ok(event) = self.events.recv_timeout(ms(700)) {
            heard.push(self.short(event));
        }
        heard.dedup();
        heard
    }

    fn short(&self, event: NotifyResult<Event>) -> String {
        let place = |paths: &[PathBuf]| {
            let short = |path: &PathBuf| match path.strip_prefix(&self.root) {
                Ok(below) if below.as_os_str().is_empty() => ".".into(),
                Ok(below) => below.display().to_string().replace('\\', "/"),
                Err(_) => path.display().to_string(),
            };
            paths.iter().map(short).collect::<Vec<_>>().join(" > ")
        };
        match event {
            Ok(event) if event.need_rescan() => format!("RESCAN {}", place(&event.paths)),
            Ok(event) => format!("{:?} {}", event.kind, place(&event.paths)),
            Err(error) => format!("ERROR {:?} {}", error.kind, place(&error.paths)),
        }
    }

    /// How many of these paths are named by some event, and what else there was.
    fn count(&self, paths: &BTreeSet<PathBuf>) -> String {
        let (mut seen, mut rescans, mut errors) = (BTreeSet::new(), 0, 0);
        while let Ok(event) = self.events.recv_timeout(ms(1500)) {
            match event {
                Ok(event) => {
                    rescans += usize::from(event.need_rescan());
                    seen.extend(event.paths.into_iter().filter(|path| paths.contains(path)));
                }
                Err(_) => errors += 1,
            }
        }
        format!(
            "{} of {} files reported, {rescans} rescan notices, {errors} errors",
            seen.len(),
            paths.len()
        )
    }
}

fn say(id: &str, what: &str, saw: impl std::fmt::Debug) {
    println!("{id:<4} {what}\n       {saw:?}");
}

fn result(result: NotifyResult<()>) -> String {
    match result {
        Ok(()) => "ok".into(),
        Err(error) => format!("{:?} for {} paths", error.kind, error.paths.len()),
    }
}

/// 30 directories with 3 files each, as when copying a tree.
fn new_directories() {
    for debounced in [false, true] {
        let mut worst = String::new();
        let mut least = usize::MAX;
        for _ in 0..5 {
            let mut scene: Scene = Scene::new();
            let mut files = BTreeSet::new();
            let make = |scene: &Scene, files: &mut BTreeSet<PathBuf>| {
                for n in 0..30 {
                    fs::create_dir(scene.at(&format!("d{n}"))).unwrap();
                    for m in 0..3 {
                        let file = scene.at(&format!("d{n}/f{m}"));
                        fs::write(&file, "x").unwrap();
                        files.insert(file);
                    }
                }
            };
            let (count, text) = if debounced {
                let (sender, events) = channel();
                let mut debouncer =
                    notify_debouncer_full::new_debouncer(ms(10), None, sender).unwrap();
                debouncer
                    .watch(&scene.root, RecursiveMode::Recursive)
                    .unwrap();
                sleep(ms(300));
                make(&scene, &mut files);
                let mut seen = BTreeSet::new();
                while let Ok(batch) = events.recv_timeout(ms(1000)) {
                    for event in batch.unwrap_or_default() {
                        seen.extend(event.event.paths.into_iter().filter(|p| files.contains(p)));
                    }
                }
                (seen.len(), format!("{} of 90 files reported", seen.len()))
            } else {
                scene.watch(".").unwrap();
                scene.settle();
                make(&scene, &mut files);
                let text = scene.count(&files);
                (text.split(' ').next().unwrap().parse().unwrap(), text)
            };
            if count < least {
                (least, worst) = (count, text);
            }
        }
        let how = if debounced { ", debounced" } else { "" };
        say(
            "I1",
            &format!("copy 30 folders with 3 files each{how} (worst of 5)"),
            worst,
        );
    }
}

fn file_whose_parent_comes_back() {
    let mut scene = Scene::new();
    scene.write("a/file", "1");
    scene.watch("a/file").unwrap();
    scene.settle();
    fs::remove_dir_all(scene.at("a")).unwrap();
    say("I2", "watch a/file, and remove a", scene.heard());
    scene.write("a/file", "2");
    sleep(ms(100));
    scene.write("a/file", "three");
    say("I2", "then create a/file again, and edit it", scene.heard());
    let again = result(scene.watch("a/file"));
    scene.settle();
    scene.write("a/file", "number 4");
    say(
        "I2",
        &format!("then watch it again ({again}), and edit it"),
        scene.heard(),
    );
}

fn missing_paths() {
    let mut scene = Scene::new();
    say(
        "I3",
        "watch a file that's missing, in a folder that exists",
        result(scene.watch("file")),
    );
    say(
        "I3",
        "watch a/b/file, where a is missing too (W8)",
        result(scene.watch("a/b/file")),
    );
}

fn renamed_ancestor() {
    let mut scene = Scene::new();
    scene.write("top/a/b/file", "1");
    scene.watch("top/a/b").unwrap();
    scene.settle();
    let renamed = fs::rename(scene.at("top/a"), scene.at("top/x")).map_err(|error| error.kind());
    say(
        "I4",
        &format!("watch top/a/b, and rename top/a to top/x: {renamed:?} (F2, W1)"),
        scene.heard(),
    );
    if renamed.is_err() {
        return;
    }
    scene.write("top/x/b/file", "two");
    say("I4", "then edit top/x/b/file", scene.heard());
    fs::rename(scene.at("top/x"), scene.at("top/a")).unwrap();
    say("F2", "then rename it back", scene.heard());
    scene.write("top/a/b/file", "three!");
    say("F2", "then edit it", scene.heard());
}

fn renamed_watched_directory() {
    let mut scene = Scene::new();
    scene.write("a/file", "1");
    scene.watch("a").unwrap();
    scene.settle();
    let renamed = fs::rename(scene.at("a"), scene.at("b")).map_err(|error| error.kind());
    say(
        "W4",
        &format!("watch a, and rename it to b: {renamed:?}"),
        scene.heard(),
    );
    if renamed.is_err() {
        return;
    }
    scene.write("b/file", "two");
    say("W4", "then edit b/file", scene.heard());
    scene.write("a/file", "new");
    say("W4", "then create a new a/file", scene.heard());
    let again = result(scene.watch("a"));
    scene.settle();
    scene.write("a/file", "newer");
    say(
        "W4",
        &format!("then watch a again ({again}), and edit a/file"),
        scene.heard(),
    );
}

fn only_files_watched() {
    let mut scene = Scene::new();
    scene.write("a/one", "1");
    scene.write("a/two", "1");
    scene.watch("a/one").unwrap();
    scene.watch("a/two").unwrap();
    scene.settle();
    let renamed = fs::rename(scene.at("a"), scene.at("b")).map_err(|error| error.kind());
    say(
        "I5",
        &format!("watch a/one and a/two, and rename a to b: {renamed:?} (W5)"),
        scene.heard(),
    );
    if renamed.is_ok() {
        scene.write("b/one", "two");
        say("I5", "then edit b/one", scene.heard());
    }
}

#[cfg(unix)]
fn unreadable_directory() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let mut scene = Scene::new();
    for name in ["a", "m", "z"] {
        scene.write(&format!("{name}/file"), "1");
    }
    let locked = scene.at("m");
    mode(&locked, 0);
    if fs::read_dir(&locked).is_ok() {
        say(
            "I6",
            "a folder that can't be read",
            "skipped: running as root",
        );
    } else {
        let watched = result(scene.watch("."));
        say(
            "I6",
            &format!("watch folders a, m, and z, where m can't be read: {watched}"),
            scene.heard(),
        );
        scene.write("a/file", "two");
        scene.write("z/file", "two");
        say("I6", "then edit a/file and z/file", scene.heard());

        let mut poll = Scene::<PollWatcher>::with(Config::default().with_poll_interval(ms(100)));
        poll.write("m/file", "1");
        mode(&poll.at("m"), 0);
        poll.watch(".").unwrap();
        sleep(ms(1500));
        let errors = poll
            .events
            .try_iter()
            .filter(|event| event.is_err())
            .count();
        say(
            "P2",
            "poll every 100 ms for 1.5 s, with a folder that can't be read",
            format!("{errors} errors"),
        );
        mode(&poll.at("m"), 0o755);
    }
    mode(&locked, 0o755);
}

#[cfg(windows)]
fn unreadable_directory() {}

/// Many files, with a handler that takes its time.
fn overflow() {
    let cases: &[(usize, u64)] = &[(3000, 0), (3000, 5), (30_000, 1)];
    for &(count, wait) in cases {
        if count > 3000 && RecommendedWatcher::kind() == notify::WatcherKind::Kqueue {
            // Each watched file is an open one, and there can't be that many.
            continue;
        }
        let scene: Scene = Scene::new();
        let (sender, events) = channel();
        let mut watcher = RecommendedWatcher::new(
            move |event| {
                sleep(ms(wait));
                let _ = sender.send(event);
            },
            Config::default().with_event_kinds(EventKindMask::CORE),
        )
        .unwrap();
        watcher
            .watch(&scene.root, RecursiveMode::Recursive)
            .unwrap();
        sleep(ms(300));
        let files: BTreeSet<_> = (0..count).map(|n| scene.at(&format!("f{n}"))).collect();
        for file in &files {
            fs::write(file, "x").unwrap();
        }
        let scene = Scene {
            watcher,
            events,
            ..scene
        };
        let saw = scene.count(&files);
        say(
            "I7",
            &format!("{count} files, {wait} ms for each event (F6, W6)"),
            saw,
        );
    }
}

#[cfg(target_os = "linux")]
fn watch_limit() {
    let path = "/proc/sys/fs/inotify/max_user_watches";
    let before = fs::read_to_string(path).unwrap();
    let mut scene = Scene::new();
    for n in 0..200 {
        fs::create_dir(scene.at(&format!("d{n}"))).unwrap();
    }
    if fs::write(path, "100").is_err() {
        return say(
            "I8",
            "200 folders with a limit of 100 watches",
            "skipped: needs root",
        );
    }
    let watched = result(scene.watch("."));
    let left = scene.watcher.watched_paths().unwrap().len();
    say(
        "I8",
        &format!("watch 200 folders with a limit of 100 watches (then {left} watched paths)"),
        watched,
    );
    let root = scene.root.clone();
    say(
        "I8",
        "then unwatch it",
        result(scene.watcher.unwatch(&root)),
    );
    let _ = scene.watch(".");
    let files: BTreeSet<_> = (0..200).map(|n| scene.at(&format!("d{n}/f"))).collect();
    for file in &files {
        fs::write(file, "x").unwrap();
    }
    say("I8", "then write a file in each", scene.count(&files));
    fs::write(path, before.trim()).unwrap();
}

#[cfg(not(target_os = "linux"))]
fn watch_limit() {}

fn reading() {
    for (name, kinds) in [
        ("default", None),
        ("EventKindMask::CORE", Some(EventKindMask::CORE)),
    ] {
        let config = Config::default();
        let config = kinds.map_or(config.clone(), |kinds| config.with_event_kinds(kinds));
        let mut scene = Scene::<RecommendedWatcher>::with(config);
        scene.write("file", "1");
        scene.watch(".").unwrap();
        scene.settle();
        fs::read(scene.at("file")).unwrap();
        say("I9", &format!("read a file, with {name}"), scene.heard());
    }
}

/// Writes 400 files, one each ms, while 40 more directories are watched one at a time.
fn adding_paths() {
    let mut worst = String::new();
    let mut least = usize::MAX;
    for _ in 0..4 {
        let mut scene = Scene::new();
        fs::create_dir(scene.at("busy")).unwrap();
        for n in 0..40 {
            fs::create_dir(scene.at(&format!("d{n}"))).unwrap();
        }
        scene.watch("busy").unwrap();
        scene.settle();
        let files: BTreeSet<_> = (0..400).map(|n| scene.at(&format!("busy/f{n}"))).collect();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for file in &files {
                    fs::write(file, "x").unwrap();
                    sleep(ms(1));
                }
            });
            for n in 0..40 {
                let path = scene.root.join(format!("d{n}"));
                scene
                    .watcher
                    .watch(&path, RecursiveMode::Recursive)
                    .unwrap();
                sleep(ms(5));
            }
        });
        let text = scene.count(&files);
        let count = text.split(' ').next().unwrap().parse().unwrap();
        if count < least {
            (least, worst) = (count, text);
        }
    }
    say(
        "F1",
        "400 files while watching 40 more folders one by one (W9, worst of 4)",
        worst,
    );
}

fn through_a_link() {
    let mut scene = Scene::new();
    scene.write("real/file", "1");
    #[cfg(unix)]
    std::os::unix::fs::symlink(scene.at("real"), scene.at("link")).unwrap();
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_dir(scene.at("real"), scene.at("link")) {
        return say("F3", "watch through a link", format!("skipped: {error}"));
    }
    scene.watch("link").unwrap();
    scene.settle();
    scene.write("real/file", "two");
    say(
        "F3",
        "watch link, which leads to real, and edit real/file",
        scene.heard(),
    );
}

fn young_files() {
    let mut scene = Scene::new();
    scene.watch(".").unwrap();
    scene.settle();
    scene.write("file", "1");
    scene.heard();
    sleep(ms(1500));
    scene.write("file", "two");
    say(
        "F4",
        "edit a file 2 seconds after it was created",
        scene.heard(),
    );
    scene.write("new", "three!");
    fs::rename(scene.at("new"), scene.at("file")).unwrap();
    say("F4", "then replace it, as editors do", scene.heard());
}

fn debounced(id: &str, what: &str, prepare: fn(&Scene), act: fn(&Scene)) {
    let mut scene = Scene::new();
    prepare(&scene);
    let (sender, events) = channel();
    let mut debouncer = notify_debouncer_full::new_debouncer(ms(200), None, sender).unwrap();
    debouncer
        .watch(&scene.root, RecursiveMode::Recursive)
        .unwrap();
    sleep(ms(600));
    act(&scene);
    let mut heard = vec![];
    while let Ok(batch) = events.recv_timeout(ms(1500)) {
        match batch {
            Ok(batch) => heard.extend(batch.into_iter().map(|event| scene.short(Ok(event.event)))),
            Err(errors) => heard.extend(errors.into_iter().map(|error| scene.short(Err(error)))),
        }
    }
    say(id, what, heard);
    scene.watch(".").unwrap();
}

fn debouncer() {
    debounced(
        "F5",
        "debounced: create old, wait, and rename it to new (D3)",
        |_| (),
        |scene| {
            scene.write("old", "1");
            sleep(ms(1000));
            fs::rename(scene.at("old"), scene.at("new")).unwrap();
        },
    );
    debounced(
        "F5",
        "debounced: create old, and rename it to new at once",
        |_| (),
        |scene| {
            scene.write("old", "1");
            sleep(ms(20));
            fs::rename(scene.at("old"), scene.at("new")).unwrap();
        },
    );
    debounced(
        "F5",
        "debounced: rename folder a, which was there before, to b",
        |scene| scene.write("a/file", "1"),
        |scene| fs::rename(scene.at("a"), scene.at("b")).unwrap(),
    );
    debounced(
        "D2",
        "debounced: remove folder a with 3 files",
        |scene| (0..3).for_each(|n| scene.write(&format!("a/f{n}"), "1")),
        |scene| fs::remove_dir_all(scene.at("a")).unwrap(),
    );
}

/// D1: paths that are watched as a batch, and a rename in them.
fn debouncer_batch() {
    let scene: Scene = Scene::new();
    scene.write("a/old", "1");
    let (sender, events) = channel();
    let mut debouncer = notify_debouncer_full::new_debouncer(ms(200), None, sender).unwrap();
    debouncer
        .update_paths(vec![PathOp::watch_recursive(scene.at("a"))])
        .unwrap();
    sleep(ms(600));
    fs::rename(scene.at("a/old"), scene.at("a/new")).unwrap();
    let mut heard = vec![];
    while let Ok(batch) = events.recv_timeout(ms(1500)) {
        heard.extend(
            batch
                .unwrap_or_default()
                .into_iter()
                .map(|e| scene.short(Ok(e.event))),
        );
    }
    say(
        "D1",
        "debounced: watch a with update_paths, and rename a file that was there",
        heard,
    );
}

fn watched_directory_comes_back() {
    let mut scene = Scene::new();
    scene.write("a/file", "1");
    scene.write("other/file", "1");
    scene.watch("a").unwrap();
    scene.watch("other").unwrap();
    scene.settle();
    let removed = fs::remove_dir_all(scene.at("a")).map_err(|error| error.kind());
    say(
        "W2",
        &format!("watch a and other, and remove a: {removed:?}"),
        scene.heard(),
    );
    scene.write("a/file", "2");
    say("W2", "then create a/file again", scene.heard());
    scene.write("other/file", "two");
    say("W2", "then edit other/file", scene.heard());
    let again = result(scene.watch("a"));
    scene.settle();
    scene.write("a/file", "three!");
    say(
        "W2",
        &format!("then watch a again ({again}), and edit a/file"),
        scene.heard(),
    );
}

fn batch_with_a_bad_path() {
    let mut scene = Scene::new();
    scene.write("a/file", "1");
    scene.write("c/file", "1");
    let ops = ["a", "b", "c"].map(|name| PathOp::watch_recursive(scene.at(name)));
    let error = scene.watcher.update_paths(ops.into()).unwrap_err();
    let origin = error
        .origin
        .as_ref()
        .map(|op| op.as_path().file_name().unwrap().to_owned());
    say(
        "W3",
        "watch a, b, and c in one batch, where b is missing",
        format!(
            "{:?}, origin {origin:?}, {} remaining",
            error.source.kind,
            error.remaining.len()
        ),
    );
    scene.settle();
    scene.write("a/file", "two");
    say("W3", "then edit a/file", scene.heard());
    say(
        "W3",
        "then watch the remaining",
        scene.watcher.update_paths(error.remaining).is_ok(),
    );
}

fn other_case() {
    let mut scene = Scene::new();
    scene.write("src/file", "1");
    if fs::metadata(scene.at("SRC")).is_err() {
        return say(
            "W7",
            "a path in another case",
            "skipped: the file system is case sensitive",
        );
    }
    let watched = result(scene.watch("src/FILE"));
    scene.settle();
    scene.write("src/file", "two");
    say(
        "W7",
        &format!("watch src/FILE, which is src/file ({watched}), and edit it"),
        scene.heard(),
    );
    let mut scene = Scene::new();
    scene.write("src/file", "1");
    let watched = result(scene.watch("SRC"));
    scene.settle();
    scene.write("src/file", "two");
    say(
        "W7",
        &format!("watch SRC, which is src ({watched}), and edit src/file"),
        scene.heard(),
    );
}

fn attributes() {
    let mut scene = Scene::new();
    scene.write("file", "1");
    scene.watch(".").unwrap();
    scene.settle();
    let mut permissions = fs::metadata(scene.at("file")).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(scene.at("file"), permissions.clone()).unwrap();
    say("W12", "make a file read-only", scene.heard());
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(scene.at("file"), permissions).unwrap();
}

fn older_time() {
    for contents in [false, true] {
        let config = Config::default()
            .with_poll_interval(ms(100))
            .with_compare_contents(contents);
        let mut scene = Scene::<PollWatcher>::with(config);
        scene.write("file", "1");
        scene.watch(".").unwrap();
        scene.settle();
        let set = |scene: &Scene<PollWatcher>, text: &str, seconds| -> io::Result<()> {
            let file = fs::File::create(scene.at("other"))?;
            io::Write::write_all(&mut &file, text.as_bytes())?;
            file.set_modified(std::time::SystemTime::now() - Duration::from_secs(seconds))?;
            drop(file);
            scene.settle();
            fs::rename(scene.at("other"), scene.at("file"))
        };
        let how = if contents { ", comparing contents" } else { "" };
        set(&scene, "2", 3600).unwrap();
        say(
            "P1",
            &format!("poll{how}: replace a file with an older one of the same size"),
            scene.heard(),
        );
        set(&scene, "longer", 7200).unwrap();
        say(
            "P1",
            &format!("poll{how}: replace it with an older one of another size"),
            scene.heard(),
        );
    }
}

fn many_new_files() {
    let mut scene = Scene::new();
    scene.watch(".").unwrap();
    scene.settle();
    let files: BTreeSet<_> = (0..3000).map(|n| scene.at(&format!("f{n}"))).collect();
    for file in &files {
        fs::write(file, "x").unwrap();
    }
    say("K", "3000 new files, without a pause", scene.count(&files));
}

fn main() {
    let wanted: Vec<_> = std::env::args().skip(1).collect();
    println!(
        "{:?} on {}, linux {LINUX}, windows {WINDOWS}",
        RecommendedWatcher::kind(),
        std::env::consts::OS
    );
    let all: &[(&str, fn())] = &[
        ("I1", new_directories),
        ("I2", file_whose_parent_comes_back),
        ("I3", missing_paths),
        ("I4", renamed_ancestor),
        ("I5", only_files_watched),
        ("I6", unreadable_directory),
        ("I7", overflow),
        ("I8", watch_limit),
        ("I9", reading),
        ("F1", adding_paths),
        ("F3", through_a_link),
        ("F4", young_files),
        ("F5", debouncer),
        ("D1", debouncer_batch),
        ("W2", watched_directory_comes_back),
        ("W3", batch_with_a_bad_path),
        ("W4", renamed_watched_directory),
        ("W7", other_case),
        ("W12", attributes),
        ("P1", older_time),
        ("K", many_new_files),
    ];
    for (id, act) in all {
        if wanted.is_empty() || wanted.iter().any(|name| name == id) {
            let start = Instant::now();
            // One that goes wrong shouldn't hide the others.
            if std::panic::catch_unwind(act).is_err() {
                println!("{id:<4} PANICKED");
            }
            let _ = (start, EventKind::Any);
        }
    }
}

//! Runs a real watcher, and tries every place for changes between its system calls.

mod plans;
mod schedule;
mod world;

#[cfg(all(
    feature = "fanotify",
    not(any(feature = "fanotify-whole", feature = "fanotify-handed"))
))]
use notify::FanotifyWatcher as Backend;
#[cfg(not(any(feature = "kqueue", feature = "fanotify")))]
use notify::INotifyWatcher as Backend;
#[cfg(feature = "kqueue")]
use notify::KqueueWatcher as Backend;
#[cfg(feature = "fanotify-whole")]
use notify::WholeFanotifyWatcher as Backend;
use notify::{Config, EventKindMask, RecursiveMode, Watcher};
use notify_fuzz::{args::Args, ops::Op};
use schedule::{Fault, Schedule};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use world::{Action, Entry, World};

const STARTS: [&[&str]; 6] = [
    &[],
    &["a/"],
    &["a/", "a/a"],
    &["a/", "a/a/"],
    &["a/", "b/"],
    &["a/", "a/a", "b"],
];

#[cfg(feature = "fanotify-handed")]
struct Backend(notify::FanotifyWatcher);

#[cfg(feature = "fanotify-handed")]
impl Watcher for Backend {
    fn new<F: notify::EventHandler>(handler: F, config: Config) -> notify::Result<Self> {
        let fan = notify::open_filesystem(&std::env::temp_dir())?;
        notify::FanotifyWatcher::from_descriptor(fan, handler, config).map(Self)
    }
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.0.watch(path, mode)
    }
    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.0.unwatch(path)
    }
    fn watched_paths(&self) -> notify::Result<Vec<notify::WatchedPath>> {
        self.0.watched_paths()
    }
    fn kind() -> notify::WatcherKind {
        notify::WatcherKind::Fanotify
    }
}

struct Outcome {
    made: Vec<bool>,
    wrong: Vec<(&'static str, String)>,
    text: String,
    steps: usize,
}

struct Plan<'a> {
    base: &'a Path,
    start: &'a [&'a str],
    /// The watched path below `base`.
    root: &'a str,
    actions: &'a [Action],
    fault: Fault,
}

/// Without a slash at the end if `path` is empty.
fn join(base: &Path, path: &Path) -> PathBuf {
    base.components().chain(path.components()).collect()
}

/// What inotify or fanotify watches in this process, by inode.
fn watched_inodes() -> Vec<u64> {
    let mut all = vec![];
    for entry in fs::read_dir("/proc/self/fdinfo").unwrap().flatten() {
        for line in fs::read_to_string(entry.path()).unwrap_or_default().lines() {
            if let Some(rest) = line
                .strip_prefix("inotify ")
                .or_else(|| line.strip_prefix("fanotify "))
                && let Some(inode) = rest.split(' ').find_map(|part| part.strip_prefix("ino:"))
            {
                all.push(u64::from_str_radix(inode, 16).unwrap());
            }
        }
    }
    all
}

fn run(plan: &Plan, choices: Vec<bool>) -> Outcome {
    let base = plan.base;
    // For when it doesn't come back from this.
    let now = format!("{:?} {:?} {choices:?}\n", plan.start, plan.actions);
    let _ = fs::write(base.with_extension("now"), now);
    world::clear(base);
    for path in plan.start {
        let full = base.join(path);
        if path.ends_with('/') {
            fs::create_dir(full).unwrap();
        } else {
            fs::write(full, b"start").unwrap();
        }
    }
    let root: PathBuf = base
        .components()
        .chain(Path::new(plan.root).components())
        .collect();
    *schedule::lock() = Some(Schedule {
        fault: (plan.fault != Fault::None).then_some(plan.fault),
        choices,
        ..Schedule::default()
    });
    let handler = |result: notify::Result<notify::Event>| {
        schedule::outside_of_steps(|| {
            let mut guard = schedule::lock();
            let Some(world) = guard.as_mut().and_then(|schedule| schedule.world.as_mut()) else {
                return;
            };
            match result {
                Ok(event) => world.told(event),
                Err(error) => world.log.push(Entry::Error(format!("{error:?}"))),
            }
        })
    };
    let mut watcher = Backend::new(
        handler,
        Config::default().with_event_kinds(EventKindMask::CORE),
    )
    .unwrap();
    watcher.watch(&root, RecursiveMode::Recursive).unwrap();
    {
        let mut guard = schedule::lock();
        let schedule = guard.as_mut().unwrap();
        schedule.world = Some(World::new(base, &root, plan.actions.to_vec()));
        schedule.active = true;
    }
    let mut wrong = vec![];
    loop {
        // Anything that needs an answer wakes it.
        let _ = watcher.watched_paths();
        if !schedule::wait() {
            wrong.push(("never quiet", String::new()));
            break;
        }
        let mut guard = schedule::lock();
        let schedule = guard.as_mut().unwrap();
        if schedule.quiet {
            break;
        }
        let world = schedule.world.as_mut().unwrap();
        let action = world.actions[world.done].clone();
        world
            .log
            .push(Entry::Did(world.done, schedule::Point::Idle));
        world.done += 1;
        drop(guard);
        let result = match &action {
            Action::Watch(path, recursive) => watcher.watch(
                &join(base, path),
                if *recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                },
            ),
            Action::Unwatch(path) => watcher.unwatch(&join(base, path)),
            Action::Disk(_) => unreachable!(),
        };
        let mut guard = schedule::lock();
        let schedule = guard.as_mut().unwrap();
        let world = schedule.world.as_mut().unwrap();
        if let (Ok(()), Action::Watch(path, _)) = (&result, &action) {
            world.watches(&join(base, path));
        }
        if let Err(error) = result {
            world.log.push(Entry::Error(format!("returned {error:?}")));
        }
        schedule.main_turn = false;
    }
    let mut guard = schedule::lock();
    let schedule = guard.as_mut().unwrap();
    schedule.active = false;
    let steps = schedule.steps;
    let made = std::mem::take(&mut schedule.made);
    let world = schedule.world.as_mut().unwrap();
    wrong.extend(world.check());
    // Where a watch was refused, and that was said.
    let refused: Vec<_> = world.refused.clone();
    let explained: Vec<_> = refused.iter().map(|path| world.has_error(path)).collect();
    let told = world.log.len();
    drop(guard);

    // Is every directory still watched, and nothing else?
    let mut directories = vec![root.clone()];
    directories.extend(
        notify_fuzz::follow::list(&root).into_iter().filter(|path| {
            path.is_dir() && !refused.iter().any(|refused| path.starts_with(refused))
        }),
    );
    let short = |path: &Path| path.strip_prefix(base).unwrap().display().to_string();
    if cfg!(not(any(
        feature = "kqueue",
        feature = "fanotify-whole",
        feature = "fanotify-handed"
    ))) && root.is_dir()
    {
        let inode =
            |path: &PathBuf| std::os::unix::fs::MetadataExt::ino(&fs::metadata(path).unwrap());
        let wanted: BTreeMap<_, _> = directories.iter().map(|path| (inode(path), path)).collect();
        let have = watched_inodes();
        for (inode, path) in &wanted {
            if have.contains(inode) {
                continue;
            }
            match refused.iter().position(|refused| path.starts_with(refused)) {
                None => wrong.push(("not watched any more", short(path))),
                Some(index) if !explained[index] => {
                    wrong.push(("C6 not watched, without an error", short(path)));
                }
                Some(_) => {}
            }
        }
        if have.iter().any(|inode| !wanted.contains_key(inode)) {
            wrong.push(("still watches what left", String::new()));
        }
    }
    let probes: Vec<_> = directories
        .iter()
        .filter(|path| path.is_dir() && !refused.iter().any(|refused| path.starts_with(refused)))
        .map(|path| path.join("probe"))
        .collect();
    for path in &probes {
        #[cfg(feature = "kqueue")]
        kqueue::before();
        fs::write(path, b"probe").unwrap();
        #[cfg(feature = "kqueue")]
        kqueue::after(&[]);
    }
    // An answer can come before events which were already waiting.
    let is_named = |path: &PathBuf| {
        let guard = schedule::lock();
        let world = guard.as_ref().unwrap().world.as_ref().unwrap();
        world.log[told..]
            .iter()
            .any(|entry| matches!(entry, Entry::Told(event) if event.paths.contains(path)))
    };
    for attempt in 0..200 {
        let _ = watcher.watched_paths();
        if probes.iter().all(is_named) {
            break;
        }
        if attempt > 20 {
            std::thread::sleep(std::time::Duration::from_micros(100));
        }
    }
    drop(watcher);
    let mut guard = schedule::lock();
    let world = guard.take().unwrap().world.unwrap();
    for path in &probes {
        let named = world.log[told..]
            .iter()
            .any(|entry| matches!(entry, Entry::Told(event) if event.paths.contains(path)));
        if !named {
            wrong.push(("later changes aren't reported, or elsewhere", short(path)));
        }
    }
    let probed = wrong.iter().any(|(kind, _)| kind.starts_with("later"));
    Outcome {
        made,
        wrong,
        text: world.describe(if probed { usize::MAX } else { told }),
        steps,
    }
}

/// Puts Notify's own log between the events.
struct Tracer;

impl log::Log for Tracer {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }

    fn log(&self, record: &log::Record) {
        schedule::outside_of_steps(|| {
            // This can come from inside of the lock, for instance from a walk's error.
            if let Ok(mut guard) = schedule::try_lock()
                && let Some(world) = guard.as_mut().and_then(|schedule| schedule.world.as_mut())
            {
                world.log.push(Entry::Trace(record.args().to_string()));
            }
        });
    }

    fn flush(&self) {}
}

#[derive(Default)]
struct Totals {
    plans: usize,
    runs: usize,
    broken: BTreeMap<&'static str, (usize, usize, String)>,
    /// Print each sequence that breaks something of this kind.
    list: String,
}

/// Tries every place for the operations.
fn explore(plan: &Plan, limit: usize, totals: &mut Totals) {
    totals.plans += 1;
    let mut choices = vec![];
    let mut seen: Vec<&'static str> = vec![];
    for _ in 0..limit {
        let outcome = run(plan, choices);
        totals.runs += 1;
        let mut kinds: Vec<_> = outcome.wrong.iter().map(|(kind, _)| *kind).collect();
        kinds.dedup();
        kinds.sort();
        kinds.dedup();
        for kind in kinds {
            let entry = totals.broken.entry(kind).or_insert_with(|| {
                let what: Vec<_> = outcome
                    .wrong
                    .iter()
                    .map(|(kind, path)| format!("{kind}: {path}"))
                    .collect();
                (
                    0,
                    0,
                    format!(
                        "  start {:?}, {} steps, {}\n{}",
                        plan.start,
                        outcome.steps,
                        what.join("; "),
                        outcome.text
                    ),
                )
            });
            entry.1 += 1;
            if !seen.contains(&kind) {
                seen.push(kind);
                if !totals.list.is_empty() && kind.contains(&totals.list) {
                    println!(
                        "{kind}: {:?} {}",
                        plan.start,
                        outcome.text.replace('\n', ";").replace("    ", " ")
                    );
                }
                entry.0 += 1;
            }
        }
        // The last "not now" becomes "now".
        let Some(last) = outcome.made.iter().rposition(|choice| !choice) else {
            return;
        };
        choices = outcome.made[..last].to_vec();
        choices.push(true);
    }
}

/// The operations by themselves, or with a second watch that is added before the last two of them,
/// and removed before the last. The path in front is watched all the time.
fn with_watches(start: &[&str], ops: Vec<Op>, watches: bool) -> Vec<(&'static str, Vec<Action>)> {
    let ops: Vec<_> = ops.into_iter().map(Action::Disk).collect();
    if !watches {
        return vec![("", ops)];
    }
    let mut all = vec![];
    let text = format!("{ops:?}");
    for root in ["", "a"] {
        // What happens to the watched directory itself is another question.
        if root == "a" && (!start.contains(&"a/") || text.contains("\"a\"")) {
            continue;
        }
        for other in ["", "a", "a/a", "b"] {
            if other == root {
                continue;
            }
            for recursive in [true, false] {
                let mut actions = ops.clone();
                let last = actions.len() - 1;
                actions.insert(last, Action::Unwatch(other.into()));
                actions.insert(
                    last.saturating_sub(1),
                    Action::Watch(other.into(), recursive),
                );
                all.push((root, actions));
            }
        }
    }
    all
}

fn main() {
    let mut args = Args::from_env();
    let count: usize = args.value("--ops", 2);
    let limit: usize = args.value("--limit", usize::MAX);
    let renames = !args.flag("--no-renames");
    let fault = match args.value("--fault", String::from("none")).as_str() {
        "overflow" => Fault::Overflow,
        "limit" => Fault::Limit,
        "refused" => Fault::Refused,
        _ => Fault::None,
    };
    let only: usize = args.value("--start", usize::MAX);
    let part: usize = args.value("--part", 0);
    let parts: usize = args.value("--parts", 1);
    // Also add and remove another watch.
    let watches = args.flag("--watches");
    let list: String = args.value("--list", String::new());
    world::RELIST.store(args.flag("--relist"), std::sync::atomic::Ordering::Relaxed);
    if args.flag("--trace") {
        log::set_logger(&Tracer).unwrap();
        log::set_max_level(log::LevelFilter::Trace);
    }
    args.finish();
    let base = std::env::temp_dir().join(format!("interleave-{}", std::process::id()));
    let base = {
        fs::create_dir_all(&base).unwrap();
        base.canonicalize().unwrap()
    };
    #[cfg(feature = "kqueue")]
    schedule::listen_to_kqueue();
    let began = Instant::now();
    let mut totals = Totals {
        list,
        ..Totals::default()
    };
    for (index, start) in STARTS.into_iter().enumerate() {
        if only != usize::MAX && only != index {
            continue;
        }
        let sequences = plans::sequences(start, count, renames);
        for (number, ops) in sequences.into_iter().enumerate() {
            if number % parts != part {
                continue;
            }
            for (root, actions) in with_watches(start, ops, watches) {
                let plan = Plan {
                    base: &base,
                    start,
                    root,
                    actions: &actions,
                    fault,
                };
                explore(&plan, limit, &mut totals);
            }
        }
    }
    println!(
        "{} sequences of {count}, {} runs, {:.0?}",
        totals.plans,
        totals.runs,
        began.elapsed()
    );
    for (kind, (plans, runs, example)) in &totals.broken {
        println!("\n{kind}: {plans} sequences, {runs} runs. First:\n{example}");
    }
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(notify_fuzz::ops::outside(&base));
    let _ = fs::remove_file(base.with_extension("now"));
    let _ = Op::Pause(0);
}

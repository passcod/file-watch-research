//! Real operations, synthetic events: checks the full debouncer with any platform's events.

use notify::{Event, EventHandler, RecursiveMode, Watcher, WatcherKind};
use notify_debouncer_full::{
    DebounceEventResult, DebouncedEvent, FileIdCache, FileIdMap, NoCache, new_debouncer_opt,
};
use notify_fuzz::{
    args::Args,
    follow::{Follower, Tree, describe, difference, list},
    ops::{Change, Mix, Op, generate, outside},
    rng::Rng,
    shape::{Faults, Platform, Shape},
};
use std::{
    cell::RefCell,
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread::sleep,
    time::Duration,
};

thread_local! {
    static HANDLER: RefCell<Option<Box<dyn EventHandler>>> = const { RefCell::new(None) };
}

/// A watcher which only hands over its event handler.
struct Synthetic;

impl Watcher for Synthetic {
    fn new<F: EventHandler>(handler: F, _: notify::Config) -> notify::Result<Self> {
        HANDLER.set(Some(Box::new(handler)));
        Ok(Self)
    }

    fn watch(&mut self, _: &Path, _: RecursiveMode) -> notify::Result<()> {
        Ok(())
    }

    fn unwatch(&mut self, _: &Path) -> notify::Result<()> {
        Ok(())
    }

    fn kind() -> WatcherKind {
        WatcherKind::NullWatcher
    }
}

#[derive(Clone)]
struct Setup {
    platform: Platform,
    faults: Faults,
    timeout: Duration,
    directory: PathBuf,
}

#[derive(Clone, Debug)]
struct Case {
    seed: u64,
    start: Vec<Op>,
    ops: Vec<Op>,
}

struct Outcome {
    root: PathBuf,
    disk: Tree,
    raw: Tree,
    raw_events: Vec<Event>,
    raw_early: usize,
    debounced: Tree,
    debounced_early: usize,
    debounced_events: Vec<Event>,
    /// The operations which did something.
    ops: Vec<Op>,
}

impl Outcome {
    fn raw_is_wrong(&self) -> bool {
        self.raw != self.disk
    }

    fn debounced_is_wrong(&self) -> bool {
        self.debounced != self.disk
    }

    /// Only the debouncer reported an entry before its directory, and nothing else is wrong.
    fn debounced_is_early(&self) -> bool {
        !self.raw_is_wrong()
            && !self.debounced_is_wrong()
            && self.raw_early == 0
            && self.debounced_early > 0
    }
}

fn run(setup: &Setup, case: &Case) -> Outcome {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let root = setup
        .directory
        .join(NEXT.fetch_add(1, Ordering::Relaxed).to_string());
    fs::create_dir_all(&root).unwrap();
    for op in &case.start {
        let _ = op.apply(&root);
    }
    // As on the platforms themselves: only inotify pairs renames without file IDs.
    let outcome = if setup.platform == Platform::Inotify {
        run_with_cache(setup, case, root, NoCache::new())
    } else {
        run_with_cache(setup, case, root, FileIdMap::new())
    };
    let _ = fs::remove_dir_all(&outcome.root);
    let _ = fs::remove_dir_all(outside(&outcome.root));
    outcome
}

fn run_with_cache<C: FileIdCache + Send + 'static>(
    setup: &Setup,
    case: &Case,
    root: PathBuf,
    cache: C,
) -> Outcome {
    let mut raw = Follower::new(&root);
    let received = Arc::new(Mutex::new((Follower::new(&root), Vec::<Event>::new())));
    let mut debouncer = new_debouncer_opt::<_, Synthetic, C>(
        notify_debouncer_full::Config::default().with_timeout(setup.timeout),
        {
            let received = received.clone();
            move |result: DebounceEventResult| {
                let mut received = received.lock().unwrap();
                for DebouncedEvent { event, .. } in result.unwrap() {
                    received.0.follow(&event);
                    received.1.push(event);
                }
            }
        },
        cache,
    )
    .unwrap();
    debouncer.watch(&root, RecursiveMode::Recursive).unwrap();
    let mut handler = HANDLER.take().unwrap();

    let mut shape = Shape::new(setup.platform, &root, setup.faults, case.seed);
    let mut lateness = Rng::new(case.seed ^ 0x1A7E);
    let mut raw_events = vec![];
    let mut ops = vec![];
    let mut pending = vec![];
    let mut moved: Vec<PathBuf> = vec![];
    let mut deliver = |pending: &mut Vec<_>| {
        for event in shape.deliver(pending) {
            raw.follow(&event);
            raw_events.push(event.clone());
            handler.handle_event(Ok(event));
        }
        pending.clear();
    };
    for op in &case.ops {
        if let Op::Pause(milliseconds) = op {
            deliver(&mut pending);
            sleep(Duration::from_millis(*milliseconds));
            ops.push(op.clone());
        } else if let Ok(changes) = op.apply(&root) {
            moved.extend(changes.iter().filter_map(Change::moved_directory).cloned());
            pending.extend(changes);
            ops.push(op.clone());
            if setup.faults.late == 0 || lateness.one_in(setup.faults.late) {
                deliver(&mut pending);
            }
        }
    }
    deliver(&mut pending);

    sleep(setup.timeout * 4 + Duration::from_millis(10));
    debouncer.stop();
    let (follower, debounced_events) = std::mem::replace(
        &mut *received.lock().unwrap(),
        (Follower::new(&root), vec![]),
    );
    Outcome {
        disk: list(&root),
        root,
        raw_early: raw.early,
        raw: raw.told(&moved),
        raw_events,
        debounced_early: follower.early,
        debounced: follower.told(&moved),
        debounced_events,
        ops,
    }
}

/// Removes operations for as long as the case still fails, three times out of three.
fn shrink(setup: &Setup, mut case: Case, wrong: fn(&Outcome) -> bool) -> Option<Case> {
    let fails = |case: &Case| (0..3).all(|_| wrong(&run(setup, case)));
    if !fails(&case) {
        return None;
    }
    'again: loop {
        for index in 0..case.ops.len() + case.start.len() {
            let mut smaller = case.clone();
            if index < case.ops.len() {
                smaller.ops.remove(index);
            } else {
                smaller.start.remove(index - case.ops.len());
            }
            if fails(&smaller) {
                case = smaller;
                continue 'again;
            }
        }
        return Some(case);
    }
}

fn show(setup: &Setup, case: &Case, debounced: bool) {
    let outcome = run(setup, case);
    let root = &outcome.root;
    println!(
        "\nseed {}\n  before: {:?}\n  then:   {:?}",
        case.seed, case.start, case.ops
    );
    for event in &outcome.raw_events {
        println!("    raw        {}", describe(root, event));
    }
    if debounced {
        for event in &outcome.debounced_events {
            println!("    debounced  {}", describe(root, event));
        }
    }
    let followed = if debounced {
        &outcome.debounced
    } else {
        &outcome.raw
    };
    println!("  {}", difference(root, followed, &outcome.disk));
}

fn main() {
    let mut args = Args::from_env();
    let platform = args.value("--platform", Platform::Inotify);
    let runs = args.value("--runs", 1000);
    let first_seed = args.value("--seed", 1);
    let count = args.value("--ops", 8);
    let mix = Mix {
        renames: !args.flag("--no-renames"),
        outside: args.flag("--outside"),
        pause: args.value("--pause", 0),
    };
    let faults = Faults {
        late: args.value("--late", 0),
        merge: args.flag("--merge"),
        duplicate: args.flag("--duplicate"),
        overflow: args.flag("--overflow"),
    };
    let examples = args.value("--show", 0);
    let threads = args.value("--threads", 32);
    let max_failures = args.value("--max-failures", usize::MAX);
    let setup = Setup {
        platform,
        faults,
        timeout: Duration::from_millis(args.value("--timeout", 20)),
        directory: std::env::temp_dir().join(format!("notify-fuzz-{}", std::process::id())),
    };
    args.finish();
    fs::create_dir_all(&setup.directory).unwrap();
    let setup = Setup {
        directory: fs::canonicalize(&setup.directory).unwrap(),
        ..setup
    };

    let next = AtomicU64::new(first_seed);
    let raw_wrong = Mutex::new(vec![]);
    let debounced_wrong = Mutex::new(vec![]);
    let debounced_early = Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first_seed + runs {
                        break;
                    }
                    let mut rng = Rng::new(seed);
                    let quiet = Mix {
                        renames: false,
                        outside: false,
                        pause: 0,
                    };
                    let start = generate(&mut rng, 6, quiet);
                    let ops = generate(&mut rng, count, mix);
                    let outcome = run(
                        &setup,
                        &Case {
                            seed,
                            start: start.clone(),
                            ops,
                        },
                    );
                    let case = Case {
                        seed,
                        start,
                        ops: outcome.ops.clone(),
                    };
                    if outcome.raw_is_wrong() {
                        raw_wrong.lock().unwrap().push(case);
                    } else if outcome.debounced_is_wrong() {
                        debounced_wrong.lock().unwrap().push(case);
                    } else if outcome.debounced_is_early() {
                        debounced_early.lock().unwrap().push(case);
                    }
                }
            });
        }
    });

    let mut raw_wrong = raw_wrong.into_inner().unwrap();
    let mut debounced_wrong = debounced_wrong.into_inner().unwrap();
    let mut debounced_early = debounced_early.into_inner().unwrap();
    println!("{platform:?} {faults:?}, {runs} runs of {count} operations");
    println!(
        "  events don't lead to the real tree:        {}",
        raw_wrong.len()
    );
    println!(
        "  they do, but the debounced events don't:   {}",
        debounced_wrong.len()
    );
    println!(
        "  both do, but debounced entries come before their directory: {}",
        debounced_early.len()
    );

    let failures = raw_wrong.len() + debounced_wrong.len();
    for (cases, debounced, wrong) in [
        (
            &mut raw_wrong,
            false,
            Outcome::raw_is_wrong as fn(&Outcome) -> bool,
        ),
        (&mut debounced_wrong, true, |outcome| {
            !outcome.raw_is_wrong() && outcome.debounced_is_wrong()
        }),
        (&mut debounced_early, true, Outcome::debounced_is_early),
    ] {
        cases.sort_by_key(|case| (case.ops.len(), case.seed));
        let mut shapes = HashSet::new();
        for case in cases.iter().take(examples * 6) {
            if shapes.len() == examples {
                break;
            }
            let Some(case) = shrink(&setup, case.clone(), wrong) else {
                continue;
            };
            let shape: Vec<_> = case.ops.iter().map(std::mem::discriminant).collect();
            if shapes.insert((case.start.len(), shape)) {
                show(&setup, &case, debounced);
            }
        }
    }
    let _ = fs::remove_dir_all(&setup.directory);
    if failures > max_failures {
        std::process::exit(1);
    }
}

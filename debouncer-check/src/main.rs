//! Runs the full debouncer on every short sequence of operations, with every timing.

mod clock;
#[allow(dead_code, unused_imports, unexpected_cfgs, clippy::all)]
mod debouncer {
    include!(concat!(env!("OUT_DIR"), "/lib.rs"));
}
mod disk;

use debouncer::{FileIdCache, Machine, NoCache};
use notify::{
    Event, EventKind,
    event::{ModifyKind, RenameMode},
};
use notify_fuzz::{
    args::Args,
    follow::{Tree, describe, difference},
    ops::Op,
    shape::{Faults, Platform, Shape},
};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_millis(100);

/// What happens between an operation and the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Then {
    /// The debouncer gets the events at once.
    Deliver,
    /// The debouncer gets the events with those of the next operation.
    Hold,
    /// It gets the events, and more than half of its timeout passes.
    Half,
    /// It gets the events, and its timeout passes.
    Settle,
}

type Step = (Op, Then);

#[derive(Clone, Copy)]
struct Setup {
    platform: Platform,
    /// The time between two events that are delivered together.
    between: Duration,
}

/// A consumer which only knows what the events tell it, as in `notify_fuzz::follow`, but on the
/// disk in memory.
struct Follower {
    tree: Tree,
    /// Entries which were reported before their directory.
    early: usize,
    events: u64,
}

impl Follower {
    fn new() -> Self {
        Self {
            tree: disk::list(Path::new(disk::ROOT)),
            early: 0,
            events: 0,
        }
    }

    fn follow(&mut self, event: &Event) {
        self.events += 1;
        let path = &event.paths[0];
        match event.kind {
            EventKind::Create(_) => self.insert(path),
            EventKind::Remove(_) => self.remove(path),
            EventKind::Modify(ModifyKind::Name(mode)) => match (mode, event.paths.get(1)) {
                (RenameMode::Both, Some(to)) => self.rename(path, to),
                (RenameMode::From, _) => self.remove(path),
                (RenameMode::To, _) => self.arrive(path),
                _ if disk::exists(path) => self.arrive(path),
                _ => self.remove(path),
            },
            _ => {}
        }
    }

    fn insert(&mut self, path: &Path) {
        let parent = path.parent().unwrap();
        self.early += usize::from(parent != Path::new(disk::ROOT) && !self.tree.contains(parent));
        self.tree.insert(path.to_owned());
    }

    fn remove(&mut self, path: &Path) {
        self.tree.retain(|known| !known.starts_with(path));
    }

    fn arrive(&mut self, path: &Path) {
        self.remove(path);
        self.insert(path);
        self.tree.extend(disk::list(path));
    }

    fn rename(&mut self, from: &Path, to: &Path) {
        if !self.tree.contains(from) {
            return self.arrive(to);
        }
        let moved: Vec<PathBuf> = self
            .tree
            .iter()
            .filter_map(|known| known.strip_prefix(from).ok())
            .map(|below| to.components().chain(below.components()).collect())
            .collect();
        self.remove(from);
        self.remove(to);
        self.insert(to);
        self.tree.extend(moved);
    }
}

struct Outcome {
    disk: Tree,
    raw: Follower,
    debounced: Follower,
    /// The debouncer still had something after it was given plenty of time.
    stuck: bool,
    log: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Verdict {
    Right,
    /// The events were already wrong before the debouncer.
    Raw,
    /// The tree is right, but an entry came before its directory.
    Early,
    Wrong,
    Stuck,
}

impl Outcome {
    fn verdict(&self) -> Verdict {
        if self.stuck {
            Verdict::Stuck
        } else if self.raw.tree != self.disk {
            Verdict::Raw
        } else if self.debounced.tree != self.disk {
            Verdict::Wrong
        } else if self.debounced.early > self.raw.early {
            Verdict::Early
        } else {
            Verdict::Right
        }
    }
}

/// Runs the steps, or returns `None` if the last operation isn't possible.
fn run(setup: Setup, start: &[(PathBuf, bool)], steps: &[Step], log: bool) -> Option<Outcome> {
    clock::reset();
    disk::reset(start);
    let root = Path::new(disk::ROOT);
    let Setup { platform, between } = setup;
    if platform == Platform::Inotify {
        let machine = Machine::new(NoCache::new(), TIMEOUT, root);
        run_with(machine, platform, steps, between, log)
    } else {
        let machine = Machine::new(disk::Ids::default(), TIMEOUT, root);
        run_with(machine, platform, steps, between, log)
    }
}

fn run_with<C: FileIdCache>(
    mut machine: Machine<C>,
    platform: Platform,
    steps: &[Step],
    between: Duration,
    logging: bool,
) -> Option<Outcome> {
    let root = Path::new(disk::ROOT);
    let mut shape = Shape::new(platform, root, Faults::default(), 0);
    let (mut raw, mut debounced) = (Follower::new(), Follower::new());
    let mut held = vec![];
    let mut log = vec![];
    let mut wait = |machine: &mut Machine<C>, time: Duration, log: &mut Vec<String>| {
        clock::advance(time);
        for event in machine.poll() {
            if logging {
                log.push(format!("  debounced  {}", describe(root, &event.event)));
            }
            debounced.follow(&event.event);
        }
    };
    for (index, (op, then)) in steps.iter().enumerate() {
        held.extend(disk::apply(op)?);
        if logging {
            log.push(format!("{op:?}"));
        }
        if *then == Then::Hold && index + 1 < steps.len() {
            continue;
        }
        for event in shape.deliver(&held) {
            if logging {
                log.push(format!("  raw        {}", describe(root, &event)));
            }
            raw.follow(&event);
            machine.add_event(event);
            clock::advance(between);
        }
        held.clear();
        match then {
            Then::Half => wait(&mut machine, TIMEOUT * 6 / 10, &mut log),
            Then::Settle => wait(&mut machine, TIMEOUT, &mut log),
            Then::Deliver | Then::Hold => {}
        }
    }
    for _ in 0..4 {
        wait(&mut machine, TIMEOUT, &mut log);
    }
    Some(Outcome {
        disk: disk::list(root),
        raw,
        stuck: !machine.is_idle(),
        debounced,
        log,
    })
}

/// Every path with these names, up to two deep.
fn paths(names: &[&str], depth: usize) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
    let mut last = all.clone();
    for _ in 1..depth {
        last = last
            .iter()
            .flat_map(|path| names.iter().map(move |name| path.join(name)))
            .collect();
        all.extend(last.iter().cloned());
    }
    all.sort();
    all
}

/// Every tree with up to `limit` entries.
fn starts(paths: &[PathBuf], limit: usize) -> Vec<Vec<(PathBuf, bool)>> {
    let mut trees: Vec<Vec<(PathBuf, bool)>> = vec![vec![]];
    for path in paths {
        let parent = path.parent().unwrap();
        let mut more = vec![];
        for tree in &trees {
            let has_parent = parent == Path::new("") || tree.contains(&(parent.to_owned(), true));
            if tree.len() < limit && has_parent {
                for is_dir in [false, true] {
                    more.push(
                        tree.iter()
                            .cloned()
                            .chain([(path.clone(), is_dir)])
                            .collect(),
                    );
                }
            }
        }
        trees.extend(more);
    }
    trees
}

fn operations(paths: &[PathBuf]) -> Vec<Op> {
    let mut all = vec![];
    for path in paths {
        all.extend([
            Op::Mkdir(path.clone()),
            Op::Write(path.clone()),
            Op::Remove(path.clone()),
        ]);
        for to in paths {
            if !to.starts_with(path) && !path.starts_with(to) {
                all.push(Op::Rename(path.clone(), to.clone()));
            }
        }
    }
    all
}

/// Swaps names, to skip cases which only differ by them.
struct Symmetry(Vec<BTreeMap<String, String>>);

impl Symmetry {
    fn new(names: &[&str]) -> Self {
        let mut orders: Vec<Vec<String>> = vec![vec![]];
        for name in names {
            orders = orders
                .iter()
                .flat_map(|order| {
                    (0..=order.len()).map(|index| {
                        let mut order = order.clone();
                        order.insert(index, (*name).to_owned());
                        order
                    })
                })
                .collect();
        }
        let maps = orders.into_iter().map(|order| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .zip(order)
                .collect()
        });
        Self(maps.collect())
    }

    /// Whether no swap of names gives a case that is smaller, and so was already checked.
    fn is_first(&self, start: &[(PathBuf, bool)], ops: &[&Op]) -> bool {
        self.0.iter().all(|names| {
            let swap = |path: &PathBuf| -> PathBuf {
                path.iter()
                    .map(|name| &names[name.to_str().unwrap()])
                    .collect()
            };
            let mut swapped: Vec<_> = start
                .iter()
                .map(|(path, is_dir)| (swap(path), *is_dir))
                .collect();
            swapped.sort();
            let ops_swapped = ops.iter().map(|op| match op {
                Op::Mkdir(path) => (0, swap(path), PathBuf::new()),
                Op::Write(path) => (1, swap(path), PathBuf::new()),
                Op::Remove(path) => (2, swap(path), PathBuf::new()),
                Op::Rename(from, to) => (3, swap(from), swap(to)),
                _ => unreachable!(),
            });
            let ops = ops.iter().map(|op| match op {
                Op::Mkdir(path) => (0, path.clone(), PathBuf::new()),
                Op::Write(path) => (1, path.clone(), PathBuf::new()),
                Op::Remove(path) => (2, path.clone(), PathBuf::new()),
                Op::Rename(from, to) => (3, from.clone(), to.clone()),
                _ => unreachable!(),
            });
            (start, ops.collect::<Vec<_>>()) <= (&swapped[..], ops_swapped.collect())
        })
    }
}

struct Search<'a> {
    setup: Setup,
    ops: &'a [Op],
    timings: &'a [Then],
    length: usize,
    symmetry: &'a Symmetry,
    checked: &'a AtomicU64,
    /// How many events went into the debouncer, and came out.
    events: &'a [AtomicU64; 2],
    found: &'a Mutex<Vec<(Verdict, Vec<(PathBuf, bool)>, Vec<Step>)>>,
}

impl Search<'_> {
    /// Checks every sequence which continues `steps`. A sequence that goes wrong isn't continued,
    /// so what is found has no shorter version that starts the same way.
    fn search(&self, start: &[(PathBuf, bool)], steps: &mut Vec<Step>) {
        for op in self.ops {
            let ops: Vec<_> = steps.iter().map(|(op, _)| op).chain([op]).collect();
            if !self.symmetry.is_first(start, &ops) {
                continue;
            }
            steps.push((op.clone(), Then::Deliver));
            let Some(outcome) = run(self.setup, start, steps, false) else {
                steps.pop();
                continue;
            };
            self.checked.fetch_add(1, Ordering::Relaxed);
            self.events[0].fetch_add(outcome.raw.events, Ordering::Relaxed);
            self.events[1].fetch_add(outcome.debounced.events, Ordering::Relaxed);
            let verdict = outcome.verdict();
            if verdict != Verdict::Right {
                self.found
                    .lock()
                    .unwrap()
                    .push((verdict, start.to_vec(), steps.clone()));
            }
            if !matches!(verdict, Verdict::Wrong | Verdict::Stuck) && steps.len() < self.length {
                for then in self.timings {
                    steps.last_mut().unwrap().1 = *then;
                    self.search(start, steps);
                }
            }
            steps.pop();
        }
    }
}

fn main() {
    let mut args = Args::from_env();
    let platform = args.value("--platform", Platform::Inotify);
    let length = args.value("--ops", 3);
    let start_size = args.value("--start", 2);
    let names = args.value("--names", 2);
    let depth = args.value("--depth", 2);
    let examples = args.value("--show", 5);
    let timings: &[Then] = if args.flag("--no-timing") {
        &[Then::Deliver]
    } else if args.flag("--late") {
        &[Then::Deliver, Then::Hold]
    } else {
        &[Then::Deliver, Then::Hold, Then::Half, Then::Settle]
    };
    let show_early = args.flag("--show-early");
    let ties = args.flag("--ties");
    let may_replace = !args.flag("--no-replace");
    disk::MAY_REPLACE.store(may_replace, Ordering::Relaxed);
    let between = Duration::from_nanos(if ties { 0 } else { 1000 });
    let setup = Setup { platform, between };
    args.finish();

    let names = &["a", "b", "c", "d"][..names];
    let paths = paths(names, depth);
    let ops = operations(&paths);
    let symmetry = Symmetry::new(names);
    let starts: Vec<_> = starts(&paths, start_size)
        .into_iter()
        .filter(|start| symmetry.is_first(start, &[]))
        .collect();
    let began = Instant::now();
    let checked = AtomicU64::new(0);
    let events = [AtomicU64::new(0), AtomicU64::new(0)];
    let found = Mutex::new(vec![]);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(1, usize::from) {
            scope.spawn(|| {
                while let Some(start) = starts.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let search = Search {
                        setup,
                        ops: &ops,
                        timings,
                        length,
                        symmetry: &symmetry,
                        checked: &checked,
                        events: &events,
                        found: &found,
                    };
                    search.search(start, &mut vec![]);
                }
            });
        }
    });

    let mut found = found.into_inner().unwrap();
    println!("{}", env!("DEBOUNCER_SRC"));
    println!(
        "{platform:?}: every sequence of up to {length} operations on {} paths, from {} trees, \
         with timings {timings:?}{}{}",
        paths.len(),
        starts.len(),
        if ties { ", and equal times" } else { "" },
        if may_replace {
            ""
        } else {
            ", and no renames over something"
        },
    );
    let cases = checked.into_inner();
    println!("  {cases} cases in {:.1?}", began.elapsed());
    let [raw, debounced] = events.map(|count| count.into_inner() as f64 / cases as f64);
    println!("  {raw:.2} events a case, and {debounced:.2} after the debouncer");
    for (verdict, meaning) in [
        (Verdict::Raw, "events were already wrong"),
        (
            Verdict::Early,
            "right in the end, but an entry came before its directory",
        ),
        (
            Verdict::Wrong,
            "debounced events don't lead to the real tree",
        ),
        (Verdict::Stuck, "events were never delivered"),
    ] {
        let count = found.iter().filter(|(found, ..)| *found == verdict).count();
        println!("  {count:>8}  {meaning}");
    }

    // Simplest first, and only one for each combination of operations.
    found.sort_by_key(|(_, start, steps)| {
        let timed = steps
            .iter()
            .filter(|(_, then)| *then != Then::Deliver)
            .count();
        (steps.len(), timed, start.len(), start.clone())
    });
    let mut shown = HashSet::new();
    for (verdict, start, steps) in &found {
        if *verdict == Verdict::Raw || (*verdict == Verdict::Early && !show_early) {
            continue;
        }
        if shown.len() == examples {
            break;
        }
        let kinds: Vec<_> = steps
            .iter()
            .map(|(op, _)| std::mem::discriminant(op))
            .collect();
        if !shown.insert(kinds) {
            continue;
        }
        let outcome = run(setup, start, steps, true).unwrap();
        let before = start.iter().map(|(path, is_dir)| {
            let kind = if *is_dir { "mkdir" } else { "write" };
            format!("{kind}:{}", path.display())
        });
        let then = steps.iter().flat_map(|(op, then)| {
            let op = match op {
                Op::Mkdir(path) => format!("mkdir:{}", path.display()),
                Op::Write(path) => format!("write:{}", path.display()),
                Op::Remove(path) => format!("rm:{}", path.display()),
                Op::Rename(from, to) => format!("mv:{}:{}", from.display(), to.display()),
                _ => unreachable!(),
            };
            let wait = match then {
                Then::Deliver => Some("gap"),
                Then::Hold => None,
                Then::Half => Some("half"),
                Then::Settle => Some("settle"),
            };
            [Some(op), wait.map(str::to_owned)]
        });
        let replay: Vec<_> = before
            .chain(["watch".to_owned()])
            .chain(then.flatten())
            .collect();
        println!("\n{verdict:?}. Before: {start:?}");
        println!("  replay {}", replay.join(" "));
        for line in &outcome.log {
            println!("  {line}");
        }
        for (op, then) in steps {
            if *then != Then::Deliver {
                println!("  after {op:?}: {then:?}");
            }
        }
        println!(
            "  {}",
            difference(
                Path::new(disk::ROOT),
                &outcome.debounced.tree,
                &outcome.disk
            )
        );
    }
}

//! Runs Notify's translation of FSEvents, and the full debouncer, on every short sequence of
//! operations, with a service that does anything it may.

use debouncer_check::{
    clock,
    daemon::{Daemon, Order, Policy, SEEN, Same, Translation},
    debouncer::Machine,
    disk,
    follower::Follower,
};
use notify::Event;
use notify_fuzz::{
    args::Args,
    follow::{describe, difference},
    ops::Op,
};
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_millis(100);

/// What the service does after an operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    Deliver,
    /// Deliver, and forget which flags were sent.
    Forget,
    /// Wait for the next operation.
    Hold,
}

struct Outcome {
    raw: bool,
    debounced: bool,
    /// Something that was known was created again.
    again: bool,
    log: Vec<String>,
}

fn run(
    policy: Policy,
    translation: Translation,
    start: &[(PathBuf, bool)],
    steps: &[(Op, Then)],
    logging: bool,
) -> Option<Outcome> {
    clock::reset();
    disk::reset(&[]);
    let root = Path::new(disk::ROOT);
    let mut daemon = Daemon::new(policy, translation);
    for (path, is_dir) in start {
        let op = if *is_dir {
            Op::Mkdir(path.clone())
        } else {
            Op::Write(path.clone())
        };
        assert!(daemon.apply(&op));
    }
    // The service saw these too, before Notify was watching.
    daemon.watch();
    if OLD.load(Relaxed) {
        daemon.forget();
    }

    let mut raw = Follower::new();
    let mut debounced = Follower::new();
    let mut machine = Machine::new(disk::Ids::default(), TIMEOUT, root);
    let mut log = vec![];
    let mut moved = vec![];
    let mut receive = |events: Vec<Event>, log: &mut Vec<String>, machine: &mut Machine<_>| {
        for event in events {
            if logging {
                log.push(format!("  {}", describe(root, &event)));
            }
            raw.follow(&event);
            machine.add_event(event);
            clock::advance(Duration::from_micros(1));
        }
    };
    for (op, then) in steps {
        if !daemon.apply(op) {
            return None;
        }
        if let Op::Rename(_, to) = op {
            moved.push(root.join(to));
        }
        if logging {
            log.push(format!("{op:?}, {then:?}"));
        }
        if *then != Then::Hold {
            receive(daemon.deliver(), &mut log, &mut machine);
        }
        if *then == Then::Forget {
            daemon.forget();
        }
    }
    receive(daemon.deliver(), &mut log, &mut machine);
    for _ in 0..4 {
        clock::advance(TIMEOUT);
        for event in machine.poll() {
            if logging {
                log.push(format!("  debounced {}", describe(root, &event.event)));
            }
            debounced.follow(&event.event);
        }
    }
    let tree = disk::list(root);
    let again = raw.again > 0;
    let (raw, debounced) = (raw.told(&moved), debounced.told(&moved));
    if logging {
        log.push(format!("raw: {}", difference(root, &raw, &tree)));
    }
    Some(Outcome {
        raw: raw == tree,
        debounced: debounced == tree,
        again,
        log,
    })
}

type Failure = (Vec<(PathBuf, bool)>, Vec<(Op, Then)>);

#[derive(Default)]
struct Totals {
    cases: u64,
    raw: u64,
    debounced: u64,
    again: u64,
    first: Option<Failure>,
    /// Those that only the debouncer got wrong.
    late: Vec<Failure>,
}

fn search(
    policy: Policy,
    translation: Translation,
    start: &[(PathBuf, bool)],
    ops: &[Op],
    length: usize,
    steps: &mut Vec<(Op, Then)>,
    totals: &mut Totals,
) {
    for op in ops {
        steps.push((op.clone(), Then::Deliver));
        if let Some(outcome) = run(policy, translation, start, steps, false) {
            totals.cases += 1;
            totals.again += u64::from(outcome.again);
            if outcome.raw && !outcome.debounced {
                totals.debounced += 1;
                totals.late.push((start.to_vec(), steps.clone()));
            }
            if !outcome.raw {
                totals.raw += 1;
                let size = |failure: &Failure| (failure.1.len(), failure.0.len());
                let failure = (start.to_vec(), steps.clone());
                if totals
                    .first
                    .as_ref()
                    .is_none_or(|first| size(&failure) < size(first))
                {
                    totals.first = Some(failure);
                }
            } else if steps.len() < length {
                for then in [Then::Deliver, Then::Forget, Then::Hold] {
                    steps.last_mut().unwrap().1 = then;
                    search(policy, translation, start, ops, length, steps, totals);
                }
            }
        }
        steps.pop();
    }
}

/// Whether what was there before the watch had been there for long.
static OLD: AtomicBool = AtomicBool::new(false);

fn main() {
    let mut args = Args::from_env();
    let length = args.value("--ops", 3);
    let show = args.flag("--show");
    let show_debounced = args.value("--show-debounced", 0);
    OLD.store(args.flag("--old"), Relaxed);
    args.finish();

    let paths: Vec<PathBuf> = ["a", "a/a", "a/b", "b", "b/a", "b/b"]
        .map(PathBuf::from)
        .into();
    let mut ops = vec![];
    for path in &paths {
        ops.extend([
            Op::Mkdir(path.clone()),
            Op::Write(path.clone()),
            Op::Remove(path.clone()),
        ]);
        for to in &paths {
            if !to.starts_with(path) && !path.starts_with(to) {
                ops.push(Op::Rename(path.clone(), to.clone()));
            }
        }
    }
    let entry = |path: &str, is_dir| (PathBuf::from(path), is_dir);
    let starts = [
        vec![],
        vec![entry("a", false)],
        vec![entry("a", true)],
        vec![entry("a", true), entry("a/a", false)],
        vec![entry("a", false), entry("b", false)],
        vec![entry("a", false), entry("b", true)],
    ];

    let seen = SEEN;
    let policies = [
        ("as seen on real Macs", seen),
        (
            "no merging",
            Policy {
                merge: Same::Nothing,
                ..seen
            },
        ),
        (
            "no repeated flags",
            Policy {
                repeat: Same::Nothing,
                ..seen
            },
        ),
        (
            "each by its first change",
            Policy {
                order: Order::First,
                ..seen
            },
        ),
        (
            "backwards",
            Policy {
                order: Order::Backwards,
                ..seen
            },
        ),
        ("only scan notices", Policy { scan: true, ..seen }),
        (
            "merges by path",
            Policy {
                merge: Same::Path,
                ..seen
            },
        ),
        (
            "repeats flags by path",
            Policy {
                repeat: Same::Path,
                ..seen
            },
        ),
        (
            "merges and repeats by path",
            Policy {
                merge: Same::Path,
                repeat: Same::Path,
                ..seen
            },
        ),
        (
            "by path, and by first change",
            Policy {
                merge: Same::Path,
                repeat: Same::Path,
                order: Order::First,
                ..seen
            },
        ),
        (
            "by path, and backwards",
            Policy {
                merge: Same::Path,
                repeat: Same::Path,
                order: Order::Backwards,
                ..seen
            },
        ),
    ];
    if show_debounced > 0 {
        let mut totals = Totals::default();
        for start in &starts {
            search(
                seen,
                Translation::Notify,
                start,
                &ops,
                length,
                &mut vec![],
                &mut totals,
            );
        }
        println!("{} wrong only after the debouncer", totals.late.len());
        totals
            .late
            .sort_by_key(|(start, steps)| (steps.len(), start.len()));
        for (start, steps) in totals.late.iter().take(show_debounced) {
            println!("\nBefore: {start:?}");
            for line in run(seen, Translation::Notify, start, steps, true)
                .unwrap()
                .log
            {
                println!("  {line}");
            }
        }
        return;
    }
    println!("Up to {length} operations. Wrong before the debouncer, and only after it:\n");
    println!(
        "{:<30} {:>9}  {:>17}  {:>17}  {:>13}",
        "service", "cases", "Notify", "existence checked", "created again"
    );
    let mut examples = vec![];
    for (name, policy) in policies {
        let [notify, checked] = [Translation::Notify, Translation::Checked].map(|translation| {
            let mut totals = Totals::default();
            std::thread::scope(|scope| {
                let threads: Vec<_> = starts
                    .iter()
                    .map(|start| {
                        let ops = &ops;
                        scope.spawn(move || {
                            let mut totals = Totals::default();
                            search(
                                policy,
                                translation,
                                start,
                                ops,
                                length,
                                &mut vec![],
                                &mut totals,
                            );
                            totals
                        })
                    })
                    .collect();
                for thread in threads {
                    let part = thread.join().unwrap();
                    totals.cases += part.cases;
                    totals.raw += part.raw;
                    totals.debounced += part.debounced;
                    totals.again += part.again;
                    totals.late.extend(part.late);
                    let size = |failure: &Failure| (failure.1.len(), failure.0.len());
                    if part.first.as_ref().is_some_and(|new| {
                        totals
                            .first
                            .as_ref()
                            .is_none_or(|old| size(new) < size(old))
                    }) {
                        totals.first = part.first;
                    }
                }
            });
            if let Some((start, steps)) = &totals.first {
                let outcome = run(policy, translation, start, steps, true).unwrap();
                examples.push((name, translation, start.clone(), outcome.log));
            }
            totals
        });
        println!(
            "{name:<30} {:>9}  {:>8} {:>8}  {:>8} {:>8}  {:>13}",
            notify.cases,
            notify.raw,
            notify.debounced,
            checked.raw,
            checked.debounced,
            notify.again
        );
    }
    if show {
        for (name, translation, start, log) in examples {
            println!("\n{name}, {translation:?}. Before: {start:?}");
            for line in log {
                println!("  {line}");
            }
        }
    }
}

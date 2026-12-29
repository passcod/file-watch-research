//! Real operations, real events: checks this platform's recommended watcher.

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use notify_debouncer_full::{DebounceEventResult, new_debouncer};
use notify_fuzz::{
    args::Args,
    follow::{Follower, Tree, describe, difference, list},
    ops::{Change, Mix, Op, generate, outside},
    rng::Rng,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread::sleep,
    time::{Duration, Instant},
};

struct Received {
    follower: Follower,
    events: Vec<Event>,
    errors: Vec<String>,
    last: Instant,
}

#[derive(Clone)]
struct Consumer(Arc<Mutex<Received>>);

impl Consumer {
    fn new(root: &Path) -> Self {
        Self(Arc::new(Mutex::new(Received {
            follower: Follower::new(root),
            events: vec![],
            errors: vec![],
            last: Instant::now(),
        })))
    }

    fn receive(&self, event: Event) {
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        let mut received = self.0.lock().unwrap();
        received.last = Instant::now();
        received.follower.follow(&event);
        received.events.push(event);
    }

    fn fail(&self, error: &notify::Error) {
        self.0.lock().unwrap().errors.push(format!("{error:?}"));
    }

    /// Waits until there was no event for `quiet`, and `path` was reported or 10 seconds passed.
    fn settle(&self, path: &Path, quiet: Duration) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            sleep(Duration::from_millis(5));
            let received = self.0.lock().unwrap();
            let reported = received
                .events
                .iter()
                .any(|event| event.paths.iter().any(|reported| reported == path));
            if received.last.elapsed() >= quiet && (reported || Instant::now() > deadline) {
                return reported;
            }
        }
    }
}

#[derive(Default)]
struct Totals {
    missing: u64,
    phantom: u64,
    blind: u64,
    silent: u64,
    rescans: u64,
    errors: u64,
    creates: u64,
    repeated_creates: u64,
}

fn main() {
    let mut args = Args::from_env();
    let runs: u64 = args.value("--runs", 200);
    let first_seed: u64 = args.value("--seed", 1);
    let count = args.value("--ops", 24);
    // The longest wait between two operations, in microseconds.
    let pace: u64 = args.value("--pace", 0);
    let mix = Mix {
        renames: !args.flag("--no-renames"),
        outside: args.flag("--outside"),
        pause: 0,
    };
    // Go through the full debouncer with this timeout in milliseconds, if not 0.
    let debounce = args.value("--debounce", 0);
    let default_quiet = if cfg!(target_os = "linux") { 40 } else { 200 };
    let quiet = args.value("--quiet", default_quiet) + 5 * debounce;
    let quiet = Duration::from_millis(quiet);
    let examples: usize = args.value("--show", 0);
    // Also show runs where a path was created twice, although it wasn't removed.
    let show_repeated = args.flag("--show-repeated");
    args.finish();

    let directory = std::env::temp_dir().join(format!("notify-fuzz-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let directory = fs::canonicalize(directory).unwrap();
    let mut totals = Totals::default();
    let mut shown = 0;

    for seed in first_seed..first_seed + runs {
        let root = directory.join(seed.to_string());
        fs::create_dir_all(&root).unwrap();
        let consumer = Consumer::new(&root);
        let watcher = watch(&root, &consumer, debounce);

        let mut rng = Rng::new(seed);
        let mut done: Vec<Op> = vec![];
        let mut moved: Vec<PathBuf> = vec![];
        for op in generate(&mut rng, count, mix) {
            if let Ok(changes) = op.apply(&root) {
                moved.extend(changes.iter().filter_map(Change::moved_directory).cloned());
                done.push(op);
            }
            if pace > 0 {
                sleep(Duration::from_micros(rng.below(pace)));
            }
        }
        let last = root.join("last");
        fs::write(&last, b"content").unwrap();
        if !consumer.settle(&last, quiet) {
            totals.silent += 1;
        }

        let disk = list(&root);
        let (followed, events, errors) = {
            let received = consumer.0.lock().unwrap();
            totals.rescans += u64::from(received.follower.rescans > 0);
            totals.errors += u64::from(!received.errors.is_empty());
            (
                received.follower.told(&moved),
                received.events.clone(),
                received.errors.clone(),
            )
        };
        let before = totals.repeated_creates;
        count_creates(&root, &events, &mut totals);
        let repeated = show_repeated && totals.repeated_creates > before;
        let missing = disk.difference(&followed).next().is_some();
        let phantom = followed.difference(&disk).next().is_some();
        totals.missing += u64::from(missing);
        totals.phantom += u64::from(phantom);

        // Now that it's quiet, is each directory still watched?
        let probes: Vec<PathBuf> = disk
            .iter()
            .filter(|path| path.is_dir())
            .map(|directory| directory.join("probe"))
            .collect();
        for probe in &probes {
            fs::write(probe, b"content").unwrap();
        }
        let blind: Vec<_> = probes
            .iter()
            .filter(|probe| !consumer.settle(probe, Duration::ZERO))
            .collect();
        totals.blind += u64::from(!blind.is_empty());

        if (missing || phantom || !blind.is_empty() || !errors.is_empty() || repeated)
            && shown < examples
        {
            shown += 1;
            println!("\nseed {seed}: {done:?}");
            for event in &events {
                println!("    {}", describe(&root, event));
            }
            println!("  {}", difference(&root, &followed, &disk));
            for error in errors {
                println!("  error: {error}");
            }
            for probe in blind {
                println!(
                    "  not watched any more: {}",
                    probe.parent().unwrap().display()
                );
            }
        }
        drop(watcher);
        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(outside(&root));
    }
    let _ = fs::remove_dir_all(&directory);

    println!(
        "\n{} {}, {runs} runs of up to {count} operations, up to {pace} us apart, {}, {}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        match (mix.renames, mix.outside) {
            (true, false) => "with renames",
            (false, false) => "no renames",
            (true, true) => "with renames and moves in and out",
            (false, true) => "with moves in and out, but no renames inside",
        },
        if debounce > 0 {
            format!("debounced by {debounce} ms")
        } else {
            "raw events".into()
        },
    );
    println!(
        "  runs where something was missing:      {}",
        totals.missing
    );
    println!(
        "  runs where something was left over:    {}",
        totals.phantom
    );
    println!("  runs which left a directory unwatched: {}", totals.blind);
    println!("  runs where the last file had no event: {}", totals.silent);
    println!(
        "  runs with a rescan notice:             {}",
        totals.rescans
    );
    println!("  runs with an error:                    {}", totals.errors);
    println!(
        "  creations reported again:              {} of {}",
        totals.repeated_creates, totals.creates
    );
}

fn watch(root: &Path, consumer: &Consumer, debounce: u64) -> Box<dyn std::any::Any> {
    let consumer = consumer.clone();
    if debounce > 0 {
        let timeout = Duration::from_millis(debounce);
        let mut debouncer =
            new_debouncer(
                timeout,
                None,
                move |result: DebounceEventResult| match result {
                    Ok(events) => events
                        .into_iter()
                        .for_each(|event| consumer.receive(event.event)),
                    Err(errors) => errors.iter().for_each(|error| consumer.fail(error)),
                },
            )
            .unwrap();
        debouncer.watch(root, RecursiveMode::Recursive).unwrap();
        return Box::new(debouncer);
    }
    let mut watcher = RecommendedWatcher::new(
        move |result: notify::Result<Event>| match result {
            Ok(event) => consumer.receive(event),
            Err(error) => consumer.fail(&error),
        },
        notify::Config::default(),
    )
    .unwrap();
    watcher.watch(root, RecursiveMode::Recursive).unwrap();
    Box::new(watcher)
}

/// Counts creations of paths which the events had already created.
fn count_creates(root: &Path, events: &[Event], totals: &mut Totals) {
    let mut known = Tree::new();
    for event in events {
        match (event.kind, event.paths.first()) {
            (EventKind::Create(_), Some(path)) if path != root => {
                totals.creates += 1;
                totals.repeated_creates += u64::from(!known.insert(path.clone()));
            }
            (EventKind::Remove(_) | EventKind::Modify(notify::event::ModifyKind::Name(_)), _) => {
                known.retain(|known| !event.paths.iter().any(|path| known.starts_with(path)));
            }
            _ => {}
        }
    }
}

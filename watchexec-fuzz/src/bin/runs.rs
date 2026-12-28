//! Runs the real Watchexec, changes files at random times, and checks that the last change gets a
//! run, and that runs are told about every change.
//!
//! The command reads a file as it starts, so what the last run read should be what is there in the
//! end. That's promised for `--on-busy-update=queue` and `restart`, but not for `do-nothing`.

use notify_fuzz::{args::Args, rng::Rng};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread::{scope, sleep},
    time::{Duration, Instant},
};

/// Reads the version, says what it was told, and takes some time.
const SCRIPT: &str = r#"
version=$(cat tree/version)
{ printf '%s start %s\n' "$$" "$version"; sed "s/^/$$ told /" "$WATCHEXEC_EVENTS_FILE"; } >>log
sleep "$1"
echo "$$ end" >>log
"#;

struct Outcome {
    runs: usize,
    /// The last run didn't see the last change.
    stale: bool,
    /// Files which no run was told about, though each was in a separate change.
    untold: usize,
    /// Files which only runs that were stopped were told about.
    only_stopped: usize,
    log: String,
}

fn starts(log: &Path) -> usize {
    let log = fs::read_to_string(log).unwrap_or_default();
    log.lines().filter(|line| line.contains(" start ")).count()
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > limit {
            return false;
        }
        sleep(Duration::from_micros(300));
    }
    true
}

fn run(watchexec: &Path, root: &Path, mode: &str, seed: u64, extra: Option<&str>) -> Outcome {
    let mut rng = Rng::new(seed);
    let _ = fs::remove_dir_all(root);
    fs::create_dir_all(root.join("tree")).unwrap();
    fs::write(root.join("tree/version"), "0").unwrap();
    let log = root.join("log");
    let duration = Duration::from_millis(*rng.pick(&[0, 20, 100, 250]));
    let debounce = *rng.pick(&["0ms", "10ms", "50ms"]);
    let mut child = Command::new(watchexec)
        .current_dir(root)
        .args([
            "--no-vcs-ignore",
            "--project-origin",
            "tree",
            "-w",
            "tree",
            "-q",
            "-n",
        ])
        .args(["--emit-events-to=file", "--debounce", debounce])
        .arg(format!("--on-busy-update={mode}"))
        .args(extra)
        .args(["--", "sh", "-c", SCRIPT, "sh"])
        .arg(format!("{}", duration.as_secs_f64()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // It runs the command once at first.
    assert!(
        wait_for(Duration::from_secs(20), || starts(&log) > 0),
        "it didn't start"
    );
    sleep(Duration::from_millis(100));

    let changes = 2 + rng.below(7);
    for number in 1..=changes {
        fs::write(root.join(format!("tree/file{number}")), "").unwrap();
        // In one step, so that the command never sees an empty file.
        fs::write(root.join("new"), number.to_string()).unwrap();
        fs::rename(root.join("new"), root.join("tree/version")).unwrap();
        match rng.below(4) {
            // Just after a run starts, or ends.
            0 | 1 => {
                let word = if rng.one_in(2) { " start " } else { " end" };
                let count = || fs::read_to_string(&log).unwrap().matches(word).count();
                let before = count();
                wait_for(Duration::from_millis(600), || count() > before);
                sleep(Duration::from_micros(rng.below(4000)));
            }
            2 => sleep(Duration::from_millis(rng.below(20))),
            _ => sleep(Duration::from_millis(rng.below(400))),
        }
    }
    // Until nothing new has started for a while.
    let mut last = (0, Instant::now());
    let quiet = duration + Duration::from_millis(700);
    while last.1.elapsed() < quiet {
        let now = starts(&log);
        if now != last.0 {
            last = (now, Instant::now());
        }
        sleep(Duration::from_millis(20));
    }
    Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    child.wait().unwrap();

    let log = fs::read_to_string(log).unwrap();
    let read = log
        .lines()
        .rev()
        .find_map(|line| line.split_once(" start "));
    let mut told = BTreeSet::new();
    let mut told_finished = BTreeSet::new();
    for line in log.lines() {
        let Some((pid, event)) = line.split_once(" told ") else {
            continue;
        };
        let Some((_, file)) = event.split_once("/tree/file") else {
            continue;
        };
        told.insert(file.to_owned());
        if log.lines().any(|line| line == format!("{pid} end")) {
            told_finished.insert(file.to_owned());
        }
    }
    let _ = fs::remove_dir_all(root);
    Outcome {
        runs: starts_in(&log),
        stale: read.is_none_or(|(_, version)| version != changes.to_string()),
        untold: changes as usize - told.len(),
        only_stopped: told.len() - told_finished.len(),
        log,
    }
}

fn starts_in(log: &str) -> usize {
    log.lines().filter(|line| line.contains(" start ")).count()
}

fn main() {
    let mut args = Args::from_env();
    let watchexec: PathBuf = args.value("--watchexec", "watchexec".into());
    let runs = args.value("--runs", 200u64);
    let first = args.value("--seed", 1u64);
    let jobs = args.value("--jobs", 8u64);
    let show = args.flag("--show");
    let modes = args.value("--mode", "queue,restart,do-nothing".to_owned());
    // Uses a Watchman server. Watchexec has to be built with that feature.
    let extra = args.flag("--watchman").then_some("--watchman");
    args.finish();
    let watchexec = watchexec.canonicalize().unwrap_or(watchexec);
    let base = std::env::temp_dir().join(format!("watchexec-fuzz-{}", std::process::id()));

    println!("{runs} runs of each mode");
    println!(
        "{:<12} {:>6}  {:>12}  {:>12}  {:>12}",
        "", "runs", "last missed", "files untold", "only stopped"
    );
    for mode in modes.split(',') {
        let next = AtomicU64::new(first);
        let outcomes: Vec<_> = scope(|scope| {
            let threads: Vec<_> = (0..jobs)
                .map(|job| {
                    let (next, watchexec, root) = (&next, &watchexec, base.join(job.to_string()));
                    scope.spawn(move || {
                        let mut outcomes = vec![];
                        loop {
                            let seed = next.fetch_add(1, Ordering::Relaxed);
                            if seed >= first + runs {
                                return outcomes;
                            }
                            outcomes.push((seed, run(watchexec, &root, mode, seed, extra)));
                        }
                    })
                })
                .collect();
            threads
                .into_iter()
                .flat_map(|thread| thread.join().unwrap())
                .collect()
        });
        let sum = |of: fn(&Outcome) -> usize| outcomes.iter().map(|(_, o)| of(o)).sum::<usize>();
        println!(
            "{mode:<12} {:>6}  {:>12}  {:>12}  {:>12}",
            sum(|o| o.runs),
            sum(|o| usize::from(o.stale)),
            sum(|o| o.untold),
            sum(|o| o.only_stopped),
        );
        if show
            && let Some((seed, outcome)) = outcomes
                .iter()
                .find(|(_, o)| o.stale || mode != "do-nothing" && o.untold + o.only_stopped > 0)
        {
            println!("seed {seed}:\n{}", outcome.log);
        }
    }
    let _ = fs::remove_dir_all(base);
}

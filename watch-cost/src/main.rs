//! What watching costs, for this process, for the kernel, and for the programs that write.
//!
//!     watch-cost BACKEND DIRECTORY SCRATCH [REPEATS]
//!
//! DIRECTORY gets watched, SCRATCH is one next to it on the same filesystem that isn't. Prints one line of
//! JSON. Needs root for the kernel's memory, and a machine where nothing else runs.
use notify::{Config, Event, EventKindMask, INotifyWatcher, NullWatcher, RecursiveMode, Watcher};
#[cfg(feature = "fanotify")]
use notify::{FanotifyWatcher, WholeFanotifyWatcher};
#[cfg(feature = "fanotify")]
mod split;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    fmt::Write,
    fs,
    path::Path,
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicI64, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

struct Counting;
static LIVE: AtomicI64 = AtomicI64::new(0);
static PEAK: AtomicI64 = AtomicI64::new(0);
fn count(size: i64) {
    let live = LIVE.fetch_add(size, SeqCst) + size;
    PEAK.fetch_max(live, SeqCst);
}
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // As malloc rounds it, with its 8 bytes of head.
        count((layout.size() as i64 + 8 + 15) / 16 * 16);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-((layout.size() as i64 + 8 + 15) / 16 * 16));
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

fn field(path: &str, name: &str) -> i64 {
    let text = fs::read_to_string(path).unwrap();
    let line = text.lines().find(|line| line.starts_with(name)).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}
/// KB, after everything that isn't needed is gone.
fn slab() -> i64 {
    for _ in 0..3 {
        unsafe { libc::sync() };
        fs::write("/proc/sys/vm/drop_caches", "3").unwrap();
        std::thread::sleep(Duration::from_millis(300));
    }
    field("/proc/meminfo", "Slab:")
}
/// Active objects, by the name of the cache.
fn objects(cache: &str) -> i64 {
    fs::read_to_string("/proc/slabinfo").map_or(0, |text| {
        let line = text.lines().find(|line| line.split(' ').next() == Some(cache));
        line.map_or(0, |line| line.split_whitespace().nth(1).unwrap().parse().unwrap())
    })
}
fn resident() -> i64 {
    unsafe { libc::malloc_trim(0) };
    field("/proc/self/status", "RssAnon:")
}
/// The process that does the privileged part, if there is one.
static HELPER: AtomicUsize = AtomicUsize::new(0);
fn helper_cpu() -> f64 {
    let threads = fs::read_dir(format!("/proc/{}/task", HELPER.load(SeqCst)));
    let ns = threads.into_iter().flatten().flatten().map(|thread| {
        let text = fs::read_to_string(thread.path().join("schedstat")).unwrap_or_default();
        text.split(' ').next().and_then(|ns| ns.parse::<f64>().ok()).unwrap_or(0.0)
    });
    ns.sum::<f64>() / 1e6
}
fn cpu() -> f64 {
    helper_cpu()
        + unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        let ms = |t: libc::timeval| t.tv_sec as f64 * 1e3 + t.tv_usec as f64 / 1e3;
        ms(usage.ru_utime) + ms(usage.ru_stime)
    }
}

static EVENTS: AtomicUsize = AtomicUsize::new(0);
static PROBLEMS: AtomicUsize = AtomicUsize::new(0);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

fn settle() {
    let mut last = usize::MAX;
    while last != EVENTS.load(SeqCst) {
        last = EVENTS.load(SeqCst);
        std::thread::sleep(Duration::from_millis(200));
    }
}
fn median(mut all: Vec<f64>) -> f64 {
    all.sort_by(f64::total_cmp);
    all[all.len() / 2]
}

fn run<W: Watcher>(name: &str, root: &Path, scratch: &Path, repeats: usize) {
    let mut out = format!("{{\"backend\": \"{name}\"");
    let new = || {
        let handler = |result: notify::Result<Event>| {
            if result.is_ok_and(|event| !event.need_rescan()) {
                EVENTS.fetch_add(1, SeqCst);
            } else {
                PROBLEMS.fetch_add(1, SeqCst);
            }
            *LAST.lock().unwrap() = Some(Instant::now());
        };
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        W::new(handler, config).unwrap()
    };
    // The heap of what is needed once.
    drop(new());
    let caches = ["ext4_inode_cache", "dentry"];
    let before = (LIVE.load(SeqCst), resident(), slab(), caches.map(objects));
    PEAK.store(LIVE.load(SeqCst), SeqCst);
    let mut watcher = new();
    let time = Instant::now();
    watcher.watch(root, RecursiveMode::Recursive).unwrap();
    let cold = time.elapsed().as_secs_f64() * 1e3;
    let peak = PEAK.load(SeqCst) - before.0;
    let after = (LIVE.load(SeqCst), resident(), slab(), caches.map(objects));
    write!(
        out,
        ", \"start_cold_ms\": {cold:.1}, \"heap_kb\": {}, \"peak_heap_kb\": {}, \"resident_kb\": {}, \"kernel_kb\": {}, \"inodes\": {}, \"dentries\": {}",
        (after.0 - before.0) / 1024,
        peak / 1024,
        after.1 - before.1,
        after.2 - before.2,
        after.3[0] - before.3[0],
        after.3[1] - before.3[1],
    )
    .unwrap();
    if HELPER.load(SeqCst) != 0 {
        let kb = field(&format!("/proc/{}/status", HELPER.load(SeqCst)), "RssAnon:");
        write!(out, ", \"helper_resident_kb\": {kb}").unwrap();
    }
    drop(watcher);
    let starts = (0..repeats).map(|_| {
        let mut watcher = new();
        let (time, before) = (Instant::now(), cpu());
        watcher.watch(root, RecursiveMode::Recursive).unwrap();
        let took = time.elapsed().as_secs_f64() * 1e3;
        let _ = before;
        drop(watcher);
        std::thread::sleep(Duration::from_millis(100));
        took
    });
    write!(out, ", \"start_ms\": {:.1}", median(starts.collect())).unwrap();

    let mut watcher = new();
    watcher.watch(root, RecursiveMode::Recursive).unwrap();
    settle();
    let own = std::env::current_exe().unwrap();
    for (label, place, work) in [
        ("write", root, "write"),
        ("folders", root, "folders"),
        ("elsewhere", scratch, "write"),
    ] {
        let mut all = [vec![], vec![], vec![]];
        let mut events = 0;
        for _ in 0..repeats {
            settle();
            let (n, before) = (EVENTS.load(SeqCst), cpu());
            let output = Command::new(&own).args(["work", work]).arg(place).output().unwrap();
            let end = Instant::now();
            settle();
            let last = LAST.lock().unwrap().map_or(0.0, |last| {
                last.saturating_duration_since(end).as_secs_f64() * 1e3
            });
            events = EVENTS.load(SeqCst) - n;
            let took: f64 = String::from_utf8(output.stdout).unwrap().trim().parse().unwrap();
            for (all, value) in all.iter_mut().zip([took, cpu() - before, last]) {
                all.push(value);
            }
        }
        let [took, used, last] = all.map(median);
        write!(out, ", \"{label}_ms\": {took:.1}, \"{label}_cpu_ms\": {used:.1}, \"{label}_behind_ms\": {last:.1}, \"{label}_events\": {events}").unwrap();
    }
    // One write at a time.
    let file = root.join("g0/directory0/one");
    let mut waits = vec![];
    for _ in 0..if name == "none" { 0 } else { 300 } {
        std::thread::sleep(Duration::from_millis(3));
        let n = EVENTS.load(SeqCst);
        let time = Instant::now();
        fs::write(&file, b"x").unwrap();
        while EVENTS.load(SeqCst) == n && time.elapsed().as_secs() < 5 {}
        waits.push(time.elapsed().as_secs_f64() * 1e6);
    }
    let _ = fs::remove_file(&file);
    settle();
    // A directory with 1,000 in it.
    let mut renames = vec![];
    for (from, to) in [("g0", "moved"), ("moved", "g0")].repeat(if waits.is_empty() { 0 } else { 5 }) {
        settle();
        let n = EVENTS.load(SeqCst);
        let time = Instant::now();
        fs::rename(root.join(from), root.join(to)).unwrap();
        while EVENTS.load(SeqCst) == n && time.elapsed().as_secs() < 5 {}
        renames.push(time.elapsed().as_secs_f64() * 1e6);
    }
    if !waits.is_empty() {
        write!(out, ", \"one_us\": {:.0}, \"rename_us\": {:.0}", median(waits), median(renames)).unwrap();
    }
    println!("{out}, \"problems\": {}}}", PROBLEMS.load(SeqCst));
}

/// In a process of its own, like the programs whose files are watched.
fn work(kind: &str, root: &Path) {
    let place = root.join("work");
    fs::create_dir_all(&place).unwrap();
    let time = Instant::now();
    if kind == "write" {
        for dir in 0..100 {
            fs::create_dir(place.join(format!("d{dir}"))).unwrap();
        }
        for index in 0..20_000 {
            fs::write(place.join(format!("d{}/file{index}", index % 100)), b"text").unwrap();
        }
    } else {
        for a in 0..50 {
            for b in 0..100 {
                fs::create_dir_all(place.join(format!("a{a}/b{b}"))).unwrap();
            }
        }
    }
    fs::remove_dir_all(&place).unwrap();
    println!("{}", time.elapsed().as_secs_f64() * 1e3);
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    if args[1] == "work" {
        return work(&args[2], Path::new(&args[3]));
    }
    #[cfg(feature = "fanotify")]
    if args[1] == "helper" {
        return split::helper();
    }
    let (root, scratch) = (Path::new(&args[2]), Path::new(&args[3]));
    fs::create_dir_all(scratch).unwrap();
    if !root.exists() {
        for group in 0..50 {
            for dir in 0..1000 {
                let path = root.join(format!("g{group}/directory{dir}"));
                fs::create_dir_all(&path).unwrap();
                for file in 0..4 {
                    fs::write(path.join(format!("file{file}.txt")), b"").unwrap();
                }
            }
        }
    }
    let repeats = args.get(4).map_or(5, |n| n.parse().unwrap());
    let name = args[1].as_str();
    match name {
        "none" => run::<NullWatcher>(name, root, scratch, repeats),
        #[cfg(feature = "fanotify")]
        "fanotify" => run::<FanotifyWatcher>(name, root, scratch, repeats),
        #[cfg(feature = "fanotify")]
        "fanotify-whole" => run::<WholeFanotifyWatcher>(name, root, scratch, repeats),
        #[cfg(feature = "fanotify")]
        "fanotify-split" => run::<split::SplitWatcher>(name, root, scratch, repeats),
        #[cfg(feature = "fanotify")]
        "fanotify-handed" => run::<split::HandedWatcher>(name, root, scratch, repeats),
        _ => run::<INotifyWatcher>(name, root, scratch, repeats),
    }
}

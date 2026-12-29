// How much memory each watch takes: bench DIRECTORY COUNT creates the tree if it does not exist.
use std::{alloc::{GlobalAlloc, Layout, System}, fs, path::*, sync::atomic::{AtomicUsize, Ordering::Relaxed}, time::Instant};
use notify::*;
struct A; static LIVE: AtomicUsize = AtomicUsize::new(0); static PEAK: AtomicUsize = AtomicUsize::new(0); static N: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for A {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { N.fetch_add(1, Relaxed); PEAK.fetch_max(LIVE.fetch_add(l.size(), Relaxed) + l.size(), Relaxed); unsafe { System.alloc(l) } }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { LIVE.fetch_sub(l.size(), Relaxed); unsafe { System.dealloc(p, l) } }
}
#[global_allocator] static G: A = A;
fn rss() -> usize { fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmRSS")).unwrap().split_whitespace().nth(1).unwrap().parse().unwrap() }
fn main() {
    let root = PathBuf::from(std::env::args().nth(1).unwrap()); let n: usize = std::env::args().nth(2).unwrap().parse().unwrap();
    if !root.exists() { for i in 0..n { fs::create_dir_all(root.join(format!("packages/some-package-{}/node_modules/dep-{i}", i / 100))).unwrap(); } }
    let mut dirs = vec![root.clone()]; let mut total = 0; let mut len = 0;
    while let Some(d) = dirs.pop() { total += 1; len += d.as_os_str().len(); for e in fs::read_dir(d).unwrap() { dirs.push(e.unwrap().path()); } } drop(dirs);
    let cfg = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut w = INotifyWatcher::new(|_| {}, cfg).unwrap();
    let (l0, n0, r0) = (LIVE.load(Relaxed), N.load(Relaxed), rss()); PEAK.store(l0, Relaxed); let t = Instant::now();
    w.watch(&root, RecursiveMode::Recursive).unwrap(); let t1 = t.elapsed();
    let live = LIVE.load(Relaxed) - l0;
    println!("{total} dirs, mean path {} bytes: {} bytes/watch live, peak {}, {:.1} allocs/watch, rss +{} KB, watch {:.0?}", len / total, live / total, (PEAK.load(Relaxed) - l0) / total, (N.load(Relaxed) - n0) as f64 / total as f64, rss() - r0, t1);
    let t = Instant::now(); let sub = root.join("packages/some-package-3"); fs::rename(&sub, root.join("packages/moved")).unwrap(); fs::rename(root.join("packages/moved"), &sub).unwrap();
    w.watched_paths().unwrap(); std::thread::sleep(std::time::Duration::from_millis(100)); let _ = t;
    let t = Instant::now(); w.unwatch(&root).unwrap(); println!("  unwatch {:.0?}, left {} bytes", t.elapsed(), LIVE.load(Relaxed) as isize - l0 as isize);
}

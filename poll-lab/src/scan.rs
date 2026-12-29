//! Cheaper ways to scan a tree again.

use std::{
    collections::HashMap,
    ffi::{CStr, CString},
    mem::MaybeUninit,
    os::unix::ffi::OsStrExt,
    path::Path,
    sync::atomic::{AtomicU64, AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// What has to change for a file to be reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Stamp {
    pub mode: u32,
    pub inode: u64,
    pub size: i64,
    pub mtime: i128,
    pub ctime: i128,
}

#[derive(Debug, Default)]
pub struct Dir {
    pub path: CString,
    stamp: Stamp,
    /// The names can't be trusted if the directory changed too shortly before it was read.
    racy: bool,
    pub entries: HashMap<CString, Stamp>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Names {
    /// Read every directory again.
    Read,
    /// Only read those with another time than before.
    Skip,
}

#[derive(Debug, Default)]
pub struct Counts {
    pub reads: usize,
    pub stats: usize,
    pub changes: usize,
}

fn nanos(seconds: i64, nanos: i64) -> i128 {
    i128::from(seconds) * 1_000_000_000 + i128::from(nanos)
}

fn stat_at(fd: i32, name: &CStr) -> Option<Stamp> {
    let mut stat = MaybeUninit::<libc::stat>::uninit();
    let stat = unsafe {
        if libc::fstatat(fd, name.as_ptr(), stat.as_mut_ptr(), libc::AT_SYMLINK_NOFOLLOW) != 0 {
            return None;
        }
        stat.assume_init()
    };
    Some(Stamp {
        mode: stat.st_mode as u32,
        inode: stat.st_ino as u64,
        size: stat.st_size as i64,
        mtime: nanos(stat.st_mtime as i64, stat.st_mtime_nsec as i64),
        ctime: nanos(stat.st_ctime as i64, stat.st_ctime_nsec as i64),
    })
}

fn is_dir(stamp: &Stamp) -> bool {
    stamp.mode & libc::S_IFMT as u32 == libc::S_IFDIR as u32
}

pub fn child(path: &CStr, name: &CStr) -> CString {
    let mut bytes = path.to_bytes().to_vec();
    bytes.push(b'/');
    bytes.extend(name.to_bytes());
    CString::new(bytes).unwrap()
}

/// How long after a change, in milliseconds, a directory might change again without a new time.
pub static RACY: AtomicU64 = AtomicU64::new(2000);

impl Dir {
    pub fn new(path: &Path) -> Self {
        Self {
            path: CString::new(path.as_os_str().as_bytes()).unwrap(),
            racy: true,
            ..Default::default()
        }
    }

    /// Looks at this directory again. Returns the new directories in it, and what it cost.
    pub fn scan(&mut self, names: Names) -> (Vec<CString>, Counts) {
        let mut counts = Counts::default();
        let mut new = vec![];
        let fd = unsafe { libc::open(self.path.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC) };
        if fd < 0 {
            counts.changes += self.entries.len();
            self.entries.clear();
            return (new, counts);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i128;
        let stamp = stat_at(fd, c".").unwrap_or_default();
        counts.stats += 1;
        if names == Names::Read || self.racy || stamp != self.stamp {
            counts.reads += 1;
            self.racy = now - stamp.ctime < i128::from(RACY.load(Ordering::Relaxed)) * 1_000_000;
            self.stamp = stamp;
            let mut seen = HashMap::with_capacity(self.entries.len());
            unsafe {
                let stream = libc::fdopendir(libc::dup(fd));
                libc::rewinddir(stream);
                loop {
                    let entry = libc::readdir(stream);
                    if entry.is_null() {
                        break;
                    }
                    let name = CStr::from_ptr((*entry).d_name.as_ptr());
                    if name != c"." && name != c".." {
                        let old = self.entries.remove(name);
                        seen.insert(name.to_owned(), old.unwrap_or_default());
                    }
                }
                libc::closedir(stream);
            }
            counts.changes += self.entries.len();
            self.entries = seen;
        }
        self.entries.retain(|name, old| {
            counts.stats += 1;
            let Some(stamp) = stat_at(fd, name) else {
                counts.changes += 1;
                return false;
            };
            if is_dir(&stamp) {
                if old.inode != stamp.inode || !is_dir(old) {
                    counts.changes += 1;
                    new.push(child(&self.path, name));
                }
            } else if stamp != *old {
                counts.changes += 1;
            }
            *old = stamp;
            true
        });
        unsafe { libc::close(fd) };
        (new, counts)
    }
}

/// A tree of directories.
pub struct Tree {
    pub dirs: Vec<Dir>,
}

impl Tree {
    pub fn new(root: &Path) -> Self {
        let mut tree = Self { dirs: vec![Dir::new(root)] };
        tree.scan(Names::Read, 1);
        tree
    }

    pub fn scan(&mut self, names: Names, threads: usize) -> Counts {
        let mut total = Counts::default();
        let mut todo = std::mem::take(&mut self.dirs);
        while !todo.is_empty() {
            let new = scan_all(&mut todo, names, threads, &mut total);
            self.dirs.append(&mut todo);
            // A new directory can have the path of an old one.
            if !new.is_empty() {
                let paths: std::collections::HashSet<_> = new.iter().collect();
                self.dirs.retain(|dir| !paths.contains(&dir.path));
            }
            todo = new
                .into_iter()
                .map(|path| Dir { path, racy: true, ..Default::default() })
                .collect();
        }
        if total.changes > 0 {
            self.dirs.retain(|dir| unsafe {
                let mut stat = MaybeUninit::<libc::stat>::uninit();
                libc::lstat(dir.path.as_ptr(), stat.as_mut_ptr()) == 0
                    && stat.assume_init().st_mode & libc::S_IFMT == libc::S_IFDIR
            });
        }
        total
    }
}

/// Scans some directories, on several threads.
pub fn scan_all(dirs: &mut [Dir], names: Names, threads: usize, total: &mut Counts) -> Vec<CString> {
    let next = AtomicUsize::new(0);
    let chunk = 32;
    let chunks: Vec<_> = dirs.chunks_mut(chunk).map(std::sync::Mutex::new).collect();
    let results = std::thread::scope(|scope| {
        let work = || {
            let mut new = vec![];
            let mut counts = Counts::default();
            while let Some(chunk) = chunks.get(next.fetch_add(1, Ordering::Relaxed)) {
                for dir in chunk.lock().unwrap().iter_mut() {
                    let (more, cost) = dir.scan(names);
                    new.extend(more);
                    counts.reads += cost.reads;
                    counts.stats += cost.stats;
                    counts.changes += cost.changes;
                }
            }
            (new, counts)
        };
        if threads == 1 {
            return vec![work()];
        }
        let handles: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        handles.into_iter().map(|handle| handle.join().unwrap()).collect()
    });
    let mut all = vec![];
    for (new, counts) in results {
        all.extend(new);
        total.reads += counts.reads;
        total.stats += counts.stats;
        total.changes += counts.changes;
    }
    all
}

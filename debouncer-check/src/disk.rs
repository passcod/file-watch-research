//! A disk in memory, one for each thread.

use crate::debouncer::FileIdCache;
use file_id::FileId;
use notify::RecursiveMode;
use notify_fuzz::{
    follow::Tree,
    ops::{Change, Op},
};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub const ROOT: &str = "/r";

#[derive(Clone, Copy)]
struct Entry {
    id: u64,
    is_dir: bool,
}

#[derive(Default)]
struct Disk {
    entries: BTreeMap<PathBuf, Entry>,
    next_id: u64,
}

/// Whether a rename may replace something.
pub static MAY_REPLACE: AtomicBool = AtomicBool::new(true);

thread_local! {
    static DISK: RefCell<Disk> = RefCell::default();
}

pub fn exists(path: &Path) -> bool {
    path == Path::new(ROOT) || DISK.with_borrow(|disk| disk.entries.contains_key(path))
}

/// The number that identifies what is at `path`.
pub fn id(path: &Path) -> Option<u64> {
    DISK.with_borrow(|disk| Some(disk.entries.get(path)?.id))
}

/// Everything below `directory`.
pub fn list(directory: &Path) -> Tree {
    DISK.with_borrow(|disk| {
        disk.below(directory)
            .filter(|path| *path != directory)
            .cloned()
            .collect()
    })
}

/// Replaces what is on the disk. The entries are relative to the root.
pub fn reset(entries: &[(PathBuf, bool)]) {
    DISK.with_borrow_mut(|disk| {
        *disk = Disk::default();
        for (path, is_dir) in entries {
            disk.create(Path::new(ROOT).join(path), *is_dir);
        }
    });
}

/// Does an operation, or returns `None` if it isn't possible, or changes nothing.
pub fn apply(op: &Op) -> Option<Vec<Change>> {
    DISK.with_borrow_mut(|disk| disk.apply(op))
}

impl Disk {
    fn below(&self, path: &Path) -> impl Iterator<Item = &PathBuf> {
        self.entries
            .range(path.to_owned()..)
            .map(|(path, _)| path)
            .take_while(move |entry| entry.starts_with(path))
    }

    fn create(&mut self, path: PathBuf, is_dir: bool) {
        self.next_id += 1;
        self.entries.insert(
            path,
            Entry {
                id: self.next_id,
                is_dir,
            },
        );
    }

    fn has_parent(&self, path: &Path) -> bool {
        let parent = path.parent().unwrap();
        parent == Path::new(ROOT) || self.entries.get(parent).is_some_and(|entry| entry.is_dir)
    }

    fn apply(&mut self, op: &Op) -> Option<Vec<Change>> {
        let absolute = |path: &PathBuf| Path::new(ROOT).join(path);
        match op {
            Op::Mkdir(path) => {
                let path = absolute(path);
                if self.entries.contains_key(&path) || !self.has_parent(&path) {
                    return None;
                }
                self.create(path.clone(), true);
                Some(vec![Change::Created { path, is_dir: true }])
            }
            Op::Write(path) => {
                let path = absolute(path);
                let written = Change::Written { path: path.clone() };
                match self.entries.get(&path) {
                    Some(entry) if entry.is_dir => None,
                    Some(_) => Some(vec![written]),
                    None if !self.has_parent(&path) => None,
                    None => {
                        self.create(path.clone(), false);
                        Some(vec![
                            Change::Created {
                                path,
                                is_dir: false,
                            },
                            written,
                        ])
                    }
                }
            }
            Op::Remove(path) => {
                let removed: Vec<_> = self.below(&absolute(path)).cloned().collect();
                let changes = removed.into_iter().rev().map(|path| {
                    let is_dir = self.entries.remove(&path).unwrap().is_dir;
                    Change::Removed { path, is_dir }
                });
                Some(changes.collect::<Vec<_>>()).filter(|changes| !changes.is_empty())
            }
            Op::Rename(from, to) => {
                let (from, to) = (absolute(from), absolute(to));
                if from.starts_with(&to) || to.starts_with(&from) || !self.has_parent(&to) {
                    return None;
                }
                let is_dir = self.entries.get(&from)?.is_dir;
                let replaced = self.entries.get(&to).map(|entry| entry.is_dir);
                if replaced.is_some() && !MAY_REPLACE.load(Ordering::Relaxed) {
                    return None;
                }
                // Only a file replaces a file, and only a directory an empty directory.
                if replaced.is_some_and(|replaced| replaced != is_dir)
                    || self.below(&to).count() > 1
                {
                    return None;
                }
                self.entries.remove(&to);
                let moved: Vec<_> = self.below(&from).cloned().collect();
                for path in moved {
                    let entry = self.entries.remove(&path).unwrap();
                    let below = path.strip_prefix(&from).unwrap();
                    self.entries
                        .insert(to.components().chain(below.components()).collect(), entry);
                }
                Some(vec![Change::Renamed {
                    from,
                    to,
                    is_dir,
                    replaced: replaced.is_some(),
                }])
            }
            Op::MoveOut(_) | Op::MoveIn(_) | Op::Pause(_) => None,
        }
    }
}

/// Like the debouncer's `FileIdMap`, but it reads this disk.
#[derive(Default)]
pub struct Ids(HashMap<PathBuf, FileId>);

impl FileIdCache for Ids {
    fn cached_file_id(&self, path: &Path) -> Option<impl AsRef<FileId>> {
        self.0.get(path)
    }

    fn add_path(&mut self, path: &Path, _: RecursiveMode) {
        self.add_single_path(path);
        for path in list(path) {
            self.add_single_path(&path);
        }
    }

    fn add_single_path(&mut self, path: &Path) {
        if let Some(id) = DISK.with_borrow(|disk| Some(disk.entries.get(path)?.id)) {
            self.0.insert(path.to_owned(), FileId::new_inode(1, id));
        }
    }

    fn remove_path(&mut self, path: &Path) {
        self.0.retain(|known, _| !known.starts_with(path));
    }
}

//! What really happened, and what the program was told.

use crate::schedule::{Fault, Point};
use notify::{Event, EventKind, event::ModifyKind};
use notify_fuzz::{
    follow::{Follower, Tree, describe, list},
    ops::{Change, Op, outside},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// What is done to the disk, or to the watcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Disk(Op),
    /// Watch a path, recursively or not.
    Watch(PathBuf, bool),
    Unwatch(PathBuf),
}

pub enum Entry {
    Did(usize, Point),
    Told(Event),
    Error(String),
    Failed(Fault),
    /// From Notify's log.
    Trace(String),
}

/// Whether the program lists a directory again when it's said to be modified.
pub static RELIST: AtomicBool = AtomicBool::new(false);

/// A program that does what the contract asks: it looks at what is there, whatever the event says.
#[derive(Clone)]
pub struct Looker {
    root: PathBuf,
    tree: Tree,
    /// Only known because a directory was read that was said to be created.
    read: Tree,
}

impl Looker {
    fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            tree: list(root),
            read: Tree::new(),
        }
    }

    fn follow(&mut self, event: &Event) {
        if event.need_rescan() {
            *self = Self::new(&self.root);
            return;
        }
        let appears =
            event.kind.is_create() || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)));
        for path in &event.paths {
            let Ok(metadata) = std::fs::symlink_metadata(path) else {
                self.tree.retain(|known| !known.starts_with(path));
                self.read.retain(|known| !known.starts_with(path));
                continue;
            };
            if !path.starts_with(&self.root) {
                continue;
            }
            if metadata.is_dir() && !appears && RELIST.load(Ordering::Relaxed) {
                // Something in it changed. What is found has to be reported, but what's gone is gone.
                let is_gone = |known: &PathBuf| {
                    known.starts_with(path) && std::fs::symlink_metadata(known).is_err()
                };
                self.tree.retain(|known| !is_gone(known));
                self.read.retain(|known| !is_gone(known));
            }
            if path == &self.root {
                continue;
            }
            self.read.remove(path);
            let new = self.tree.insert(path.clone());
            if metadata.is_dir() && (appears || new) {
                let now = list(path);
                let below = |known: &PathBuf| known != path && known.starts_with(path);
                self.tree
                    .retain(|known| !below(known) || now.contains(known));
                self.read
                    .retain(|known| !below(known) || now.contains(known));
                for path in now {
                    if self.tree.insert(path.clone()) && event.kind.is_create() {
                        self.read.insert(path);
                    }
                }
            } else if !metadata.is_dir() {
                self.tree
                    .retain(|known| known == path || !known.starts_with(path));
            }
        }
    }

    fn told(&self, moved: &[PathBuf]) -> Tree {
        let excused = |path: &Path| {
            moved
                .iter()
                .any(|moved| path != moved && path.starts_with(moved))
        };
        self.tree
            .iter()
            .filter(|path| !self.read.contains(*path) || excused(path))
            .cloned()
            .collect()
    }
}

pub struct World {
    /// Everything happens in here.
    pub base: PathBuf,
    /// The watched path which stays watched, and which is checked.
    pub root: PathBuf,
    pub actions: Vec<Action>,
    pub done: usize,
    pub log: Vec<Entry>,
    /// Reads the disk when it gets an event.
    pub prompt: Looker,
    begin: Looker,
    /// Believes what the events say.
    trusting: Follower,
    pub moved: Vec<PathBuf>,
    /// When each file was last written, as an index of the log.
    written: BTreeMap<PathBuf, usize>,
    /// Every path that ever was.
    pub ever: Tree,
    pub refused: Vec<PathBuf>,
    known: Tree,
    pub again: Vec<PathBuf>,
}

impl World {
    pub fn new(base: &Path, root: &Path, actions: Vec<Action>) -> Self {
        let looker = Looker::new(root);
        Self {
            base: base.to_owned(),
            root: root.to_owned(),
            actions,
            done: 0,
            log: vec![],
            begin: looker.clone(),
            known: looker.tree.clone(),
            prompt: looker,
            trusting: Follower::new(root),
            moved: vec![],
            written: BTreeMap::new(),
            ever: list(base),
            refused: vec![],
            again: vec![],
        }
    }

    fn only_disk(&self) -> bool {
        self.actions
            .iter()
            .all(|action| matches!(action, Action::Disk(_)))
    }

    pub fn is_done(&self) -> bool {
        self.done == self.actions.len()
    }

    /// Whether the next action can happen at any time, on any thread.
    pub fn next_is_free(&self) -> bool {
        matches!(self.actions.get(self.done), Some(Action::Disk(_)))
    }

    pub fn next(&mut self, point: Point) {
        self.log.push(Entry::Did(self.done, point));
        let Action::Disk(op) = &self.actions[self.done] else {
            unreachable!()
        };
        self.done += 1;
        let now = self.log.len();
        #[cfg(feature = "kqueue")]
        kqueue::before();
        let changes = op.apply(&self.base).expect("only possible operations");
        #[cfg(feature = "kqueue")]
        kqueue::after(&written_inodes(&changes));
        for change in changes {
            self.moved.extend(change.moved_directory().cloned());
            match change {
                Change::Created { .. } => {}
                Change::Written { path } => {
                    self.written.insert(path, now);
                }
                Change::Removed { path, .. } | Change::MovedOut { path, .. } => {
                    self.written
                        .retain(|written, _| !written.starts_with(&path));
                }
                Change::Renamed { from, to, .. } => {
                    self.written.retain(|written, _| !written.starts_with(&to));
                    let gone: Vec<_> = self
                        .written
                        .keys()
                        .filter(|written| written.starts_with(&from))
                        .cloned()
                        .collect();
                    for path in gone {
                        let when = self.written.remove(&path).unwrap();
                        let rest = path.strip_prefix(&from).unwrap();
                        let path = if rest.as_os_str().is_empty() {
                            to.clone()
                        } else {
                            to.join(rest)
                        };
                        self.written.insert(path, when);
                    }
                }
                Change::MovedIn { path, .. } => {
                    self.written
                        .retain(|written, _| !written.starts_with(&path));
                }
            }
        }
        self.ever.extend(list(&self.base));
    }

    pub fn told(&mut self, event: Event) {
        self.prompt.follow(&event);
        self.trusting.follow(&event);
        // Creations of what was reported before.
        if event.need_rescan() {
            self.known.clear();
        } else if let EventKind::Create(_) = event.kind {
            if !self.known.insert(event.paths[0].clone()) {
                self.again.push(event.paths[0].clone());
            }
        } else if event.kind.is_remove()
            || matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)))
        {
            for path in &event.paths {
                self.known.retain(|known| !known.starts_with(path));
            }
        }
        self.log.push(Entry::Told(event));
    }

    /// The program has begun to watch `path` as well, and reads it.
    pub fn watches(&mut self, path: &Path) {
        if !path.starts_with(&self.root) || !path.exists() {
            return;
        }
        let mut found = list(path);
        if path != self.root {
            found.insert(path.to_owned());
        }
        for looker in [&mut self.prompt, &mut self.begin] {
            looker.read.retain(|known| !found.contains(known));
            looker.tree.extend(found.iter().cloned());
        }
        self.trusting.adopt(&found);
    }

    pub fn failed(&mut self, fault: Fault) {
        // A removal can be lost as well.
        self.known.clear();
        self.log.push(Entry::Failed(fault));
    }

    pub fn refused(&mut self, path: PathBuf) {
        self.refused.push(path);
    }

    /// Whether something was reported for `path` after `since`.
    fn named(&self, path: &Path, since: usize) -> bool {
        self.log[since..].iter().any(|entry| match entry {
            Entry::Told(event) if event.need_rescan() => true,
            Entry::Told(event) => event.paths.iter().any(|named| {
                named == path
                    // The program reads a directory that arrives.
                    || (path.starts_with(named)
                        && (matches!(event.kind, EventKind::Modify(ModifyKind::Name(_)))
                            || (event.kind.is_create() && self.moved.contains(named))))
            }),
            _ => false,
        })
    }

    /// Whether an error names `path`.
    pub fn has_error(&self, path: &Path) -> bool {
        let path = format!("{path:?}");
        self.log
            .iter()
            .any(|entry| matches!(entry, Entry::Error(text) if text.contains(&path)))
    }

    /// Everything that is wrong, with the promise it breaks.
    pub fn check(&self) -> Vec<(&'static str, String)> {
        let mut wrong = vec![];
        let root = &self.root;
        let short = |path: &Path| {
            path.strip_prefix(root)
                .or_else(|_| path.strip_prefix(&self.base))
                .unwrap_or(path)
                .display()
                .to_string()
        };
        let allowed = |path: &&PathBuf| {
            !self
                .refused
                .iter()
                .any(|refused| path.starts_with(refused) && *path != refused)
        };
        let disk: Tree = list(root).iter().filter(allowed).cloned().collect();
        let prompt: Tree = self
            .prompt
            .told(&self.moved)
            .iter()
            .filter(allowed)
            .cloned()
            .collect();
        for path in disk.difference(&prompt) {
            wrong.push(("C1 missing", short(path)));
        }
        for path in self.prompt.tree.iter().filter(allowed) {
            if !disk.contains(path) {
                wrong.push(("C1 left over", short(path)));
            }
        }
        // A program which only looks when everything is over.
        let mut late = self.begin.clone();
        for entry in &self.log {
            if let Entry::Told(event) = entry {
                late.follow(event);
            }
        }
        let late: Tree = late
            .told(&self.moved)
            .iter()
            .filter(allowed)
            .cloned()
            .collect();
        if late != disk && prompt == disk {
            for path in disk.symmetric_difference(&late) {
                wrong.push(("C1 for a slow program", short(path)));
            }
        }
        let trusting: Tree = self
            .trusting
            .told(&self.moved)
            .iter()
            .filter(allowed)
            .cloned()
            .collect();
        if trusting != disk && prompt == disk {
            for path in disk.symmetric_difference(&trusting) {
                wrong.push(("kinds mislead", short(path)));
            }
        }
        for (path, when) in &self.written {
            if disk.contains(path) && prompt.contains(path) && !self.named(path, *when) {
                wrong.push(("C1 write not reported", short(path)));
            }
        }
        for entry in &self.log {
            if let Entry::Told(event) = entry {
                for path in &event.paths {
                    if !path.starts_with(root) {
                        // Another watch can be for this one.
                        if self.only_disk() {
                            wrong.push(("C7 outside", short(path)));
                        }
                    } else if path != root && !self.ever.contains(path) {
                        wrong.push(("C7 never existed", short(path)));
                    }
                }
            }
        }
        for path in &self.again {
            wrong.push(("C9 created again", short(path)));
        }
        if self.trusting.early > 0 {
            wrong.push(("order: before its directory", String::new()));
        }
        wrong
    }

    pub fn describe(&self, count: usize) -> String {
        let mut text = String::new();
        for entry in self.log.iter().take(count) {
            text += &match entry {
                Entry::Did(index, point) => {
                    format!("    {:?}   (at {point:?})\n", self.actions[*index])
                }
                Entry::Told(event) => format!("        -> {}\n", describe(&self.root, event)),
                Entry::Error(error) => format!("        -> error: {error}\n"),
                Entry::Failed(fault) => format!("    {fault:?}!\n"),
                Entry::Trace(line) => format!("            {line}\n"),
            };
        }
        text
    }
}

#[cfg(feature = "kqueue")]
fn written_inodes(changes: &[Change]) -> Vec<u64> {
    use std::os::unix::fs::MetadataExt;
    changes
        .iter()
        .filter_map(|change| match change {
            Change::Written { path } => Some(std::fs::metadata(path).ok()?.ino()),
            _ => None,
        })
        .collect()
}

/// Makes `base` and what's next to it empty.
pub fn clear(base: &Path) {
    for path in [base.to_owned(), outside(base)] {
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
    }
}

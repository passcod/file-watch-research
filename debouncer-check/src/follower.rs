use crate::disk;
use notify::{
    Event, EventKind,
    event::{ModifyKind, RenameMode},
};
use notify_fuzz::follow::Tree;
use std::path::{Path, PathBuf};

/// A consumer which only knows what the events tell it, as in `notify_fuzz::follow`, but on the
/// disk in memory.
pub struct Follower {
    pub tree: Tree,
    /// Entries which were reported before their directory.
    pub early: usize,
    pub events: u64,
}

impl Follower {
    pub fn new() -> Self {
        Self {
            tree: disk::list(Path::new(disk::ROOT)),
            early: 0,
            events: 0,
        }
    }

    pub fn follow(&mut self, event: &Event) {
        self.events += 1;
        let path = &event.paths[0];
        if event.need_rescan() {
            // What is above the root says that anything may have changed.
            let root = Path::new(disk::ROOT);
            let path = if path.starts_with(root) { path } else { root };
            self.remove(path);
            self.tree.extend(disk::list(path));
            return;
        }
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

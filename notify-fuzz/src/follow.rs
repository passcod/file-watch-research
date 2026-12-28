//! A consumer which only knows what the events tell it.

use notify::{
    Event, EventKind,
    event::{ModifyKind, RenameMode},
};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

pub type Tree = BTreeSet<PathBuf>;

/// Everything below `directory` on the disk.
pub fn list(directory: &Path) -> Tree {
    let mut tree = Tree::new();
    let mut pending = vec![directory.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                pending.push(entry.path());
            }
            tree.insert(entry.path());
        }
    }
    tree
}

#[derive(Clone)]
pub struct Follower {
    root: PathBuf,
    pub tree: Tree,
    pub rescans: usize,
    /// Events which put something into a directory that wasn't known at the time.
    pub early: usize,
}

impl Follower {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_owned(),
            tree: list(root),
            rescans: 0,
            early: 0,
        }
    }

    /// Follows one event.
    ///
    /// The disk is only read where an event doesn't say enough by itself: after a rescan notice,
    /// for a rename which doesn't say which side it is, and for what is inside a directory which
    /// arrives by a rename. Reading it anywhere else would hide wrong events.
    pub fn follow(&mut self, event: &Event) {
        if event.need_rescan() {
            self.rescans += 1;
            self.tree = list(&self.root);
            return;
        }
        let Some(path) = event.paths.first() else {
            return;
        };
        match event.kind {
            EventKind::Create(_) => self.insert(path),
            EventKind::Remove(_) => self.remove(path),
            EventKind::Modify(ModifyKind::Name(mode)) => match (mode, event.paths.get(1)) {
                (RenameMode::Both, Some(to)) => self.rename(path, to),
                (RenameMode::From, _) => self.remove(path),
                (RenameMode::To, _) => self.arrive(path),
                _ if fs::symlink_metadata(path).is_ok() => self.arrive(path),
                _ => self.remove(path),
            },
            _ => {}
        }
    }

    fn insert(&mut self, path: &Path) {
        if path != self.root && path.starts_with(&self.root) {
            self.check_parent(path);
            self.tree.insert(path.to_owned());
        }
    }

    fn check_parent(&mut self, path: &Path) {
        let known = path
            .parent()
            .is_some_and(|parent| parent == self.root || self.tree.contains(parent));
        self.early += usize::from(!known);
    }

    fn remove(&mut self, path: &Path) {
        self.tree.retain(|known| !known.starts_with(path));
    }

    /// Something else may have been here before, so nothing which was known below it is kept.
    fn arrive(&mut self, path: &Path) {
        self.remove(path);
        self.insert(path);
        self.tree.extend(list(path));
    }

    fn rename(&mut self, from: &Path, to: &Path) {
        if !self.tree.contains(from) {
            // Either new to us, or the separate halves of this rename came first.
            return self.arrive(to);
        }
        let moved: Vec<_> = self
            .tree
            .iter()
            .filter_map(|known| known.strip_prefix(from).ok())
            .map(|below| to.components().chain(below.components()).collect())
            .collect();
        self.remove(from);
        self.remove(to);
        self.check_parent(to);
        self.tree.extend::<Vec<PathBuf>>(moved);
    }
}

/// What a consumer got wrong, for printing.
pub fn difference(root: &Path, followed: &Tree, disk: &Tree) -> String {
    let short = |tree: Vec<&PathBuf>| -> Vec<String> {
        tree.into_iter()
            .map(|path| {
                path.strip_prefix(root)
                    .unwrap_or(path)
                    .display()
                    .to_string()
            })
            .collect()
    };
    format!(
        "missing {:?}, phantom {:?}",
        short(disk.difference(followed).collect()),
        short(followed.difference(disk).collect()),
    )
}

/// An event without the root, for printing.
pub fn describe(root: &Path, event: &Event) -> String {
    let paths: Vec<_> = event
        .paths
        .iter()
        .map(|path| {
            path.strip_prefix(root)
                .unwrap_or(path)
                .display()
                .to_string()
        })
        .collect();
    let rescan = if event.need_rescan() { " rescan" } else { "" };
    format!("{:?}{rescan} {}", event.kind, paths.join(" -> "))
}

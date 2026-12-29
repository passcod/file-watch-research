//! A made-up FSEvents service. The real one is closed, so this only knows what Apple documents,
//! and what was seen on real Macs. Where that leaves room, it can do each of the possibilities.

use crate::{
    disk,
    fsevent::{
        FileAtPath, HAS_FILES, ReportedCreations, ReportedFiles, StreamFlags, translate_flags_with,
    },
};
use notify::{Event, EventKind, event::ModifyKind};
use notify_fuzz::ops::{Change, Op};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::Instant,
};

/// Which notifications belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Same {
    /// None: each change has its own.
    Nothing,
    /// Those for the same file at the same path. This is what was seen.
    File,
    /// Those for the same path, whatever is there. The documentation doesn't rule it out.
    Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// By the last change of each. This is what was seen, and what event IDs suggest.
    Last,
    /// By the first change of each.
    First,
    /// Backwards. The documentation doesn't promise any order within a delivery.
    Backwards,
}

/// What the service does with changes.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// Which changes in one delivery become one notification.
    pub merge: Same,
    /// Which earlier flags a notification repeats.
    pub repeat: Same,
    pub order: Order,
    /// Replace each delivery by a notice to scan the root.
    pub scan: bool,
}

/// What was seen on macOS runners in December 2026.
pub const SEEN: Policy = Policy {
    merge: Same::File,
    repeat: Same::File,
    order: Order::Last,
    scan: false,
};

/// How to turn notifications into events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Translation {
    /// As Notify does.
    Notify,
    /// The same, but if something was removed and the path exists, the removal comes first.
    Checked,
}

#[derive(Clone, Debug)]
struct Note {
    path: PathBuf,
    file: u64,
    flags: StreamFlags,
}

pub struct Daemon {
    policy: Policy,
    translation: Translation,
    pending: Vec<Note>,
    history: HashMap<(PathBuf, u64), StreamFlags>,
    /// Part of Notify, not of the service.
    creations: ReportedCreations,
    files: ReportedFiles,
}

impl Same {
    fn key(self, note: &Note) -> Option<(PathBuf, u64)> {
        match self {
            Self::Nothing => None,
            Self::File => Some((note.path.clone(), note.file)),
            Self::Path => Some((note.path.clone(), 0)),
        }
    }
}

impl Daemon {
    pub fn new(policy: Policy, translation: Translation) -> Self {
        Self {
            policy,
            translation,
            pending: vec![],
            history: HashMap::new(),
            creations: ReportedCreations {
                with_renames: true,
                ..Default::default()
            },
            files: new_files(),
        }
    }

    /// Does an operation on the disk, and notes what the kernel would tell the service. Returns
    /// whether the operation was possible.
    pub fn apply(&mut self, op: &Op) -> bool {
        // What is about to go, as it can't be looked up afterwards.
        let before: HashMap<PathBuf, u64> = disk::list(Path::new(disk::ROOT))
            .into_iter()
            .map(|path| (path.clone(), disk::id(&path).unwrap()))
            .collect();
        let Some(changes) = disk::apply(op) else {
            return false;
        };
        for change in changes {
            let kind = |is_dir| {
                if is_dir {
                    StreamFlags::IS_DIR
                } else {
                    StreamFlags::IS_FILE
                }
            };
            let mut note = |path: PathBuf, file: u64, flags: StreamFlags| {
                self.pending.push(Note { path, file, flags });
            };
            match change {
                Change::Created { path, is_dir } => {
                    let file = disk::id(&path).unwrap();
                    note(path, file, StreamFlags::ITEM_CREATED | kind(is_dir));
                }
                Change::Written { path } => {
                    let mut flags = StreamFlags::ITEM_MODIFIED | StreamFlags::IS_FILE;
                    if before.contains_key(&path) {
                        // The file is emptied first.
                        flags |= StreamFlags::INODE_META_MOD;
                    }
                    let file = disk::id(&path).unwrap();
                    note(path, file, flags);
                }
                Change::Removed { path, is_dir } => {
                    let file = before[&path];
                    note(path, file, StreamFlags::ITEM_REMOVED | kind(is_dir));
                }
                Change::Renamed {
                    from, to, is_dir, ..
                } => {
                    let flags = StreamFlags::ITEM_RENAMED | kind(is_dir);
                    let file = before[&from];
                    note(from, file, flags);
                    note(to.clone(), file, flags);
                    // What was replaced has a notification of its own.
                    if let Some(replaced) = before.get(&to) {
                        note(to, *replaced, flags);
                    }
                }
                Change::MovedOut { .. } | Change::MovedIn { .. } => unreachable!(),
            }
        }
        true
    }

    /// Notify begins to watch now, and doesn't know what the service said before.
    pub fn watch(&mut self) {
        self.deliver();
        self.creations = ReportedCreations {
            with_renames: true,
            ..Default::default()
        };
        self.files = new_files();
    }

    /// Forgets which flags were already sent. The service does this from time to time.
    pub fn forget(&mut self) {
        self.history.clear();
    }

    /// Delivers what is pending.
    pub fn deliver(&mut self) -> Vec<Event> {
        let pending = std::mem::take(&mut self.pending);
        if pending.is_empty() {
            return vec![];
        }
        let mut notes: Vec<Note> = vec![];
        for mut note in pending {
            let same = self.policy.merge.key(&note).and_then(|key| {
                notes
                    .iter()
                    .position(|earlier| self.policy.merge.key(earlier) == Some(key.clone()))
            });
            match (same, self.policy.order) {
                (Some(index), Order::First) => notes[index].flags |= note.flags,
                (Some(index), _) => {
                    note.flags |= notes.remove(index).flags;
                    notes.push(note);
                }
                (None, _) => notes.push(note),
            }
        }
        if self.policy.order == Order::Backwards {
            notes.reverse();
        }

        for note in &mut notes {
            if let Some(key) = self.policy.repeat.key(note) {
                let history = self.history.entry(key).or_insert(StreamFlags::NONE);
                *history |= note.flags;
                note.flags = *history;
            }
        }
        let last_renames: HashMap<u64, usize> = notes
            .iter()
            .enumerate()
            .filter(|(_, note)| note.flags.contains(StreamFlags::ITEM_RENAMED))
            .map(|(index, note)| (note.file, index))
            .collect();

        let mut events = vec![];
        for (index, note) in notes.iter().enumerate() {
            if !self.policy.scan {
                let is_last = last_renames.get(&note.file) == Some(&index);
                self.translate(&note.path, note.file, is_last, note.flags, &mut events);
            }
        }
        if self.policy.scan {
            let root = Path::new(disk::ROOT);
            self.translate(root, 0, false, StreamFlags::MUST_SCAN_SUBDIRS, &mut events);
        }
        events
    }

    fn translate(
        &mut self,
        path: &Path,
        file: u64,
        is_last_rename: bool,
        mut flags: StreamFlags,
        events: &mut Vec<Event>,
    ) {
        if HAS_FILES {
            #[allow(clippy::unnecessary_mut_passed)]
            let report = self.files.report(
                path,
                file,
                flags,
                Instant::now(),
                || disk::id(path).map_or(FileAtPath::Nothing, FileAtPath::File),
                || is_last_rename && !disk::exists(path.parent().unwrap()),
            );
            let Some(report) = report else { return };
            for part in report.parts {
                translate_flags_with(part, true, |mut event| {
                    if let EventKind::Modify(ModifyKind::Name(mode)) = &mut event.kind
                        && let Some((side, tracker)) = report.rename
                    {
                        *mode = side;
                        event = event.set_tracker(tracker);
                    }
                    events.push(event.add_path(path.into()));
                });
            }
            return;
        }
        #[allow(clippy::unnecessary_mut_passed)]
        self.creations
            .filter(path, &mut flags, Instant::now(), || disk::exists(path));
        let mut add = |flags| {
            translate_flags_with(flags, true, |event| {
                events.push(event.add_path(path.into()))
            });
        };
        if self.translation == Translation::Checked
            && flags.contains(StreamFlags::ITEM_REMOVED)
            && disk::exists(path)
        {
            let kind = StreamFlags::IS_FILE | StreamFlags::IS_DIR | StreamFlags::IS_SYMLINK;
            add(StreamFlags::ITEM_REMOVED | (flags & kind));
            add(flags - StreamFlags::ITEM_REMOVED);
        } else {
            add(flags);
        }
    }
}

#[allow(clippy::field_reassign_with_default)]
fn new_files() -> ReportedFiles {
    let mut files = ReportedFiles::default();
    files.with_renames = true;
    files
}

//! The events which Notify's backends would give for a change.
//!
//! These are written from Notify's source and the platforms' documentation. Compare them with the
//! `real` fuzzer on each platform before trusting a finding: see "Assumptions" in the README.

use crate::{ops::Change, rng::Rng};
use notify::{
    Event, EventKind,
    event::{CreateKind, DataChange, Flag, ModifyKind, RemoveKind, RenameMode},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    str::FromStr,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Inotify,
    Fsevents,
    Windows,
}

impl FromStr for Platform {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "inotify" => Ok(Self::Inotify),
            "fsevents" => Ok(Self::Fsevents),
            "windows" => Ok(Self::Windows),
            _ => Err("expected inotify, fsevents, or windows"),
        }
    }
}

/// Awkward things which a platform may do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Faults {
    /// Deliver events up to this many operations late, or 0 for at once.
    pub late: u64,
    /// FSEvents: join changes to one path into one notification even across a removal. The
    /// documentation allows it, but it hasn't been seen on a real Mac.
    pub merge: bool,
    /// Deliver some creations and modifications twice. Renames and removals aren't repeated, as no
    /// backend is known to do that.
    pub duplicate: bool,
    /// Sometimes lose a whole delivery, and send a rescan notice instead.
    pub overflow: bool,
}

pub struct Shape {
    platform: Platform,
    root: PathBuf,
    faults: Faults,
    rng: Rng,
    cookie: usize,
    /// FSEvents: the flags of each path since it was last removed.
    history: HashMap<PathBuf, Flags>,
}

/// The FSEvents flags which matter here.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    created: bool,
    renamed: bool,
    modified: bool,
    removed: bool,
    is_dir: bool,
}

impl Flags {
    fn join(&mut self, other: Self) {
        self.created |= other.created;
        self.renamed |= other.renamed;
        self.modified |= other.modified;
        self.removed |= other.removed;
        self.is_dir = other.is_dir;
    }
}

fn event(kind: EventKind, path: &Path) -> Event {
    Event::new(kind).add_path(path.to_owned())
}

const fn name(mode: RenameMode) -> EventKind {
    EventKind::Modify(ModifyKind::Name(mode))
}

const fn create(is_dir: bool) -> EventKind {
    EventKind::Create(if is_dir {
        CreateKind::Folder
    } else {
        CreateKind::File
    })
}

const fn remove(is_dir: bool) -> EventKind {
    EventKind::Remove(if is_dir {
        RemoveKind::Folder
    } else {
        RemoveKind::File
    })
}

impl Shape {
    pub fn new(platform: Platform, root: &Path, faults: Faults, seed: u64) -> Self {
        Self {
            platform,
            root: root.to_owned(),
            faults,
            rng: Rng::new(seed ^ 0xFA17),
            cookie: 0,
            history: HashMap::new(),
        }
    }

    /// The events for the changes which are delivered together.
    pub fn deliver(&mut self, changes: &[Change]) -> Vec<Event> {
        if changes.is_empty() {
            return vec![];
        }
        if self.faults.overflow && self.rng.one_in(8) {
            let rescan = Event::new(EventKind::Other).set_flag(Flag::Rescan);
            return vec![match self.platform {
                Platform::Fsevents => rescan.add_path(self.root.clone()),
                _ => rescan,
            }];
        }
        let events = match self.platform {
            Platform::Inotify => changes
                .iter()
                .flat_map(|change| self.inotify(change))
                .collect(),
            Platform::Windows => changes
                .iter()
                .flat_map(|change| self.windows(change))
                .collect(),
            Platform::Fsevents => self.fsevents(changes),
        };
        if !self.faults.duplicate {
            return events;
        }
        let mut repeated = vec![];
        for event in events {
            let repeatable = matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(ModifyKind::Data(_) | ModifyKind::Any)
            );
            if repeatable && self.rng.one_in(6) {
                repeated.push(event.clone());
            }
            repeated.push(event);
        }
        repeated
    }

    fn inotify(&mut self, change: &Change) -> Vec<Event> {
        match change {
            Change::Created { path, is_dir } => vec![event(create(*is_dir), path)],
            Change::Written { path } => {
                vec![event(
                    EventKind::Modify(ModifyKind::Data(DataChange::Any)),
                    path,
                )]
            }
            Change::Removed { path, is_dir } => vec![event(remove(*is_dir), path)],
            Change::Renamed { from, to, .. } => {
                self.cookie += 1;
                [
                    event(name(RenameMode::From), from),
                    event(name(RenameMode::To), to),
                    event(name(RenameMode::Both), from).add_path(to.clone()),
                ]
                .map(|event| event.set_tracker(self.cookie))
                .to_vec()
            }
            Change::MovedOut { path, .. } => {
                self.cookie += 1;
                vec![event(name(RenameMode::From), path).set_tracker(self.cookie)]
            }
            Change::MovedIn { path, .. } => {
                self.cookie += 1;
                vec![event(name(RenameMode::To), path).set_tracker(self.cookie)]
            }
        }
    }

    fn windows(&self, change: &Change) -> Vec<Event> {
        let modified = |path: &Path| event(EventKind::Modify(ModifyKind::Any), path);
        let removed = |path: &Path| event(EventKind::Remove(RemoveKind::Any), path);
        // Changing a directory's entries also modifies the directory.
        let parent = |path: &Path| {
            path.parent()
                .filter(|parent| *parent != self.root)
                .map(modified)
        };
        match change {
            Change::Created { path, is_dir } => [event(create(*is_dir), path)]
                .into_iter()
                .chain(parent(path))
                .collect(),
            Change::Written { path } => vec![modified(path)],
            // Like a move to another directory, these aren't reported as renames.
            Change::Removed { path, .. } | Change::MovedOut { path, .. } => {
                [removed(path)].into_iter().chain(parent(path)).collect()
            }
            Change::MovedIn {
                path,
                is_dir,
                replaced,
            } => replaced
                .then(|| removed(path))
                .into_iter()
                .chain([event(create(*is_dir), path)])
                .chain(parent(path))
                .collect(),
            Change::Renamed {
                from,
                to,
                is_dir,
                replaced,
            } => {
                let halves = if from.parent() == to.parent() {
                    [
                        event(name(RenameMode::From), from),
                        event(name(RenameMode::To), to),
                    ]
                } else {
                    // A move to another directory isn't reported as a rename.
                    [removed(from), event(create(*is_dir), to)]
                };
                replaced
                    .then(|| removed(to))
                    .into_iter()
                    .chain(halves)
                    .chain(parent(to))
                    .collect()
            }
        }
    }

    fn fsevents(&mut self, changes: &[Change]) -> Vec<Event> {
        let mut notifications: Vec<(PathBuf, Flags)> = vec![];
        for change in changes {
            let flags = |is_dir| Flags {
                is_dir,
                ..Flags::default()
            };
            let both = match change {
                Change::Created { path, is_dir } => {
                    vec![(
                        path,
                        Flags {
                            created: true,
                            ..flags(*is_dir)
                        },
                    )]
                }
                Change::Written { path } => vec![(
                    path,
                    Flags {
                        modified: true,
                        ..flags(false)
                    },
                )],
                Change::Removed { path, is_dir } => {
                    vec![(
                        path,
                        Flags {
                            removed: true,
                            ..flags(*is_dir)
                        },
                    )]
                }
                Change::Renamed {
                    from, to, is_dir, ..
                } => {
                    let renamed = Flags {
                        renamed: true,
                        ..flags(*is_dir)
                    };
                    vec![(from, renamed), (to, renamed)]
                }
                Change::MovedOut { path, is_dir } | Change::MovedIn { path, is_dir, .. } => {
                    vec![(
                        path,
                        Flags {
                            renamed: true,
                            ..flags(*is_dir)
                        },
                    )]
                }
            };
            for (path, mut flags) in both {
                if let Some(index) = notifications.iter().position(|(known, _)| known == path)
                    && (self.faults.merge || !notifications[index].1.removed)
                {
                    let mut earlier = notifications.remove(index).1;
                    earlier.join(flags);
                    flags = earlier;
                }
                notifications.push((path.clone(), flags));
            }
        }

        let mut events = vec![];
        for (path, new) in notifications {
            // A notification also repeats the earlier flags of the same file.
            let mut flags = self.history.remove(&path).unwrap_or_default();
            flags.join(new);
            if !flags.removed {
                self.history.insert(path.clone(), flags);
            }
            // Notify splits a notification in this order: see `translate_flags_with`.
            let kinds = [
                (flags.created, create(flags.is_dir)),
                (flags.renamed, name(RenameMode::Any)),
                (
                    flags.modified,
                    EventKind::Modify(ModifyKind::Data(DataChange::Content)),
                ),
                (flags.removed, remove(flags.is_dir)),
            ];
            events.extend(
                kinds
                    .into_iter()
                    .filter(|(set, _)| *set)
                    .map(|(_, kind)| event(kind, &path)),
            );
        }
        events
    }
}

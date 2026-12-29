//! Random operations on a real directory.

use crate::rng::Rng;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// An operation. Paths are relative to the root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    Mkdir(PathBuf),
    Write(PathBuf),
    Remove(PathBuf),
    Rename(PathBuf, PathBuf),
    /// Move something out of the watched directory.
    MoveOut(PathBuf),
    /// Move in what was last moved out, or a new file if there is nothing.
    MoveIn(PathBuf),
    /// Wait this many milliseconds.
    Pause(u64),
}

/// What an operation changed. Paths are absolute.
#[derive(Clone, Debug)]
pub enum Change {
    Created {
        path: PathBuf,
        is_dir: bool,
    },
    Written {
        path: PathBuf,
    },
    Removed {
        path: PathBuf,
        is_dir: bool,
    },
    Renamed {
        from: PathBuf,
        to: PathBuf,
        is_dir: bool,
        replaced: bool,
    },
    MovedOut {
        path: PathBuf,
        is_dir: bool,
    },
    MovedIn {
        path: PathBuf,
        is_dir: bool,
        replaced: bool,
    },
}

/// How likely each operation is, out of the total.
#[derive(Clone, Copy)]
pub struct Mix {
    pub renames: bool,
    /// Also move things out of the watched directory, and into it.
    pub outside: bool,
    /// The longest pause in milliseconds, or 0 for none.
    pub pause: u64,
}

impl Change {
    /// Where a directory arrived together with its contents.
    pub fn moved_directory(&self) -> Option<&PathBuf> {
        match self {
            Self::Renamed {
                to, is_dir: true, ..
            } => Some(to),
            Self::MovedIn {
                path, is_dir: true, ..
            } => Some(path),
            _ => None,
        }
    }
}

pub fn generate(rng: &mut Rng, count: usize, mix: Mix) -> Vec<Op> {
    // Without `outside`, a seed gives the same operations as before that was added.
    let kinds = if mix.outside { 15 } else { 12 };
    (0..count)
        .map(|_| match rng.below(kinds) {
            12 | 13 => Op::MoveOut(random_path(rng)),
            14 => Op::MoveIn(random_path(rng)),
            0..=2 => Op::Mkdir(random_path(rng)),
            3..=5 => Op::Write(random_path(rng)),
            6 | 7 => Op::Remove(random_path(rng)),
            8 if mix.pause > 0 => Op::Pause(1 + rng.below(mix.pause)),
            _ if mix.renames => Op::Rename(random_path(rng), random_path(rng)),
            _ => Op::Write(random_path(rng)),
        })
        .collect()
}

/// Where things go which move out of `root`. It's next to `root`, so that they can be renamed.
pub fn outside(root: &Path) -> PathBuf {
    root.with_extension("outside")
}

/// Few names and little depth, so that operations often meet.
fn random_path(rng: &mut Rng) -> PathBuf {
    let depth = 1 + rng.below(3);
    (0..depth).map(|_| *rng.pick(&["a", "b", "c"])).collect()
}

impl Op {
    /// Carries out the operation, and returns what changed. An operation which makes no sense for
    /// the current tree does nothing.
    pub fn apply(&self, root: &Path) -> io::Result<Vec<Change>> {
        match self {
            Self::Pause(_) => Ok(vec![]),
            Self::Mkdir(path) => {
                let path = root.join(path);
                fs::create_dir(&path)?;
                Ok(vec![Change::Created { path, is_dir: true }])
            }
            Self::Write(path) => {
                let path = root.join(path);
                let existed = path.exists();
                fs::write(&path, b"content")?;
                let written = Change::Written { path: path.clone() };
                Ok(if existed {
                    vec![written]
                } else {
                    vec![
                        Change::Created {
                            path,
                            is_dir: false,
                        },
                        written,
                    ]
                })
            }
            Self::Remove(path) => {
                let mut changes = vec![];
                remove(&root.join(path), &mut changes)?;
                Ok(changes)
            }
            Self::Rename(from, to) => {
                if to.starts_with(from) || from.starts_with(to) {
                    return Err(io::ErrorKind::InvalidInput.into());
                }
                let (from, to) = (root.join(from), root.join(to));
                let is_dir = fs::symlink_metadata(&from)?.is_dir();
                let replaced = to.exists();
                fs::rename(&from, &to)?;
                Ok(vec![Change::Renamed {
                    from,
                    to,
                    is_dir,
                    replaced,
                }])
            }
            Self::MoveOut(path) => {
                let path = root.join(path);
                let is_dir = fs::symlink_metadata(&path)?.is_dir();
                let outside = outside(root);
                fs::create_dir_all(&outside)?;
                let count = fs::read_dir(&outside)?.count();
                fs::rename(&path, outside.join(count.to_string()))?;
                Ok(vec![Change::MovedOut { path, is_dir }])
            }
            Self::MoveIn(path) => {
                let path = root.join(path);
                let replaced = path.exists();
                let outside = outside(root);
                fs::create_dir_all(&outside)?;
                // They are numbered from 0 without gaps, because the last one leaves first.
                let last = fs::read_dir(&outside)?.count().saturating_sub(1);
                let source = outside.join(last.to_string());
                if !source.exists() {
                    fs::write(&source, b"content")?;
                }
                let is_dir = fs::symlink_metadata(&source)?.is_dir();
                fs::rename(&source, &path)?;
                Ok(vec![Change::MovedIn {
                    path,
                    is_dir,
                    replaced,
                }])
            }
        }
    }
}

fn remove(path: &Path, changes: &mut Vec<Change>) -> io::Result<()> {
    let is_dir = fs::symlink_metadata(path)?.is_dir();
    if is_dir {
        for entry in fs::read_dir(path)? {
            remove(&entry?.path(), changes)?;
        }
        fs::remove_dir(path)?;
    } else {
        fs::remove_file(path)?;
    }
    changes.push(Change::Removed {
        path: path.to_owned(),
        is_dir,
    });
    Ok(())
}

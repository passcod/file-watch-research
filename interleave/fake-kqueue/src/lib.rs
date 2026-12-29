//! A stand-in for the kqueue crate on Linux, which acts like `EVFILT_VNODE` with `EV_CLEAR`.
//!
//! Whoever changes the disk has to call `before` and `after` around each change. So nothing is
//! missed, not even what is changed back. The flags of a file are merged until they are read. Then
//! each is an event of its own, in the order of version 1.2.1 of the crate. Older ones only return the
//! first, so a rename can be lost.

use std::{
    collections::{BTreeSet, VecDeque},
    ffi::OsString,
    fs::{self, File},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::fs::{DirEntryExt, MetadataExt},
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventFilter {
    EVFILT_VNODE,
}

#[derive(Clone, Copy, Debug)]
pub struct FilterFlag(pub u32);

#[allow(non_upper_case_globals)]
impl FilterFlag {
    pub const NOTE_DELETE: Self = Self(1);
    pub const NOTE_WRITE: Self = Self(2);
    pub const NOTE_EXTEND: Self = Self(4);
    pub const NOTE_ATTRIB: Self = Self(8);
    pub const NOTE_LINK: Self = Self(16);
    pub const NOTE_RENAME: Self = Self(32);
    pub const NOTE_REVOKE: Self = Self(64);
}

impl std::ops::BitOr for FilterFlag {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

#[derive(Debug, PartialEq)]
pub enum Vnode {
    Delete,
    Write,
    Extend,
    Truncate,
    Attrib,
    Link,
    Rename,
    Revoke,
}

#[derive(Debug, PartialEq)]
pub enum EventData {
    Vnode(Vnode),
    Error(i32),
}

#[derive(Debug, PartialEq)]
pub enum Ident {
    Filename(RawFd, String),
    Fd(RawFd),
}

#[derive(Debug, PartialEq)]
pub struct Event {
    pub ident: Ident,
    pub data: EventData,
}

/// What a file looks like, to see what a change did to it.
#[derive(Clone, Debug, PartialEq)]
struct State {
    inode: u64,
    links: u64,
    names: BTreeSet<(OsString, u64)>,
    /// Its name, and the inode of its directory.
    at: Option<(OsString, u64)>,
}

#[derive(Debug)]
struct Knote {
    path: String,
    file: File,
    registered: bool,
    before: Option<State>,
    flags: u32,
    /// When the first of the flags was raised.
    raised: u64,
}

#[derive(Debug, Default)]
struct Queue {
    knotes: Vec<Knote>,
    ready: Option<RawFd>,
    clock: u64,
    /// The other events from flags that were merged.
    split: VecDeque<(RawFd, String, Vnode)>,
}

static QUEUES: Mutex<Vec<Arc<Mutex<Queue>>>> = Mutex::new(vec![]);

/// Called before what Notify does here, which can be a step for changes.
pub static STEP: OnceLock<fn()> = OnceLock::new();

fn step() {
    if let Some(step) = STEP.get() {
        step();
    }
}

#[derive(Debug)]
pub struct Watcher {
    ready: OwnedFd,
    queue: Arc<Mutex<Queue>>,
}

fn state(file: &File) -> State {
    let metadata = file.metadata().unwrap();
    let link = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let at = fs::read_link(&link).unwrap();
    let is_gone = metadata.nlink() == 0;
    State {
        inode: metadata.ino(),
        links: metadata.nlink(),
        names: if metadata.is_dir() {
            fs::read_dir(&link)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| (entry.file_name(), entry.ino()))
                .collect()
        } else {
            BTreeSet::new()
        },
        at: (!is_gone).then(|| {
            let parent = fs::metadata(at.parent().unwrap()).map_or(0, |parent| parent.ino());
            (at.file_name().unwrap_or_default().to_owned(), parent)
        }),
    }
}

/// The disk is about to change.
pub fn before() {
    for queue in QUEUES.lock().unwrap().iter() {
        for knote in &mut queue.lock().unwrap().knotes {
            knote.before = knote.registered.then(|| state(&knote.file));
        }
    }
}

/// The disk changed, and the files with the inodes in `written` got new contents.
pub fn after(written: &[u64]) {
    for queue in QUEUES.lock().unwrap().iter() {
        let queue = &mut *queue.lock().unwrap();
        let mut any = false;
        for knote in &mut queue.knotes {
            let Some(before) = knote.before.take() else {
                continue;
            };
            let after = state(&knote.file);
            let mut flags = 0;
            if after.links == 0 && before.links != 0 {
                flags |= FilterFlag::NOTE_DELETE.0;
            }
            if after.names != before.names || written.contains(&after.inode) {
                flags |= FilterFlag::NOTE_WRITE.0;
            }
            if after.links != 0 && after.links != before.links {
                flags |= FilterFlag::NOTE_LINK.0;
            }
            if after.links != 0 && after.at != before.at {
                flags |= FilterFlag::NOTE_RENAME.0;
            }
            if flags != 0 {
                if knote.flags == 0 {
                    queue.clock += 1;
                    knote.raised = queue.clock;
                }
                knote.flags |= flags;
                any = true;
            }
        }
        if any && let Some(ready) = queue.ready {
            unsafe { libc::eventfd_write(ready, 1) };
        }
    }
}

impl Watcher {
    pub fn new() -> io::Result<Self> {
        let ready = unsafe {
            OwnedFd::from_raw_fd(libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC))
        };
        let queue = Arc::new(Mutex::new(Queue {
            ready: Some(ready.as_raw_fd()),
            ..Queue::default()
        }));
        QUEUES.lock().unwrap().push(queue.clone());
        Ok(Self { ready, queue })
    }

    pub fn add_filename<P: AsRef<Path>>(
        &mut self,
        path: P,
        _: EventFilter,
        _: FilterFlag,
    ) -> io::Result<()> {
        step();
        let file = File::open(&path)?;
        self.queue.lock().unwrap().knotes.push(Knote {
            path: path.as_ref().to_str().unwrap().into(),
            file,
            registered: false,
            before: None,
            flags: 0,
            raised: 0,
        });
        Ok(())
    }

    pub fn remove_filename<P: AsRef<Path>>(&mut self, path: P, _: EventFilter) -> io::Result<()> {
        step();
        let path = path.as_ref().to_str().unwrap();
        let mut queue = self.queue.lock().unwrap();
        queue.knotes.retain(|knote| knote.path != path);
        queue.split.retain(|(_, split, _)| split != path);
        Ok(())
    }

    pub fn watch(&mut self) -> io::Result<()> {
        step();
        for knote in &mut self.queue.lock().unwrap().knotes {
            knote.registered = true;
        }
        Ok(())
    }

    pub fn poll(&self, _: Option<Duration>) -> Option<Event> {
        step();
        let mut queue = self.queue.lock().unwrap();
        if queue.split.is_empty() {
            let Some(knote) = queue
                .knotes
                .iter_mut()
                .filter(|knote| knote.flags != 0)
                .min_by_key(|knote| knote.raised)
            else {
                let mut value = 0;
                unsafe { libc::eventfd_read(self.ready.as_raw_fd(), &mut value) };
                return None;
            };
            let flags = std::mem::take(&mut knote.flags);
            let (fd, path) = (knote.file.as_raw_fd(), knote.path.clone());
            let order: [(FilterFlag, fn() -> Vnode); 4] = [
                (FilterFlag::NOTE_WRITE, || Vnode::Write),
                (FilterFlag::NOTE_LINK, || Vnode::Link),
                (FilterFlag::NOTE_RENAME, || Vnode::Rename),
                (FilterFlag::NOTE_DELETE, || Vnode::Delete),
            ];
            for (flag, event) in order {
                if flags & flag.0 != 0 {
                    queue.split.push_back((fd, path.clone(), event()));
                }
            }
        }
        let (fd, path, event) = queue.split.pop_front()?;
        Some(Event {
            ident: Ident::Filename(fd, path),
            data: EventData::Vnode(event),
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        QUEUES
            .lock()
            .unwrap()
            .retain(|queue| !Arc::ptr_eq(queue, &self.queue));
    }
}

impl AsRawFd for Watcher {
    fn as_raw_fd(&self) -> RawFd {
        self.ready.as_raw_fd()
    }
}

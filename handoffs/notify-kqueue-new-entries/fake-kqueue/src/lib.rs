//! A fake of the kqueue crate for Linux, which compares files when it is asked for events.
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
        unix::fs::MetadataExt,
    },
    path::Path,
    time::Duration,
};
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(non_camel_case_types)]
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
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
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
#[derive(Clone, PartialEq, Debug)]
struct State {
    nlink: u64,
    size: u64,
    mtime: (i64, i64),
    mode: u32,
    names: BTreeSet<(std::ffi::OsString, u64)>,
    at: std::path::PathBuf,
}
#[derive(Debug)]
struct Watched {
    path: String,
    file: File,
    state: Option<State>,
}
#[derive(Debug)]
pub struct Watcher {
    fd: OwnedFd,
    watched: Vec<Watched>,
}
fn state(f: &File, dir: &str) -> State {
    let m = f.metadata().unwrap();
    let link = format!("/proc/self/fd/{}", f.as_raw_fd());
    let _ = dir;
    State {
        nlink: m.nlink(),
        size: if m.is_dir() { 0 } else { m.len() },
        mtime: if m.is_dir() {
            (0, 0)
        } else {
            (m.mtime(), m.mtime_nsec())
        },
        mode: m.mode(),
        names: if m.is_dir() {
            fs::read_dir(&link)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| (e.file_name(), std::os::unix::fs::DirEntryExt::ino(&e)))
                .collect()
        } else {
            Default::default()
        },
        at: fs::read_link(&link).unwrap(),
    }
}
impl Watcher {
    pub fn new() -> io::Result<Self> {
        unsafe {
            let fd = libc::timerfd_create(
                libc::CLOCK_MONOTONIC,
                libc::TFD_NONBLOCK | libc::TFD_CLOEXEC,
            );
            let t = libc::timespec {
                tv_sec: 0,
                tv_nsec: 3_000_000,
            };
            libc::timerfd_settime(
                fd,
                0,
                &libc::itimerspec {
                    it_interval: t,
                    it_value: t,
                },
                std::ptr::null_mut(),
            );
            Ok(Self {
                fd: OwnedFd::from_raw_fd(fd),
                watched: vec![],
            })
        }
    }
    pub fn add_filename<P: AsRef<Path>>(
        &mut self,
        p: P,
        _: EventFilter,
        _: FilterFlag,
    ) -> io::Result<()> {
        let file = File::open(&p)?;
        self.watched.push(Watched {
            path: p.as_ref().to_str().unwrap().into(),
            file,
            state: None,
        });
        Ok(())
    }
    pub fn remove_filename<P: AsRef<Path>>(&mut self, p: P, _: EventFilter) -> io::Result<()> {
        let p = p.as_ref().to_str().unwrap();
        self.watched.retain(|w| w.path != p);
        Ok(())
    }
    pub fn watch(&mut self) -> io::Result<()> {
        for w in &mut self.watched {
            if w.state.is_none() {
                w.state = Some(state(&w.file, &w.path));
            }
        }
        Ok(())
    }
    pub fn poll(&self, _: Option<Duration>) -> Option<Event> {
        #[allow(invalid_reference_casting)]
        let me = unsafe { &mut *(self as *const Self as *mut Self) };
        for w in &mut me.watched {
            let Some(old) = &mut w.state else { continue };
            let new = state(&w.file, &w.path);
            if *old == new {
                continue;
            }
            let m = w.file.metadata().unwrap();
            let gone = new.at.to_string_lossy().ends_with(" (deleted)");
            let was = std::mem::replace(old, new.clone());
            let old = was;
            let moved = new.at != old.at
                && !gone
                && (old.at.file_name() != new.at.file_name()
                    || old.at.parent().is_some_and(|p| p.exists()));
            // Several changes to one file are one kevent, and the crate only returns the first of these.
            let v = if gone && (m.is_dir() || m.nlink() == 0) {
                if gone && old.at == new.at {
                    continue;
                }
                Vnode::Delete
            } else if new.names != old.names {
                Vnode::Write
            } else if new.size != old.size || new.mtime != old.mtime {
                if new.size == old.size && (m.ctime() - new.mtime.0).abs() > 1 {
                    Vnode::Attrib
                } else {
                    Vnode::Write
                }
            } else if new.mode != old.mode {
                Vnode::Attrib
            } else if new.nlink != old.nlink {
                Vnode::Link
            } else if moved {
                Vnode::Rename
            } else {
                continue;
            };
            return Some(Event {
                ident: Ident::Filename(w.file.as_raw_fd(), w.path.clone()),
                data: EventData::Vnode(v),
            });
        }
        let mut b = [0u8; 8];
        unsafe {
            libc::read(self.fd.as_raw_fd(), b.as_mut_ptr().cast(), 8);
        }
        None
    }
}
impl AsRawFd for Watcher {
    fn as_raw_fd(&self) -> RawFd {
        self.fd.as_raw_fd()
    }
}

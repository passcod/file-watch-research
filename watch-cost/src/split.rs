//! The whole-filesystem watcher in a helper process, which gives up everything that it doesn't need.
//!
//! The helper starts as root. After the marks are placed, it's an ordinary user who can still open
//! directories by handle (CAP_DAC_READ_SEARCH), and a filter only lets it open directories, not files.
use notify::{Config, Error, Event, EventHandler, RecursiveMode, Watcher, WatcherKind, WholeFanotifyWatcher, event::*};
use std::{
    io::{Read, Write},
    os::{
        fd::{FromRawFd, OwnedFd},
        unix::{ffi::{OsStrExt, OsStringExt}, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::mpsc,
};

const KINDS: [EventKind; 10] = [
    EventKind::Other,
    EventKind::Create(CreateKind::File),
    EventKind::Create(CreateKind::Folder),
    EventKind::Modify(ModifyKind::Data(DataChange::Any)),
    EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
    EventKind::Modify(ModifyKind::Name(RenameMode::From)),
    EventKind::Modify(ModifyKind::Name(RenameMode::To)),
    EventKind::Modify(ModifyKind::Name(RenameMode::Both)),
    EventKind::Remove(RemoveKind::File),
    EventKind::Remove(RemoveKind::Folder),
];
const ANSWER: u8 = 255;

fn check(result: i64) {
    assert!(result >= 0, "{}", std::io::Error::last_os_error());
}

/// For the calling thread, or all of this process for the filter.
fn restrict() {
    unsafe {
        check(libc::prctl(libc::PR_SET_KEEPCAPS, 1, 0, 0, 0).into());
        // Through libc, these would be for every thread.
        check(libc::syscall(libc::SYS_setresgid, 65534, 65534, 65534));
        check(libc::syscall(libc::SYS_setresuid, 65534, 65534, 65534));
        let keep = 1_u32 << 2; // CAP_DAC_READ_SEARCH
        let (head, data) = ([0x2008_0522_u32, 0], [keep, keep, 0, 0, 0, 0]);
        check(libc::syscall(libc::SYS_capset, head.as_ptr(), data.as_ptr()));
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into());
    }
}

fn filter() {
    let op = |code: u32, jt: u8, jf: u8, k: u32| libc::sock_filter { code: code as u16, jt, jf, k };
    let load = |at: u32| op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0, at);
    let ret = |value: u32| op(libc::BPF_RET | libc::BPF_K, 0, 0, value);
    let equal = |k: i64, jt: u8, jf: u8| op(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K, jt, jf, k as u32);
    let mut program = vec![load(0)];
    for call in [
        libc::SYS_read, libc::SYS_write, libc::SYS_sendto, libc::SYS_epoll_wait, libc::SYS_epoll_pwait,
        libc::SYS_close, libc::SYS_name_to_handle_at, libc::SYS_fstatfs, libc::SYS_fstat, libc::SYS_readlink,
        libc::SYS_getdents64, libc::SYS_futex, libc::SYS_mmap, libc::SYS_munmap, libc::SYS_mremap,
        libc::SYS_brk, libc::SYS_madvise, libc::SYS_clock_nanosleep, libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack, libc::SYS_fcntl, libc::SYS_exit, libc::SYS_exit_group,
    ] {
        program.push(equal(call, 0, 1));
        program.push(ret(libc::SECCOMP_RET_ALLOW));
    }
    // Both have the flags as the third argument.
    program.push(equal(libc::SYS_openat, 1, 0));
    program.push(equal(libc::SYS_open_by_handle_at, 0, 3));
    program.push(load(16 + 2 * 8));
    program.push(op(libc::BPF_JMP | libc::BPF_JSET | libc::BPF_K, 0, 1, libc::O_DIRECTORY as u32));
    program.push(ret(libc::SECCOMP_RET_ALLOW));
    program.push(ret(libc::SECCOMP_RET_ERRNO | libc::EPERM as u32));
    let program = libc::sock_fprog { len: program.len() as u16, filter: program.as_mut_ptr() };
    unsafe {
        // For every thread.
        check(libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, libc::SECCOMP_FILTER_FLAG_TSYNC, &program));
    }
}

pub fn helper() {
    let mut socket = UnixStream::from(unsafe { OwnedFd::from_raw_fd(0) });
    let mut out = socket.try_clone().unwrap();
    let mut is_restricted = false;
    let handler = move |result: notify::Result<Event>| {
        if !std::mem::replace(&mut is_restricted, true) {
            // This thread has its own capabilities.
            restrict();
            filter();
            if std::env::var_os("WATCH_COST_SHOW").is_some() {
                eprintln!("helper opens /etc/shadow: {:?}", std::fs::File::open("/etc/shadow").map(|_| ()));
            }
        }
        let event = result.unwrap_or_else(|_| Event::new(EventKind::Other));
        let mut data = vec![KINDS.iter().position(|kind| *kind == event.kind).unwrap_or(0) as u8, event.paths.len() as u8];
        for path in &event.paths {
            let path = path.as_os_str().as_bytes();
            data.extend((path.len() as u16).to_ne_bytes());
            data.extend(path);
        }
        let _ = out.write_all(&data);
    };
    let config = Config::default().with_event_kinds(EventKindMask::CORE);
    let mut watcher = WholeFanotifyWatcher::new(handler, config).unwrap();
    let mut answer = socket.try_clone().unwrap();
    let mut size = [0; 2];
    let mut is_first = true;
    while socket.read_exact(&mut size).is_ok() {
        let mut path = vec![0; u16::from_ne_bytes(size).into()];
        socket.read_exact(&mut path).unwrap();
        let path = PathBuf::from(std::ffi::OsString::from_vec(path));
        let result = watcher.watch(&path, RecursiveMode::Recursive);
        if std::mem::take(&mut is_first) {
            restrict();
        }
        answer.write_all(&[ANSWER, result.is_ok().into()]).unwrap();
    }
    std::process::exit(0);
}

pub struct SplitWatcher {
    socket: UnixStream,
    answers: mpsc::Receiver<bool>,
    pub helper: Child,
}

impl Watcher for SplitWatcher {
    fn new<F: EventHandler>(mut handler: F, _: Config) -> notify::Result<Self> {
        let (socket, other) = UnixStream::pair()?;
        let helper = Command::new(std::env::current_exe()?).arg("helper").stdin(Stdio::from(OwnedFd::from(other))).spawn()?;
        crate::HELPER.store(helper.id() as usize, crate::SeqCst);
        let mut input = std::io::BufReader::with_capacity(1 << 16, socket.try_clone()?);
        let (tx, answers) = mpsc::channel();
        std::thread::spawn(move || {
            let mut head = [0; 2];
            while input.read_exact(&mut head).is_ok() {
                if head[0] == ANSWER {
                    let _ = tx.send(head[1] == 1);
                    continue;
                }
                let mut event = Event::new(KINDS[usize::from(head[0])]);
                for _ in 0..head[1] {
                    let mut size = [0; 2];
                    input.read_exact(&mut size).unwrap();
                    let mut path = vec![0; u16::from_ne_bytes(size).into()];
                    input.read_exact(&mut path).unwrap();
                    event = event.add_path(std::ffi::OsString::from_vec(path).into());
                }
                handler.handle_event(Ok(event));
            }
        });
        Ok(Self { socket, answers, helper })
    }
    fn watch(&mut self, path: &Path, _: RecursiveMode) -> notify::Result<()> {
        let path = path.as_os_str().as_bytes();
        self.socket.write_all(&(path.len() as u16).to_ne_bytes())?;
        self.socket.write_all(path)?;
        match self.answers.recv() {
            Ok(true) => Ok(()),
            _ => Err(Error::generic("the helper couldn't")),
        }
    }
    fn unwatch(&mut self, _: &Path) -> notify::Result<()> {
        unimplemented!()
    }
    fn watched_paths(&self) -> notify::Result<Vec<notify::WatchedPath>> {
        unimplemented!()
    }
    fn kind() -> WatcherKind {
        WatcherKind::Fanotify
    }
}

impl Drop for SplitWatcher {
    fn drop(&mut self) {
        crate::HELPER.store(0, crate::SeqCst);
        let _ = self.helper.kill();
        let _ = self.helper.wait();
    }
}

/// Uses a descriptor that only root can open, but needs nothing else from root.
pub struct HandedWatcher(notify::FanotifyWatcher);

impl Watcher for HandedWatcher {
    fn new<F: EventHandler>(handler: F, config: Config) -> notify::Result<Self> {
        let fan = notify::open_filesystem(&std::env::current_dir()?)?;
        notify::FanotifyWatcher::from_descriptor(fan, handler, config).map(Self)
    }
    fn watch(&mut self, path: &Path, mode: RecursiveMode) -> notify::Result<()> {
        self.0.watch(path, mode)
    }
    fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
        self.0.unwatch(path)
    }
    fn watched_paths(&self) -> notify::Result<Vec<notify::WatchedPath>> {
        self.0.watched_paths()
    }
    fn kind() -> WatcherKind {
        WatcherKind::Fanotify
    }
}

//! Decides when the operations happen: before any system call of the backend's thread.
//!
//! The functions at the end replace those of libc for this whole program. When the backend's thread
//! calls one, it first carries out the operations which are due, by itself. So there's no race: the
//! same choices always lead to the same run.

use crate::world::World;
use std::{
    cell::Cell,
    sync::{Condvar, Mutex, MutexGuard},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// The kernel's queue overflows, once.
    Overflow,
    /// A watch can't be added because there are too many, once.
    Limit,
    /// A watch can't be added because it isn't allowed, once.
    Refused,
}

/// Where a step was, for the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    AddWatch,
    RemoveWatch,
    OpenDirectory,
    ReadDirectory,
    Stat,
    ReadEvents,
    Kqueue,
    Idle,
}

#[derive(Default)]
pub struct Schedule {
    pub active: bool,
    pub fault: Option<Fault>,
    /// What to choose at each point. After these, it's always "not now".
    pub choices: Vec<bool>,
    pub made: Vec<bool>,
    pub world: Option<World>,
    /// There is nothing left to do.
    pub quiet: bool,
    /// The main thread has to carry out the next operation.
    pub main_turn: bool,
    /// Steps since the start, to notice a backend which never comes to rest.
    pub steps: usize,
}

static SCHEDULE: Mutex<Option<Schedule>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

thread_local! {
    static BACKEND: Cell<Option<bool>> = const { Cell::new(None) };
    static INSIDE: Cell<bool> = const { Cell::new(false) };
}

pub fn lock() -> MutexGuard<'static, Option<Schedule>> {
    SCHEDULE.lock().unwrap_or_else(|error| error.into_inner())
}

pub fn try_lock() -> std::sync::TryLockResult<MutexGuard<'static, Option<Schedule>>> {
    SCHEDULE.try_lock()
}

pub fn notify() {
    CHANGED.notify_all();
}

/// Waits until it's the main thread's turn, or everything is quiet. False if neither comes.
pub fn wait() -> bool {
    let guard = lock();
    let (_guard, result) = CHANGED
        .wait_timeout_while(guard, Duration::from_secs(5), |schedule| {
            schedule
                .as_ref()
                .is_some_and(|schedule| !schedule.quiet && !schedule.main_turn)
        })
        .unwrap();
    !result.timed_out()
}

/// Runs `f` without any steps in it, for what isn't the backend's own.
pub fn outside_of_steps<T>(f: impl FnOnce() -> T) -> T {
    let before = INSIDE.replace(true);
    let result = f();
    INSIDE.set(before);
    result
}

#[cfg(feature = "kqueue")]
pub fn listen_to_kqueue() {
    let _ = kqueue::STEP.set(|| step(Point::Kqueue));
}

fn is_backend() -> bool {
    if INSIDE.get() {
        return false;
    }
    if let Some(known) = BACKEND.get() {
        return known;
    }
    let mut name = [0_u8; 16];
    unsafe { libc::prctl(libc::PR_GET_NAME, name.as_mut_ptr()) };
    let known = name.starts_with(b"notify-rs");
    BACKEND.set(Some(known));
    known
}

/// Whether to do something now.
fn choose(schedule: &mut Schedule) -> bool {
    let choice = schedule
        .choices
        .get(schedule.made.len())
        .copied()
        .unwrap_or(false);
    schedule.made.push(choice);
    choice
}

/// Something may happen before the backend's next system call.
fn step(point: Point) {
    if !is_backend() {
        return;
    }
    outside_of_steps(|| {
        let mut guard = lock();
        let Some(schedule) = guard.as_mut().filter(|schedule| schedule.active) else {
            return;
        };
        schedule.steps += 1;
        while schedule
            .world
            .as_ref()
            .is_some_and(|world| world.next_is_free())
            && choose(schedule)
        {
            schedule.world.as_mut().unwrap().next(point);
        }
    });
}

/// Whether to fail this call, which can happen once in a run.
fn fails(faults: &[Fault]) -> Option<Fault> {
    if !is_backend() {
        return None;
    }
    outside_of_steps(|| {
        let mut guard = lock();
        let schedule = guard.as_mut().filter(|schedule| schedule.active)?;
        let fault = schedule.fault.filter(|fault| faults.contains(fault))?;
        choose(schedule).then(|| {
            schedule.fault = None;
            schedule.world.as_mut().unwrap().failed(fault);
            fault
        })
    })
}

macro_rules! next {
    ($name:literal, $type:ty) => {{
        static NEXT: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
        let address =
            NEXT.get_or_init(|| unsafe { libc::dlsym(libc::RTLD_NEXT, $name.as_ptr()) } as usize);
        unsafe { std::mem::transmute::<usize, $type>(*address) }
    }};
}

fn errno(value: i32) -> i32 {
    unsafe { *libc::__errno_location() = value };
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn inotify_add_watch(fd: i32, path: *const libc::c_char, mask: u32) -> i32 {
    step(Point::AddWatch);
    if let Some(fault) = fails(&[Fault::Limit, Fault::Refused]) {
        let path = unsafe { std::ffi::CStr::from_ptr(path) };
        let path = std::path::PathBuf::from(path.to_string_lossy().into_owned());
        outside_of_steps(|| {
            let mut guard = lock();
            let world = guard.as_mut().unwrap().world.as_mut().unwrap();
            world.refused(path);
        });
        return errno(match fault {
            Fault::Limit => libc::ENOSPC,
            _ => libc::EACCES,
        });
    }
    unsafe { libc::syscall(libc::SYS_inotify_add_watch, fd, path, mask) as i32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn inotify_rm_watch(fd: i32, wd: i32) -> i32 {
    step(Point::RemoveWatch);
    unsafe { libc::syscall(libc::SYS_inotify_rm_watch, fd, wd) as i32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn opendir(path: *const libc::c_char) -> *mut libc::DIR {
    step(Point::OpenDirectory);
    let directory = next!(
        c"opendir",
        extern "C" fn(*const libc::c_char) -> *mut libc::DIR
    )(path);
    // Then the entries are read, in one go for directories as small as these.
    step(Point::ReadDirectory);
    directory
}

/// `struct inotify_event` for a full queue.
#[cfg(not(feature = "fanotify"))]
const OVERFLOW: [u32; 4] = [u32::MAX, libc::IN_Q_OVERFLOW, 0, 0];
/// `struct fanotify_event_metadata` for the same, without a file.
#[cfg(feature = "fanotify")]
const OVERFLOW: [u32; 6] = [24, 3 | 24 << 16, 0x4000, 0, u32::MAX, 0];

/// The calls that only the fanotify backend makes.
#[cfg(feature = "fanotify")]
// `open` takes its last argument like any other, on the systems this runs on.
#[allow(unknown_lints, invalid_runtime_symbol_definitions)]
mod fanotify {
    use super::*;

    #[unsafe(no_mangle)]
    pub extern "C" fn fanotify_mark(
        fan: i32,
        flags: u32,
        mask: u64,
        fd: i32,
        path: *const libc::c_char,
    ) -> i32 {
        step(Point::AddWatch);
        if let Some(fault) = fails(&[Fault::Limit, Fault::Refused]) {
            let path = std::fs::read_link(format!("/proc/self/fd/{fd}")).unwrap();
            outside_of_steps(|| {
                let mut guard = lock();
                let world = guard.as_mut().unwrap().world.as_mut().unwrap();
                world.refused(path);
            });
            return errno(match fault {
                Fault::Limit => libc::ENOSPC,
                _ => libc::EACCES,
            });
        }
        unsafe { libc::syscall(libc::SYS_fanotify_mark, fan, flags, mask, fd, path) as i32 }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn name_to_handle_at(
        fd: i32,
        path: *const libc::c_char,
        handle: *mut libc::file_handle,
        mount: *mut i32,
        flags: i32,
    ) -> i32 {
        // Not for the open directories themselves, which can't change.
        if flags & libc::AT_EMPTY_PATH == 0 {
            step(Point::Stat);
        }
        unsafe { libc::syscall(libc::SYS_name_to_handle_at, fd, path, handle, mount, flags) as i32 }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn open(path: *const libc::c_char, flags: i32, mode: u32) -> i32 {
        if flags & libc::O_DIRECTORY != 0 {
            step(Point::OpenDirectory);
        }
        unsafe { libc::syscall(libc::SYS_openat, libc::AT_FDCWD, path, flags, mode) as i32 }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn open_by_handle_at(
        mount: i32,
        handle: *mut libc::file_handle,
        flags: i32,
    ) -> i32 {
        step(Point::OpenDirectory);
        unsafe { libc::syscall(libc::SYS_open_by_handle_at, mount, handle, flags) as i32 }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn openat(at: i32, path: *const libc::c_char, flags: i32, mode: u32) -> i32 {
        step(Point::OpenDirectory);
        unsafe { libc::syscall(libc::SYS_openat, at, path, flags, mode) as i32 }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn readlink(
        path: *const libc::c_char,
        buffer: *mut libc::c_char,
        size: usize,
    ) -> isize {
        step(Point::Stat);
        unsafe { libc::syscall(libc::SYS_readlink, path, buffer, size) as isize }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn fdopendir(fd: i32) -> *mut libc::DIR {
        step(Point::ReadDirectory);
        next!(c"fdopendir", extern "C" fn(i32) -> *mut libc::DIR)(fd)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn read(fd: i32, buffer: *mut libc::c_void, count: usize) -> isize {
    let real = |buffer: *mut libc::c_void| unsafe {
        libc::syscall(libc::SYS_read, fd, buffer, count) as isize
    };
    // The waker of mio reads 8 bytes.
    if count < 512 || !is_backend() {
        return real(buffer);
    }
    step(Point::ReadEvents);
    let read = real(buffer);
    if read > 0 && fails(&[Fault::Overflow]).is_some() {
        while real(buffer) > 0 {}
        let size = std::mem::size_of_val(&OVERFLOW);
        unsafe { std::ptr::copy_nonoverlapping(OVERFLOW.as_ptr().cast(), buffer, size) };
        return size as isize;
    }
    read
}

#[unsafe(no_mangle)]
pub extern "C" fn statx(
    directory: i32,
    path: *const libc::c_char,
    flags: i32,
    mask: u32,
    buffer: *mut libc::statx,
) -> i32 {
    // Not for the open directories themselves, which can't change.
    if flags & libc::AT_EMPTY_PATH == 0 {
        step(Point::Stat);
    }
    unsafe { libc::syscall(libc::SYS_statx, directory, path, flags, mask, buffer) as i32 }
}

#[unsafe(no_mangle)]
pub extern "C" fn epoll_wait(
    fd: i32,
    events: *mut libc::epoll_event,
    count: i32,
    timeout: i32,
) -> i32 {
    let real = |timeout: i32| unsafe {
        libc::syscall(
            libc::SYS_epoll_pwait,
            fd,
            events,
            count,
            timeout,
            std::ptr::null::<libc::sigset_t>(),
            8,
        ) as i32
    };
    if !is_backend() {
        return real(timeout);
    }
    loop {
        let ready = real(0);
        if ready != 0 || timeout == 0 {
            return ready;
        }
        // It has nothing to do, so the next operation has to be now.
        let again = outside_of_steps(|| {
            let mut guard = lock();
            let Some(schedule) = guard.as_mut().filter(|schedule| schedule.active) else {
                return false;
            };
            if schedule.main_turn {
                return false;
            }
            let world = schedule.world.as_mut().unwrap();
            if world.next_is_free() {
                world.next(Point::Idle);
                return true;
            }
            schedule.main_turn = !world.is_done();
            schedule.quiet = world.is_done();
            notify();
            false
        });
        if !again {
            return real(timeout);
        }
    }
}

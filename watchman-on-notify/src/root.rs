//! A watched directory: what is known about its files, kept up to date through Notify.

use crate::value::Value;
use notify::{
    Event, EventKind, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher,
    event::{CreateKind, ModifyKind, RenameMode},
};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    ffi::OsStr,
    fs,
    ops::Bound,
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// How much to believe of what Notify says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Belief {
    /// Only that something may have changed there. New directories are read, like Watchman does.
    Hint,
    /// Everything. Only the paths that events name are looked at.
    Trust,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub start: u64,
    pub pid: u32,
    pub root: u64,
    pub ticks: u64,
}

impl Clock {
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.strip_prefix("c:")?.split(':');
        let clock = Self {
            start: parts.next()?.parse().ok()?,
            pid: parts.next()?.parse().ok()?,
            root: parts.next()?.parse().ok()?,
            ticks: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(clock)
    }
}

impl std::fmt::Display for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "c:{}:{}:{}:{}",
            self.start, self.pid, self.root, self.ticks
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct At {
    pub ticks: u64,
    pub time: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stat {
    pub mode: u32,
    pub size: i64,
    pub atime: (i64, i64),
    pub mtime: (i64, i64),
    pub ctime: (i64, i64),
    pub ino: u64,
    pub dev: u64,
    pub nlink: u64,
    pub uid: u32,
    pub gid: u32,
}

impl Stat {
    fn of(path: &Path) -> std::io::Result<Self> {
        let meta = fs::symlink_metadata(path)?;
        Ok(Self {
            mode: meta.mode(),
            size: meta.size() as i64,
            atime: (meta.atime(), meta.atime_nsec()),
            mtime: (meta.mtime(), meta.mtime_nsec()),
            ctime: (meta.ctime(), meta.ctime_nsec()),
            ino: meta.ino(),
            dev: meta.dev(),
            nlink: meta.nlink(),
            uid: meta.uid(),
            gid: meta.gid(),
        })
    }

    /// Whether something changed, other than being read.
    fn differs(&self, other: &Self) -> bool {
        Self {
            atime: (0, 0),
            ..*self
        } != Self {
            atime: (0, 0),
            ..*other
        }
    }

    pub fn kind(&self) -> u8 {
        match self.mode & libc::S_IFMT {
            libc::S_IFDIR => b'd',
            libc::S_IFREG => b'f',
            libc::S_IFLNK => b'l',
            libc::S_IFBLK => b'b',
            libc::S_IFCHR => b'c',
            libc::S_IFIFO => b'p',
            libc::S_IFSOCK => b's',
            _ => b'?',
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub exists: bool,
    pub stat: Stat,
    pub observed: At,
    pub created: At,
    /// When it was seen to be gone.
    deleted: Option<Instant>,
}

#[derive(Default)]
struct Hashes {
    /// The most recently used is last.
    known: Vec<(Vec<u8>, Stat, String)>,
    hits: i64,
    misses: i64,
    stored: i64,
}

pub struct View {
    path: PathBuf,
    start: u64,
    number: u64,
    /// By path from the root.
    pub nodes: BTreeMap<Vec<u8>, Node>,
    /// What changed after the first crawl, oldest first. Entries whose node changed again since
    /// are out of date.
    recent: Vec<(u64, Vec<u8>)>,
    pub ticks: u64,
    /// Clocks before this are too old, as deletions since were forgotten.
    pub aged_out: u64,
    pub cursors: HashMap<String, u64>,
    pub recrawls: u64,
    pub recrawl_reason: String,
    ignored: HashSet<Vec<u8>>,
    ignored_vcs: HashSet<Vec<u8>>,
    cookie_prefix: Vec<u8>,
    hashes: Mutex<Hashes>,
    most_hashes: usize,
    /// Hash files before anyone asks.
    warm: bool,
    /// Where cookies go now.
    cookie_place: Vec<u8>,
    cookies: HashSet<Vec<u8>>,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn parent(path: &[u8]) -> &[u8] {
    path.iter()
        .rposition(|&byte| byte == b'/')
        .map_or(b"", |slash| &path[..slash])
}

impl View {
    pub fn clock(&self) -> Clock {
        Clock {
            start: self.start,
            pid: std::process::id(),
            root: self.number,
            ticks: self.ticks,
        }
    }

    pub fn knows(&self, clock: &Clock) -> bool {
        Clock { ticks: 0, ..*clock }
            == Clock {
                ticks: 0,
                ..self.clock()
            }
            && clock.ticks >= self.aged_out
    }

    fn at(&self) -> At {
        At {
            ticks: self.ticks,
            time: now(),
        }
    }

    fn full(&self, path: &[u8]) -> PathBuf {
        if path.is_empty() {
            self.path.clone()
        } else {
            self.path.join(OsStr::from_bytes(path))
        }
    }

    pub fn below<'a>(
        &'a self,
        path: &[u8],
    ) -> impl Iterator<Item = (&'a Vec<u8>, &'a Node)> + use<'a> {
        let prefix = if path.is_empty() {
            vec![]
        } else {
            [path, b"/"].concat()
        };
        self.nodes
            .range((Bound::Excluded(prefix.clone()), Bound::Unbounded))
            .take_while(move |(name, _)| name.starts_with(&prefix))
    }

    /// Notes that a path has changed in this tick.
    fn changed(&mut self, path: &[u8]) {
        if self.ticks == 1 {
            return;
        }
        self.recent.push((self.ticks, path.to_vec()));
        if self.recent.len() > 2 * self.nodes.len() + 1024 {
            let nodes = &self.nodes;
            self.recent.retain(|(ticks, path)| {
                nodes
                    .get(path)
                    .is_some_and(|node| node.observed.ticks == *ticks)
            });
            self.recent.sort_unstable();
            self.recent.dedup();
        }
    }

    /// What changed after a tick, by path.
    pub fn since(&self, ticks: u64) -> Vec<(&Vec<u8>, &Node)> {
        if ticks == 0 {
            return self.nodes.iter().collect();
        }
        let first = self.recent.partition_point(|(at, _)| *at <= ticks);
        let mut paths: Vec<_> = self.recent[first..].iter().map(|(_, path)| path).collect();
        paths.sort_unstable();
        paths.dedup();
        paths
            .into_iter()
            .filter_map(|path| self.nodes.get_key_value(path))
            .collect()
    }

    pub fn has_children(&self, path: &[u8]) -> bool {
        self.below(path).any(|(_, node)| node.exists)
    }

    fn is_cookie(&self, path: &[u8]) -> bool {
        let name = path.rsplit(|&byte| byte == b'/').next().unwrap();
        self.cookies.contains(path)
            || (name.starts_with(&self.cookie_prefix) && parent(path) == self.cookie_place)
    }

    /// A name for a new cookie. They go into the directory of version control if there is one.
    fn new_cookie(&mut self, serial: u64) -> Vec<u8> {
        let place = [".hg", ".git", ".svn", ".sl", ".jj"]
            .into_iter()
            .map(str::as_bytes)
            .find(|name| {
                self.ignored_vcs.contains(*name)
                    && !self.ignored.contains(*name)
                    && self.full(name).is_dir()
            });
        self.cookie_place = place.unwrap_or_default().to_vec();
        let mut cookie = self.cookie_place.clone();
        if !cookie.is_empty() {
            cookie.push(b'/');
        }
        cookie.extend(&self.cookie_prefix);
        cookie.extend(serial.to_string().bytes());
        self.cookies.insert(cookie.clone());
        cookie
    }

    /// Hashes what isn't hashed yet, if that's wanted.
    fn warm_up(&self) {
        if !self.warm {
            return;
        }
        for (path, node) in &self.nodes {
            let known =
                |known: &(Vec<u8>, Stat, String)| known.0 == *path && !known.1.differs(&node.stat);
            let known = self.hashes.lock().unwrap().known.iter().any(known);
            if !known {
                self.hash(path, node);
            }
        }
    }

    /// Ignored directories, and what is deep in those of version control.
    fn is_ignored(&self, path: &[u8]) -> bool {
        let mut at = path;
        while !at.is_empty() {
            if self.ignored.contains(at) {
                return true;
            }
            if at != path && self.ignored_vcs.contains(parent(at)) && !parent(at).is_empty() {
                return true;
            }
            at = parent(at);
        }
        false
    }

    /// Looks at one path. Returns whether it's a directory that wasn't there before.
    fn look(&mut self, path: &[u8]) -> bool {
        if path.is_empty() || self.is_ignored(path) || self.is_cookie(path) {
            return false;
        }
        let Ok(stat) = Stat::of(&self.full(path)) else {
            self.gone(path);
            return false;
        };
        let at = self.at();
        let is_dir = stat.kind() == b'd';
        match self.nodes.get_mut(path) {
            Some(node) if node.exists => {
                let replaced = node.stat.kind() != stat.kind()
                    || (is_dir && (node.stat.ino, node.stat.dev) != (stat.ino, stat.dev));
                if node.stat.differs(&stat) {
                    let was_dir = node.stat.kind() == b'd';
                    if node.stat.kind() != stat.kind() {
                        node.created = at;
                    }
                    node.stat = stat;
                    node.observed = at;
                    self.changed(path);
                    if replaced && was_dir {
                        self.gone_below(path);
                    }
                }
                replaced && is_dir
            }
            Some(node) => {
                *node = Node {
                    exists: true,
                    stat,
                    observed: at,
                    created: at,
                    deleted: None,
                };
                self.changed(path);
                is_dir
            }
            None => {
                let node = Node {
                    exists: true,
                    stat,
                    observed: at,
                    created: at,
                    deleted: None,
                };
                self.nodes.insert(path.to_vec(), node);
                self.changed(path);
                is_dir
            }
        }
    }

    fn gone(&mut self, path: &[u8]) {
        let at = self.at();
        if let Some(node) = self.nodes.get_mut(path)
            && node.exists
        {
            node.exists = false;
            node.observed = at;
            node.deleted = Some(Instant::now());
            self.changed(path);
        }
        self.gone_below(path);
    }

    fn gone_below(&mut self, path: &[u8]) {
        let below: Vec<_> = self
            .below(path)
            .filter(|(_, node)| node.exists)
            .map(|(path, _)| path.clone())
            .collect();
        for path in below {
            let at = self.at();
            let node = self.nodes.get_mut(&path).unwrap();
            node.exists = false;
            node.observed = at;
            node.deleted = Some(Instant::now());
            self.changed(&path);
        }
    }

    /// Reads a directory, and those below.
    fn crawl(&mut self, path: &[u8]) {
        let mut present = HashSet::new();
        for entry in fs::read_dir(self.full(path))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name();
            let path = if path.is_empty() {
                name.as_bytes().to_vec()
            } else {
                [path, b"/", name.as_bytes()].concat()
            };
            self.look(&path);
            if self
                .nodes
                .get(&path)
                .is_some_and(|node| node.exists && node.stat.kind() == b'd')
            {
                self.crawl(&path);
            }
            present.insert(path);
        }
        let missing: Vec<_> = self
            .below(path)
            .filter(|(name, node)| node.exists && parent(name) == path && !present.contains(*name))
            .map(|(name, _)| name.clone())
            .collect();
        missing.iter().for_each(|path| self.gone(path));
    }

    /// Forgets files that are long gone.
    pub fn age_out(&mut self, age: Duration) {
        let old: Vec<_> = self
            .nodes
            .iter()
            .filter(|(_, node)| {
                node.deleted
                    .is_some_and(|at| !node.exists && at.elapsed() >= age)
            })
            .map(|(path, node)| (path.clone(), node.observed.ticks))
            .collect();
        for (path, ticks) in old {
            self.nodes.remove(&path);
            self.aged_out = self.aged_out.max(ticks);
        }
        let aged_out = self.aged_out;
        self.cursors.retain(|_, ticks| *ticks >= aged_out);
    }

    pub fn hash_stats(&self) -> [(&'static str, i64); 5] {
        let hashes = self.hashes.lock().unwrap();
        [
            ("size", hashes.known.len() as i64),
            ("cacheHit", hashes.hits),
            ("cacheMiss", hashes.misses),
            ("cacheStore", hashes.stored),
            ("cacheLoad", hashes.misses),
        ]
    }

    fn hash(&self, path: &[u8], node: &Node) -> Value {
        if !node.exists || node.stat.kind() != b'f' {
            return Value::Null;
        }
        let mut hashes = self.hashes.lock().unwrap();
        let same =
            |known: &(Vec<u8>, Stat, String)| known.0 == path && !known.1.differs(&node.stat);
        if let Some(index) = hashes.known.iter().position(same) {
            let known = hashes.known.remove(index);
            let hash = known.2.clone();
            hashes.known.push(known);
            hashes.hits += 1;
            return hash.into();
        }
        hashes.misses += 1;
        match fs::read(self.full(path)) {
            Ok(content) => {
                let hash: String = Sha1::digest(content)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                hashes.known.push((path.to_vec(), node.stat, hash.clone()));
                if hashes.known.len() > self.most_hashes {
                    hashes.known.remove(0);
                }
                hashes.stored += 1;
                hash.into()
            }
            Err(error) => Value::Object(vec![("error".into(), error.to_string().into())]),
        }
    }

    /// `name` is what to call it, and `path` is from the root.
    pub fn field(&self, field: &str, name: &[u8], path: &[u8], node: &Node, new: bool) -> Value {
        let time = |(seconds, nanos): (i64, i64), unit: &str| match unit {
            "" => Value::Int(seconds),
            "_ms" => Value::Int(seconds * 1000 + nanos / 1_000_000),
            "_us" => Value::Int(seconds * 1_000_000 + nanos / 1000),
            "_ns" => Value::Int(seconds * 1_000_000_000 + nanos),
            _ => Value::Real(seconds as f64 + nanos as f64 / 1e9),
        };
        let clock = |at: At| {
            Clock {
                ticks: at.ticks,
                ..self.clock()
            }
            .to_string()
            .into()
        };
        let stat = &node.stat;
        match field {
            "name" => Value::Bytes(name.to_vec()),
            "exists" => node.exists.into(),
            "new" => new.into(),
            "size" => stat.size.into(),
            "mode" => i64::from(stat.mode).into(),
            "uid" => i64::from(stat.uid).into(),
            "gid" => i64::from(stat.gid).into(),
            "ino" => (stat.ino as i64).into(),
            "dev" => (stat.dev as i64).into(),
            "nlink" => (stat.nlink as i64).into(),
            "type" => char::from(stat.kind()).to_string().into(),
            "cclock" => clock(node.created),
            "oclock" => clock(node.observed),
            "symlink_target" => match fs::read_link(self.full(path)) {
                Ok(target) if node.exists => Value::Bytes(target.as_os_str().as_bytes().to_vec()),
                _ => Value::Null,
            },
            "content.sha1hex" => self.hash(path, node),
            _ => match field.split_at(5) {
                ("atime", unit) => time(stat.atime, unit),
                ("mtime", unit) => time(stat.mtime, unit),
                (_, unit) => time(stat.ctime, unit),
            },
        }
    }
}

/// What is done with a root after its files settled.
pub trait Listener: Send + Sync {
    /// Nothing has changed for a moment.
    fn settled(&self, root: &Arc<Root>);
    /// The root is gone, or can't be watched any longer.
    fn canceled(&self, root: &Arc<Root>);
}

pub struct Root {
    pub path: PathBuf,
    /// None once it stopped.
    watcher: Mutex<Option<RecommendedWatcher>>,

    pub config: Value,
    view: Mutex<View>,
    /// The names of cookies that were seen.
    cookies: Mutex<HashSet<Vec<u8>>>,
    cookie_seen: Condvar,
    events: mpsc::Sender<Message>,
    pub canceled: Mutex<Option<String>>,
    pub last_used: Mutex<Instant>,
    last_change: Mutex<Instant>,
}

enum Message {
    Event(notify::Result<Event>),
    Recrawl(String, mpsc::Sender<()>),
    /// Wake up the listener even if nothing changed.
    Settle,
    /// Say when everything before this has been applied.
    Reached(mpsc::Sender<()>),
    Stop,
}

fn strings(config: &Value, key: &str) -> Result<Option<HashSet<Vec<u8>>>, String> {
    let error = || format!("{key} must be an array of strings");
    let Some(value) = config.get(key) else {
        return Ok(None);
    };
    value
        .array()
        .ok_or_else(error)?
        .iter()
        .map(|value| value.bytes().map(<[u8]>::to_vec))
        .collect::<Option<_>>()
        .map(Some)
        .ok_or_else(error)
}

impl Root {
    /// Starts watching, and reads everything.
    pub fn new(
        path: &Path,
        config: Value,
        global: &Value,
        start: u64,
        belief: Belief,
        listener: Arc<dyn Listener>,
    ) -> Result<Arc<Self>, String> {
        static NUMBER: AtomicU64 = AtomicU64::new(1);
        let setting = |key| match strings(&config, key)? {
            None => strings(global, key),
            some => Ok(some),
        };
        let ignored = setting("ignore_dirs")?.unwrap_or_default();
        let ignored_vcs = setting("ignore_vcs")?.unwrap_or_else(|| {
            [".git", ".svn", ".hg", ".sl", ".jj"]
                .iter()
                .map(|name| name.as_bytes().to_vec())
                .collect()
        });
        let mut host = [0u8; 256];
        // SAFETY: the buffer is as long as it says.
        unsafe { libc::gethostname(host.as_mut_ptr().cast(), host.len() - 1) };
        let host = String::from_utf8_lossy(host.split(|&byte| byte == 0).next().unwrap());
        let settle = config
            .get("settle")
            .or_else(|| global.get("settle"))
            .and_then(Value::int);
        let settle = Duration::from_millis(settle.unwrap_or(20).max(1) as u64);

        let mut view = View {
            path: path.into(),
            start,
            number: NUMBER.fetch_add(1, Ordering::Relaxed),
            nodes: BTreeMap::new(),
            recent: vec![],
            ticks: 1,
            aged_out: 0,
            cursors: HashMap::new(),
            recrawls: 0,
            recrawl_reason: String::new(),
            ignored,
            ignored_vcs,
            cookie_prefix: format!(".watchman-cookie-{host}-{}-", std::process::id()).into(),
            hashes: Mutex::default(),
            most_hashes: config
                .get("content_hash_max_items")
                .and_then(Value::int)
                .map_or(128 * 1024, |most| most.max(1) as usize),
            warm: config
                .get("content_hash_warming")
                .is_some_and(Value::is_true),
            cookie_place: vec![],
            cookies: HashSet::new(),
        };

        let (events, receiver) = mpsc::channel();
        let sender = events.clone();
        let mut watcher = RecommendedWatcher::new(
            move |event| {
                let _ = sender.send(Message::Event(event));
            },
            // Without what only reads. A crawl opens every directory, which would all be reported.
            notify::Config::default()
                .with_follow_symlinks(false)
                .with_event_kinds(EventKindMask::CORE),
        )
        .map_err(|error| error.to_string())?;
        watcher
            .watch(path, RecursiveMode::Recursive)
            .map_err(|error| error.to_string())?;
        view.new_cookie(0);
        view.crawl(b"");

        let root = Arc::new(Self {
            path: path.into(),

            config,
            view: Mutex::new(view),
            cookies: Mutex::default(),
            cookie_seen: Condvar::new(),
            watcher: Mutex::new(Some(watcher)),
            events,
            canceled: Mutex::new(None),
            last_used: Mutex::new(Instant::now()),
            last_change: Mutex::new(Instant::now()),
        });
        let thread = root.clone();
        std::thread::spawn(move || {
            thread.follow(&receiver, settle, belief, &*listener);
            *thread.watcher.lock().unwrap() = None;
        });
        Ok(root)
    }

    pub fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap()
    }

    pub fn stop(&self, why: &str) {
        self.canceled.lock().unwrap().get_or_insert(why.into());
        let _ = self.events.send(Message::Stop);
        self.cookie_seen.notify_all();
    }

    pub fn nudge(&self) {
        let _ = self.events.send(Message::Settle);
    }

    pub fn recrawl(&self, reason: &str) {
        let (done, wait) = mpsc::channel();
        if self
            .events
            .send(Message::Recrawl(reason.into(), done))
            .is_ok()
        {
            let _ = wait.recv();
        }
    }

    fn follow(
        self: &Arc<Self>,
        receiver: &mpsc::Receiver<Message>,
        settle: Duration,
        belief: Belief,
        listener: &dyn Listener,
    ) {
        let mut unsettled = true;
        let mut identity = Stat::of(&self.path).map(|stat| (stat.dev, stat.ino)).ok();
        loop {
            let limit = if unsettled {
                settle
            } else {
                Duration::from_secs(3600)
            };
            let first = match receiver.recv_timeout(limit) {
                Ok(message) => message,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if unsettled {
                        unsettled = false;
                        self.view().warm_up();
                        listener.settled(self);
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            let mut cookies = vec![];
            let mut done = vec![];
            // Another directory may already be in its place.
            let mut removed = false;
            {
                let mut view = self.view();
                view.ticks += 1;
                let mut parents = BTreeSet::new();
                for message in std::iter::once(first).chain(receiver.try_iter()) {
                    match message {
                        Message::Stop => {
                            drop(view);
                            listener.canceled(self);
                            return;
                        }
                        Message::Settle => {}
                        Message::Reached(sender) => done.push(sender),
                        Message::Recrawl(reason, sender) => {
                            view.recrawls += 1;
                            view.recrawl_reason = reason;
                            view.crawl(b"");
                            done.push(sender);
                        }
                        Message::Event(Ok(event)) => {
                            removed |= matches!(event.kind, EventKind::Remove(_))
                                && event.paths.contains(&self.path);
                            self.apply(&mut view, &event, belief, &mut cookies, &mut parents);
                        }
                        Message::Event(Err(_)) => view.crawl(b""),
                    }
                }
                // Something in them appeared or went away, which changes them too.
                for path in parents {
                    view.look(&path);
                }
            }
            if !cookies.is_empty() {
                self.cookies.lock().unwrap().extend(cookies);
                self.cookie_seen.notify_all();
            }
            if removed || !self.path.is_dir() {
                self.canceled
                    .lock()
                    .unwrap()
                    .get_or_insert("root dir was removed".into());
                self.cookie_seen.notify_all();
                listener.canceled(self);
                return;
            }
            self.follow_replacement(&mut identity);
            // Last, so that whoever waits knows about a removed root too.
            for sender in done {
                let _ = sender.send(());
            }
            *self.last_change.lock().unwrap() = Instant::now();
            unsettled = true;
        }
    }

    fn apply(
        &self,
        view: &mut View,
        event: &Event,
        belief: Belief,
        cookies: &mut Vec<Vec<u8>>,
        parents: &mut BTreeSet<Vec<u8>>,
    ) {
        if std::env::var_os("WATCHMAN_TRACE").is_some() {
            eprintln!("{:?} {:?}", event.kind, event.paths);
        }
        if event.need_rescan() {
            view.crawl(b"");
            return;
        }
        if matches!(event.kind, EventKind::Access(_)) {
            return;
        }
        for (index, path) in event.paths.iter().enumerate() {
            let Ok(path) = path.strip_prefix(&self.path) else {
                continue;
            };
            let path = path.as_os_str().as_bytes();
            if view.is_cookie(path) {
                if !event.kind.is_remove() {
                    cookies.push(path.to_vec());
                }
                continue;
            }
            let new_dir = view.look(path);
            let structural = matches!(
                event.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(ModifyKind::Name(_))
            );
            if structural {
                parents.insert(parent(path).to_vec());
            }
            let is_dir = view
                .nodes
                .get(path)
                .is_some_and(|node| node.exists && node.stat.kind() == b'd');
            // A directory that was moved here comes with what was in it, which no watcher reports.
            let moved_here = match event.kind {
                EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any)) => true,
                EventKind::Modify(ModifyKind::Name(RenameMode::Both)) => index == 1,
                _ => false,
            };
            let created = matches!(
                event.kind,
                EventKind::Create(CreateKind::Any | CreateKind::Folder)
            );
            if is_dir && (moved_here || (belief == Belief::Hint && (new_dir || created))) {
                view.crawl(path);
            }
        }
    }

    /// Waits until everything that happened before this was seen.
    pub fn sync(&self, timeout: Duration) -> Result<(), String> {
        *self.last_used.lock().unwrap() = Instant::now();
        if timeout.is_zero() {
            return self.check();
        }
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        self.check()?;
        let deadline = Instant::now() + timeout;
        let relative = self
            .view()
            .new_cookie(SERIAL.fetch_add(1, Ordering::Relaxed));
        let cookie = self.path.join(OsStr::from_bytes(&relative));
        fs::write(&cookie, b"").map_err(|error| {
            let _ = self.events.send(Message::Settle);
            format!("sync failed: creating a cookie: {error}")
        })?;
        let mut seen = self.cookies.lock().unwrap();
        loop {
            if seen.remove(&relative) {
                drop(seen);
                let _ = fs::remove_file(&cookie);
                self.catch_up();
                return Ok(());
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || self.canceled.lock().unwrap().is_some() {
                drop(seen);
                let _ = fs::remove_file(&cookie);
                let _ = self.events.send(Message::Settle);
                self.check()?;
                return Err(format!(
                    "synchronization failed: syncToNow: timed out waiting for cookie file to be observed by watcher within {} milliseconds",
                    timeout.as_millis()
                ));
            }
            seen = self.cookie_seen.wait_timeout(seen, left).unwrap().0;
        }
    }

    /// Watches the root again if another directory took its place. While something has the old one
    /// open, its removal isn't reported.
    fn follow_replacement(&self, identity: &mut Option<(u64, u64)>) {
        let now = Stat::of(&self.path).map(|stat| (stat.dev, stat.ino)).ok();
        if now.is_none() || *identity == now {
            return;
        }
        *identity = now;
        if let Some(watcher) = &mut *self.watcher.lock().unwrap() {
            let _ = watcher.unwatch(&self.path);
            let _ = watcher.watch(&self.path, RecursiveMode::Recursive);
        }
        let mut view = self.view();
        // The new watch may have missed these, but the crawl comes after them.
        let cookies: Vec<_> = view
            .cookies
            .iter()
            .filter(|cookie| view.full(cookie).exists())
            .cloned()
            .collect();
        view.crawl(b"");
        drop(view);
        self.cookies.lock().unwrap().extend(cookies);
        self.cookie_seen.notify_all();
    }

    /// Waits for the walks of new folders, which Notify does after a whole batch of events.
    ///
    /// A cookie in the same batch is thus reported before the files of a new folder, even if they
    /// were there first. Notify's thread only answers a request between two batches, so any
    /// request will do, and this one has no effect.
    fn catch_up(&self) {
        if std::env::var_os("WATCHMAN_ONLY_COOKIES").is_some() {
            return;
        }
        if let Some(watcher) = &mut *self.watcher.lock().unwrap() {
            let _ = watcher.configure(notify::Config::default());
        }
        let (sender, receiver) = mpsc::channel();
        if self.events.send(Message::Reached(sender)).is_ok() {
            let _ = receiver.recv();
        }
    }

    fn check(&self) -> Result<(), String> {
        match &*self.canceled.lock().unwrap() {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }

    pub fn quiet_for(&self) -> Duration {
        self.last_change.lock().unwrap().elapsed()
    }
}

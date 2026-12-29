//! Commands, subscriptions, triggers, and who they belong to.

use crate::{
    query::{self, Query, Since},
    root::{Belief, Clock, Listener, Root},
    value::{self, Encoding, Value},
};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{BufReader, Write},
    os::unix::{
        ffi::OsStrExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex, RwLock, Weak,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

type Result<T> = std::result::Result<T, String>;

const VERSION: &str = "20260101.000000.0-notify";
const SETTLING_FILES: [&str; 2] = [".hg/wlock", ".git/index.lock"];

macro_rules! object {
    ($($key:literal: $value:expr),* $(,)?) => {
        Value::Object(vec![$(($key.to_string(), $value.into())),*])
    };
}

pub struct Options {
    pub socket: PathBuf,
    pub log: Option<PathBuf>,
    pub state: Option<PathBuf>,
    pub pid: Option<PathBuf>,
    pub belief: Belief,
}

struct Client {
    id: u64,
    stream: Mutex<UnixStream>,
    encoding: Mutex<Encoding>,
    /// 0 for none, 1 for errors, 2 for everything.
    log_level: AtomicU8,
}

impl Client {
    fn send(&self, message: &Value) {
        let bytes = self.encoding.lock().unwrap().encode(message);
        let _ = self.stream.lock().unwrap().write_all(&bytes);
    }
}

struct Subscription {
    name: String,
    client: Arc<Client>,
    query: Mutex<Query>,
    /// Whether anything was sent yet.
    started: AtomicBool,
    defer: Vec<String>,
    drop: Vec<String>,
    defer_vcs: bool,
    paused: AtomicBool,
}

struct State {
    name: String,
    client: u64,
}

struct Trigger {
    name: String,
    definition: Value,
    query: Mutex<Query>,
    running: AtomicBool,
}

/// A root, with what clients asked for.
struct Watch {
    root: Arc<Root>,
    subscriptions: Mutex<Vec<Arc<Subscription>>>,
    triggers: Mutex<Vec<Arc<Trigger>>>,
    states: Mutex<Vec<State>>,
}

pub struct Server {
    options: Options,
    config: Value,
    start: u64,
    watches: RwLock<BTreeMap<PathBuf, Arc<Watch>>>,
    clients: Mutex<Vec<Weak<Client>>>,
    log: Mutex<Option<File>>,
    this: Weak<Self>,
}

impl Listener for Server {
    fn settled(&self, root: &Arc<Root>) {
        let Some(watch) = self.watches.read().unwrap().get(&root.path).cloned() else {
            return;
        };
        if !Arc::ptr_eq(&watch.root, root) {
            return;
        }
        let subscriptions = watch.subscriptions.lock().unwrap().clone();
        for subscription in subscriptions {
            if !subscription.paused.load(Ordering::Relaxed) && !watch.holds(&subscription) {
                watch.publish(&subscription);
            }
        }
        if !watch.vcs_busy() {
            let triggers = watch.triggers.lock().unwrap().clone();
            triggers
                .iter()
                .for_each(|trigger| self.fire(&watch, trigger));
        }
    }

    fn canceled(&self, root: &Arc<Root>) {
        let watch = {
            let mut watches = self.watches.write().unwrap();
            match watches.get(&root.path) {
                Some(watch) if Arc::ptr_eq(&watch.root, root) => watches.remove(&root.path),
                _ => None,
            }
        };
        if let Some(watch) = watch {
            watch.cancel();
            self.save();
        }
        self.log(&format!("root: final ref on {}", root.path.display()));
    }
}

impl Watch {
    fn holds(&self, subscription: &Subscription) -> bool {
        let states = self.states.lock().unwrap();
        let held = |names: &[String]| states.iter().any(|state| names.contains(&state.name));
        held(&subscription.defer)
            || held(&subscription.drop)
            || (subscription.defer_vcs && self.vcs_busy())
    }

    fn vcs_busy(&self) -> bool {
        SETTLING_FILES
            .iter()
            .any(|file| self.root.path.join(file).exists())
    }

    fn unilateral(&self, subscription: &Subscription) -> Value {
        object! {
            "version": VERSION,
            "unilateral": true,
            "root": path_value(&self.root.path),
            "subscription": subscription.name.clone(),
        }
    }

    /// Sends what changed since the last time. Returns whether there was anything.
    fn publish(&self, subscription: &Subscription) -> bool {
        let mut query = subscription.query.lock().unwrap();
        let mut view = self.root.view();
        let since = match &query.since {
            Some(Since::Clock(clock)) => Some(*clock),
            _ => None,
        };
        let Ok(output) = query.run(&mut view) else {
            return false;
        };
        let clock = view.clock();
        query.since = Some(Since::Clock(clock));
        let first = !subscription.started.swap(true, Ordering::Relaxed);
        if output.count == 0 && !(first && output.fresh) {
            return false;
        }
        let mut message = self.unilateral(subscription);
        message.set("clock", clock.to_string());
        message.set("is_fresh_instance", output.fresh);
        if let (Some(since), false) = (since, output.fresh) {
            message.set("since", since.to_string());
        }
        message.set("files", output.files);
        self.warn(&view, &mut message);
        drop(view);
        subscription.client.send(&message);
        true
    }

    fn warn(&self, view: &crate::root::View, message: &mut Value) {
        let quiet = self
            .root
            .config
            .get("suppress_recrawl_warnings")
            .is_some_and(Value::is_true);
        if view.recrawls > 0 && !quiet {
            message.set(
                "warning",
                format!(
                    "Recrawled this watch {} times, most recently because:\n{}\nTo resolve, please \
                     review the information on\nhttps://facebook.github.io/watchman/docs/troubleshooting.html#recrawl",
                    view.recrawls, view.recrawl_reason
                ),
            );
        }
    }

    fn cancel(&self) {
        for subscription in std::mem::take(&mut *self.subscriptions.lock().unwrap()) {
            let mut message = self.unilateral(&subscription);
            message.set("canceled", true);
            subscription.client.send(&message);
        }
    }

    fn announce(&self, what: &str, state: &str, metadata: Option<&Value>, abandoned: bool) {
        let clock = self.root.view().clock().to_string();
        for subscription in self.subscriptions.lock().unwrap().iter() {
            let mut message = self.unilateral(subscription);
            message.set(what, state);
            message.set("clock", clock.clone());
            if let Some(metadata) = metadata {
                message.set("metadata", metadata.clone());
            }
            if abandoned {
                message.set("abandoned", true);
            }
            subscription.client.send(&message);
        }
    }

    fn leave(&self, state: &str, metadata: Option<&Value>, abandoned: bool) {
        self.states
            .lock()
            .unwrap()
            .retain(|other| other.name != state);
        let clock = self.root.view().clock();
        for subscription in self.subscriptions.lock().unwrap().iter() {
            if subscription.drop.iter().any(|name| name == state) {
                subscription.query.lock().unwrap().since = Some(Since::Clock(clock));
            }
        }
        self.announce("state-leave", state, metadata, abandoned);
        self.root.nudge();
    }
}

fn path_value(path: &Path) -> Value {
    Value::Bytes(path.as_os_str().as_bytes().to_vec())
}

fn read_config(path: &Path) -> Result<Value> {
    match fs::read(path) {
        Err(_) => Ok(Value::Object(vec![])),
        Ok(bytes) => match serde_json::from_slice(&bytes).map(Value::from_json) {
            Ok(value @ Value::Object(_)) => Ok(value),
            Ok(_) => Err(format!(
                "failed to parse json from {}: expected an object",
                path.display()
            )),
            Err(error) => Err(format!(
                "failed to parse json from {}: {error}",
                path.display()
            )),
        },
    }
}

const COMMANDS: &[&str] = &[
    "clock",
    "debug-ageout",
    "debug-contenthash",
    "debug-get-asserted-states",
    "debug-get-subscriptions",
    "debug-recrawl",
    "debug-root-status",
    "debug-set-subscriptions-paused",
    "debug-show-cursors",
    "find",
    "flush-subscriptions",
    "get-config",
    "get-log",
    "get-pid",
    "get-sockname",
    "global-log-level",
    "list-capabilities",
    "log",
    "log-level",
    "query",
    "shutdown-server",
    "since",
    "state-enter",
    "state-leave",
    "subscribe",
    "trigger",
    "trigger-del",
    "trigger-list",
    "unsubscribe",
    "version",
    "watch",
    "watch-del",
    "watch-del-all",
    "watch-list",
    "watch-project",
];

fn capabilities() -> Vec<String> {
    let mut all: Vec<String> = COMMANDS.iter().map(|name| format!("cmd-{name}")).collect();
    all.extend(query::FIELDS.iter().map(|name| format!("field-{name}")));
    let terms = [
        "allof", "anyof", "dirname", "empty", "exists", "false", "idirname", "imatch", "iname",
        "ipcre", "match", "name", "not", "pcre", "since", "size", "suffix", "true", "type",
    ];
    all.extend(terms.iter().map(|name| format!("term-{name}")));
    all.extend(
        [
            "bser-v2",
            "clock-sync-timeout",
            "dedup_results",
            "glob_generator",
            "relative_root",
            "suffix-set",
            "wildmatch",
            "wildmatch-multislash",
            "watcher-notify",
        ]
        .map(String::from),
    );
    all.sort();
    all
}

/// Done after the response was sent.
type After = Box<dyn FnOnce()>;

impl Server {
    pub fn run(options: Options) -> std::io::Result<()> {
        let config =
            std::env::var_os("WATCHMAN_CONFIG_FILE").unwrap_or_else(|| "/etc/watchman.json".into());
        let config = read_config(Path::new(&config)).unwrap_or_else(|error| {
            eprintln!("{error}");
            Value::Object(vec![])
        });
        let log = options
            .log
            .as_ref()
            .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
        if let Some(path) = &options.pid {
            fs::write(path, std::process::id().to_string())?;
        }
        let _ = fs::remove_file(&options.socket);
        let listener = UnixListener::bind(&options.socket)?;
        let server = Arc::new_cyclic(|this| Self {
            options,
            config,
            start: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            watches: RwLock::default(),
            clients: Mutex::default(),
            log: Mutex::new(log),
            this: this.clone(),
        });
        server.log(&format!("Watchman {VERSION} on Notify starting up"));
        server.restore();
        let reaper = server.clone();
        std::thread::spawn(move || reaper.reap());
        static CLIENT: AtomicU64 = AtomicU64::new(1);
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let Ok(writer) = stream.try_clone() else {
                continue;
            };
            let client = Arc::new(Client {
                id: CLIENT.fetch_add(1, Ordering::Relaxed),
                stream: Mutex::new(writer),
                encoding: Mutex::new(Encoding::Json),
                log_level: AtomicU8::new(0),
            });
            let mut clients = server.clients.lock().unwrap();
            clients.retain(|client| client.strong_count() > 0);
            clients.push(Arc::downgrade(&client));
            drop(clients);
            let server = server.clone();
            std::thread::spawn(move || server.serve(&client, stream));
        }
        Ok(())
    }

    fn log(&self, message: &str) {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let line = format!("{}.{:03}: {message}\n", now.as_secs(), now.subsec_millis());
        if let Some(log) = &mut *self.log.lock().unwrap() {
            let _ = log.write_all(line.as_bytes());
        } else {
            eprint!("{line}");
        }
        self.tell(2, "debug", &line);
    }

    fn tell(&self, level: u8, name: &str, line: &str) {
        let clients: Vec<_> = self
            .clients
            .lock()
            .unwrap()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for client in clients {
            if client.log_level.load(Ordering::Relaxed) >= level {
                client.send(&object! {
                    "log": line, "level": name, "unilateral": true, "version": VERSION,
                });
            }
        }
    }

    fn serve(self: &Arc<Self>, client: &Arc<Client>, stream: UnixStream) {
        let mut input = BufReader::new(stream);
        loop {
            let (encoding, request) = match value::read(&mut input) {
                Ok(Some(message)) => message,
                Ok(None) => break,
                Err(error) => {
                    client.send(&object! {
                        "version": VERSION,
                        "error": format!("invalid json at position 0: {error}"),
                    });
                    break;
                }
            };
            *client.encoding.lock().unwrap() = encoding;
            let mut after: Option<After> = None;
            let response = match self.command(client, &request, &mut after) {
                Ok(mut response) => {
                    if let Value::Object(entries) = &mut response {
                        entries.insert(0, ("version".into(), VERSION.into()));
                    }
                    response
                }
                Err(error) => object! {"version": VERSION, "error": error},
            };
            client.send(&response);
            if let Some(after) = after {
                after();
            }
        }
        for watch in self.watches.read().unwrap().values() {
            watch
                .subscriptions
                .lock()
                .unwrap()
                .retain(|sub| sub.client.id != client.id);
            let states: Vec<_> = watch
                .states
                .lock()
                .unwrap()
                .iter()
                .filter(|state| state.client == client.id)
                .map(|state| state.name.clone())
                .collect();
            states
                .iter()
                .for_each(|state| watch.leave(state, None, true));
        }
    }

    fn setting(&self, watch: Option<&Watch>, key: &str) -> Option<Value> {
        watch
            .and_then(|watch| watch.root.config.get(key))
            .or_else(|| self.config.get(key))
            .cloned()
    }

    /// Forgets old files and unused roots.
    fn reap(&self) {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let watches: Vec<_> = self.watches.read().unwrap().values().cloned().collect();
            for watch in watches {
                let setting = |key, default| {
                    self.setting(Some(&watch), key)
                        .and_then(|v| v.int())
                        .unwrap_or(default)
                };
                let interval = setting("gc_interval_seconds", 86400);
                let age = setting("gc_age_seconds", 86400 / 2);
                if interval > 0 {
                    watch
                        .root
                        .view()
                        .age_out(Duration::from_secs(age.max(0) as u64));
                }
                let idle = setting("idle_reap_age_seconds", 86400 * 5);
                if idle > 0
                    && watch.root.last_used.lock().unwrap().elapsed().as_secs() >= idle as u64
                    && watch.subscriptions.lock().unwrap().is_empty()
                    && watch.triggers.lock().unwrap().is_empty()
                {
                    self.log(&format!(
                        "root {} has had no activity, removing watch",
                        watch.root.path.display()
                    ));
                    watch.root.stop("the root was not used for a long time");
                }
            }
        }
    }

    fn save(&self) {
        let Some(path) = &self.options.state else {
            return;
        };
        let watched = self
            .watches
            .read()
            .unwrap()
            .values()
            .map(|watch| {
                let triggers = watch.triggers.lock().unwrap();
                let triggers = triggers.iter().map(|t| t.definition.clone()).collect();
                object! {"path": path_value(&watch.root.path), "triggers": Value::Array(triggers)}
            })
            .collect();
        let mut out = vec![];
        object! {"version": VERSION, "watched": Value::Array(watched)}.write_json(&mut out);
        let _ = fs::write(path, out);
    }

    fn restore(self: &Arc<Self>) {
        let Some(path) = &self.options.state else {
            return;
        };
        let Ok(state) = read_config(path) else { return };
        for watched in state
            .get("watched")
            .and_then(Value::array)
            .unwrap_or_default()
        {
            let Some(path) = watched.get("path").and_then(Value::bytes) else {
                continue;
            };
            let Ok(watch) = self.watch(Path::new(OsStr::from_bytes(path))) else {
                continue;
            };
            for trigger in watched
                .get("triggers")
                .and_then(Value::array)
                .unwrap_or_default()
            {
                let _ = self.add_trigger(&watch, trigger);
            }
        }
    }

    fn resolve(path: &Path) -> Result<PathBuf> {
        if !path.is_absolute() {
            return Err(format!(
                "unable to resolve root {0}: path \"{0}\" must be absolute",
                path.display()
            ));
        }
        fs::canonicalize(path).map_err(|error| {
            let error = error.to_string();
            let error = error.split(" (os").next().unwrap_or_default();
            format!("unable to resolve root {0}: {error}: {0}", path.display())
        })
    }

    fn watched(&self, args: &[Value]) -> Result<Arc<Watch>> {
        let path = args.get(1).ok_or("wrong number of arguments")?;
        let path = path
            .bytes()
            .ok_or("invalid value for argument 1, expected a string naming the root dir")?;
        let given = Path::new(OsStr::from_bytes(path));
        if let Some(watch) = self.watches.read().unwrap().get(given) {
            return Ok(watch.clone());
        }
        let path = Self::resolve(given)?;
        self.watches
            .read()
            .unwrap()
            .get(&path)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "unable to resolve root {0}: directory {0} is not watched",
                    given.display()
                )
            })
    }

    fn root_files(&self) -> (Vec<String>, bool) {
        let list = |key| {
            self.config
                .get(key)
                .and_then(Value::array)
                .map(|names| names.iter().filter_map(Value::text).collect::<Vec<_>>())
        };
        if let Some(files) = list("root_files") {
            let enforced = self
                .config
                .get("enforce_root_files")
                .is_some_and(Value::is_true);
            return (
                [vec![".watchmanconfig".to_owned()], files].concat(),
                enforced,
            );
        }
        if let Some(files) = list("root_restrict_files") {
            return ([vec![".watchmanconfig".to_owned()], files].concat(), true);
        }
        (
            [".watchmanconfig", ".hg", ".git", ".svn", ".sl", ".jj"]
                .map(String::from)
                .to_vec(),
            false,
        )
    }

    fn watch(self: &Arc<Self>, path: &Path) -> Result<Arc<Watch>> {
        if path == Path::new("/") {
            return Err("unable to resolve root /: cannot watch \"/\"".into());
        }
        let path = &Self::resolve(path)?;
        let fail = |error: String| format!("unable to resolve root {}: {error}", path.display());
        if let Some(watch) = self.watches.read().unwrap().get(path) {
            return Ok(watch.clone());
        }
        if !path.is_dir() {
            return Err(fail(format!("{} is not a directory", path.display())));
        }
        if path.join("README_EDEN.txt").exists() {
            return Err(fail("this is an offline EdenFS mount".into()));
        }
        let (files, enforced) = self.root_files();
        if enforced && !files.iter().any(|file| path.join(file).exists()) {
            return Err(fail(format!(
                "Your watchman administrator has configured watchman to prevent watching path `{}`.  \
                 None of the files listed in global config root_files are present and \
                 enforce_root_files is set to true.  root_files is defined by the `{}` config file \
                 and includes {}.  One or more of these files must be present in order to allow a \
                 watch.  Try pulling and checking out a newer version of the project?",
                path.display(),
                std::env::var("WATCHMAN_CONFIG_FILE").unwrap_or_default(),
                listed(&files),
            )));
        }
        let illegal = self
            .config
            .get("illegal_fstypes")
            .and_then(Value::array)
            .unwrap_or_default();
        if !illegal.is_empty() {
            let kind = filesystem(path);
            if illegal
                .iter()
                .any(|value| value.text().as_deref() == Some(&kind))
            {
                let advice = self
                    .config
                    .get("illegal_fstypes_advice")
                    .and_then(Value::text)
                    .unwrap_or_else(|| "relocate the dir to an allowed filesystem type".into());
                return Err(fail(format!(
                    "path uses the \"{kind}\" filesystem and is disallowed by global config illegal_fstypes: {advice}"
                )));
            }
        }
        let config = read_config(&path.join(".watchmanconfig")).map_err(fail)?;
        let listener: Arc<dyn Listener> = self.clone();
        // Held until it's there, so that nobody else starts the same one.
        let mut watches = self.watches.write().unwrap();
        if let Some(watch) = watches.get(path) {
            return Ok(watch.clone());
        }
        let root = Root::new(
            path,
            config,
            &self.config,
            self.start,
            self.options.belief,
            listener,
        )
        .map_err(fail)?;
        let watch = Arc::new(Watch {
            root,
            subscriptions: Mutex::default(),
            triggers: Mutex::default(),
            states: Mutex::default(),
        });
        watches.insert(path.clone(), watch.clone());
        drop(watches);
        self.save();
        Ok(watch)
    }

    fn project(&self, path: &Path) -> Result<(PathBuf, Option<PathBuf>)> {
        let path = Self::resolve(path)?;
        let relative = |root: &Path| {
            Some(path.strip_prefix(root).unwrap().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
        };
        // A root that is already watched is as good as any.
        for ancestor in path.ancestors() {
            if self.watches.read().unwrap().contains_key(ancestor) {
                return Ok((ancestor.into(), relative(ancestor)));
            }
        }
        let (files, enforced) = self.root_files();
        // The configuration file wins, wherever it is.
        let marks = |names: &[String]| {
            path.ancestors()
                .find(|dir| names.iter().any(|name| dir.join(name).exists()))
                .map(Path::to_path_buf)
        };
        match marks(&files[..1]).or_else(|| marks(&files[1..])) {
            Some(root) => {
                let relative = relative(&root);
                Ok((root, relative))
            }
            None if enforced => Err(format!(
                "resolve_projpath: None of the files listed in global config root_files are \
                 present in path `{}` or any of its parent directories.  root_files is defined by \
                 the `{}` config file and includes {}.  One or more of these files must be \
                 present in order to allow a watch. Try pulling and checking out a newer version \
                 of the project?",
                path.display(),
                std::env::var("WATCHMAN_CONFIG_FILE").unwrap_or_default(),
                listed(&files),
            )),
            None => Ok((path, None)),
        }
    }

    fn run_query(&self, client: &Client, watch: &Watch, spec: &Value) -> Result<Value> {
        let query = Query::parse(spec, false).map_err(|error| {
            format!("watchman::QueryParseError: failed to parse query: {error}")
        })?;
        watch.root.sync(query.sync_timeout)?;
        if let Some((period, timeout)) = query.settle {
            let start = std::time::Instant::now();
            while watch.root.quiet_for() < period {
                if start.elapsed() > timeout {
                    return Err(format!(
                        "query failed: waitForSettle: timed out waiting for settle {period:?} in {timeout:?}"
                    ));
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let mut view = watch.root.view();
        if let Some(path) = &query.relative_root
            && !view.nodes.get(path).is_some_and(|node| node.exists)
            && query.since.is_none()
        {
            return Err("query failed: synchronization failed: check your relative_root".into());
        }
        let output = query.run(&mut view)?;
        let mut response = object! {
            "clock": view.clock().to_string(),
            "is_fresh_instance": output.fresh,
            "files": output.files,
            "debug": object! {"cookie_files": Value::Array(vec![])},
        };
        if let Some(id) = &query.request_id {
            let id = id.text().ok_or("request_id must be a string")?;
            self.log(&format!("[client={}] request_id = {id}", client.id));
        }
        watch.warn(&view, &mut response);
        Ok(response)
    }

    #[allow(clippy::too_many_lines)]
    fn command(
        self: &Arc<Self>,
        client: &Arc<Client>,
        request: &Value,
        after: &mut Option<After>,
    ) -> Result<Value> {
        let args = request
            .array()
            .filter(|args| !args.is_empty())
            .ok_or("invalid command (expected an array with some elements!)")?;
        let name = args[0]
            .text()
            .ok_or("invalid command: expected element 0 to be the command name")?;
        let count = |range: std::ops::RangeInclusive<usize>| {
            if range.contains(&args.len()) {
                Ok(())
            } else {
                Err(format!("wrong number of arguments to '{name}'"))
            }
        };
        match name.as_str() {
            "version" => {
                let mut response = object! {"buildinfo": "notify"};
                let Some(asked) = args.get(1) else {
                    return Ok(response);
                };
                let known = capabilities();
                let mut found = Object::default();
                let mut missing = vec![];
                for (key, required) in [("optional", false), ("required", true)] {
                    for name in asked.get(key).and_then(Value::array).unwrap_or_default() {
                        let name = name.text().unwrap_or_default();
                        let has = known.contains(&name);
                        found.0.push((name.clone(), has.into()));
                        if required && !has {
                            missing.push(name);
                        }
                    }
                }
                response.set("capabilities", Value::Object(found.0));
                if !missing.is_empty() {
                    response.set(
                        "error",
                        format!(
                            "client required capabilities [{}] not supported by this server",
                            missing.join(", ")
                        ),
                    );
                }
                Ok(response)
            }
            "list-capabilities" => Ok(object! {"capabilities": capabilities()}),
            "get-pid" => Ok(object! {"pid": i64::from(std::process::id())}),
            "get-sockname" => Ok(object! {
                "sockname": path_value(&self.options.socket),
                "unix_domain": path_value(&self.options.socket),
            }),
            "get-log" => Ok(object! {
                "log": self.options.log.as_deref().map_or(Value::Null, path_value),
            }),
            "log" | "log-level" | "global-log-level" => {
                count(if name == "log" { 3..=3 } else { 2..=2 })?;
                let level = args[1].text().unwrap_or_default();
                let number = match level.as_str() {
                    "off" => 0,
                    "error" => 1,
                    "debug" => 2,
                    _ => return Err(format!("invalid log level '{level}'")),
                };
                if name == "log" {
                    let line = args[2].text().ok_or("expected a string to log")?;
                    if let Some(log) = &mut *self.log.lock().unwrap() {
                        let _ = writeln!(log, "{line}");
                    }
                    self.tell(number.max(1), &level, &format!("{line}\n"));
                    return Ok(object! {"logged": true});
                }
                if name == "log-level" {
                    client.log_level.store(number, Ordering::Relaxed);
                }
                Ok(object! {"log_level": level})
            }
            "shutdown-server" => {
                self.save();
                let socket = self.options.socket.clone();
                *after = Some(Box::new(move || {
                    let _ = fs::remove_file(socket);
                    std::process::exit(0);
                }));
                Ok(object! {"shutdown-server": true})
            }
            "watch-list" => {
                let watches = self.watches.read().unwrap();
                Ok(object! {"roots": Value::Array(watches.keys().map(|p| path_value(p)).collect())})
            }
            "watch-del-all" => {
                let all = std::mem::take(&mut *self.watches.write().unwrap());
                for watch in all.values() {
                    watch.root.stop("the root was removed");
                    watch.cancel();
                }
                self.save();
                Ok(
                    object! {"roots": Value::Array(all.keys().map(|path| path_value(path)).collect())},
                )
            }
            "watch" | "watch-project" => {
                count(2..=2)?;
                let path = args[1].bytes().ok_or("expected a path")?;
                let path = Path::new(OsStr::from_bytes(path));
                let (path, relative) = if name == "watch" {
                    (path.to_path_buf(), None)
                } else {
                    self.project(path)?
                };
                let watch = self.watch(&path)?;
                let mut response =
                    object! {"watch": path_value(&watch.root.path), "watcher": "inotify"};
                if let Some(relative) = relative {
                    response.set("relative_path", path_value(&relative));
                }
                Ok(response)
            }
            "watch-del" => {
                count(2..=2)?;
                let watch = self.watched(args)?;
                self.watches.write().unwrap().remove(&watch.root.path);
                watch.root.stop("the root was removed");
                watch.cancel();
                self.save();
                Ok(object! {"watch-del": true, "root": path_value(&watch.root.path)})
            }
            "clock" => {
                count(2..=3)?;
                let watch = self.watched(args)?;
                if let Some(options) = args.get(2) {
                    match options.get("sync_timeout") {
                        Some(Value::Int(timeout)) if *timeout >= 0 => {
                            watch.root.sync(Duration::from_millis(*timeout as u64))?;
                        }
                        _ => return Err("sync_timeout must be an integer value >= 0".into()),
                    }
                }
                let view = watch.root.view();
                let mut response = object! {"clock": view.clock().to_string()};
                watch.warn(&view, &mut response);
                Ok(response)
            }
            "query" => {
                if args.len() != 3 {
                    return Err("wrong number of arguments for 'query'".into());
                }
                self.run_query(client, &*self.watched(args)?, &args[2])
            }
            "find" | "since" => {
                let first = if name == "find" { 2 } else { 3 };
                if args.len() < first {
                    return Err(format!("not enough arguments for '{name}'"));
                }
                let watch = self.watched(args)?;
                let (expr, _) = query::simple(&args[first..], first)
                    .map_err(|error| format!("failed to parse query: {error}"))?;
                let fields = [
                    "name", "exists", "size", "mode", "uid", "gid", "mtime", "ctime", "ino", "dev",
                    "nlink", "new", "cclock", "oclock",
                ];
                let mut spec = object! {"fields": fields.to_vec()};
                if let Some(expr) = expr {
                    spec.set("expression", expr);
                }
                if name == "since" {
                    spec.set("since", args[2].clone());
                }
                self.run_query(client, &watch, &spec)
            }
            "get-config" => Ok(object! {"config": self.watched(args)?.root.config.clone()}),
            "subscribe" => {
                if args.len() != 4 {
                    return Err("wrong number of arguments for subscribe".into());
                }
                let watch = self.watched(args)?;
                let label = args[2]
                    .text()
                    .ok_or("expected 2nd parameter to be subscription name")?;
                self.subscribe(client, &watch, label, &args[3], after)
            }
            "unsubscribe" => {
                let watch = self.watched(args)?;
                let label = args
                    .get(2)
                    .and_then(Value::text)
                    .ok_or("expected 2nd parameter to be subscription name")?;
                let mut subscriptions = watch.subscriptions.lock().unwrap();
                let before = subscriptions.len();
                subscriptions.retain(|sub| sub.name != label || sub.client.id != client.id);
                Ok(object! {"unsubscribe": label, "deleted": subscriptions.len() < before})
            }
            "flush-subscriptions" => {
                count(3..=3)?;
                self.flush(client, args)
            }
            "state-enter" | "state-leave" => {
                count(3..=3)?;
                let watch = self.watched(args)?;
                let (state, metadata, timeout) = match &args[2] {
                    options @ Value::Object(_) => (
                        options
                            .get("name")
                            .and_then(Value::text)
                            .ok_or("name must be a string")?,
                        options.get("metadata").cloned(),
                        options
                            .get("sync_timeout")
                            .and_then(Value::int)
                            .unwrap_or(60_000),
                    ),
                    value => (value.text().ok_or("expected a state name")?, None, 60_000),
                };
                let holder = watch
                    .states
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|other| other.name == state)
                    .map(|other| other.client);
                if name == "state-enter" {
                    if holder.is_some() {
                        return Err(format!("state {state} is already Asserted"));
                    }
                } else {
                    match holder {
                        None => return Err(format!("state {state} is not asserted")),
                        Some(other) if other != client.id => {
                            return Err(format!("state {state} was not asserted by this session"));
                        }
                        Some(_) => {}
                    }
                }
                watch
                    .root
                    .sync(Duration::from_millis(timeout.max(0) as u64))?;
                if name == "state-enter" {
                    // What happened before goes out first.
                    for subscription in watch.subscriptions.lock().unwrap().iter() {
                        if !watch.holds(subscription) {
                            watch.publish(subscription);
                        }
                    }
                    watch.states.lock().unwrap().push(State {
                        name: state.clone(),
                        client: client.id,
                    });
                    watch.announce("state-enter", &state, metadata.as_ref(), false);
                } else {
                    watch.leave(&state, metadata.as_ref(), false);
                }
                let clock = watch.root.view().clock().to_string();
                let mut response = object! {"root": path_value(&watch.root.path), "clock": clock};
                response.set(&name, state);
                Ok(response)
            }
            "trigger" => {
                if args.len() < 3 {
                    return Err("not enough arguments".into());
                }
                let watch = self.watched(args)?;
                let definition = trigger_definition(args)?;
                let (label, disposition) = self.add_trigger(&watch, &definition)?;
                self.save();
                Ok(object! {"triggerid": label, "disposition": disposition})
            }
            "trigger-list" => {
                let watch = self.watched(args)?;
                let triggers = watch.triggers.lock().unwrap();
                Ok(object! {
                    "triggers": Value::Array(triggers.iter().map(|t| t.definition.clone()).collect()),
                })
            }
            "trigger-del" => {
                count(3..=3)?;
                let watch = self.watched(args)?;
                let label = args[2]
                    .text()
                    .ok_or("expected 2nd parameter to be trigger name")?;
                let mut triggers = watch.triggers.lock().unwrap();
                let before = triggers.len();
                triggers.retain(|trigger| trigger.name != label);
                let deleted = triggers.len() < before;
                drop(triggers);
                self.save();
                Ok(object! {"deleted": deleted, "trigger": label})
            }
            "debug-recrawl" => {
                self.watched(args)?.root.recrawl("debug-recrawl");
                Ok(object! {"recrawl": true})
            }
            "debug-ageout" => {
                count(3..=3)?;
                let watch = self.watched(args)?;
                let age = args[2].int().ok_or("expected a number of seconds")?;
                watch
                    .root
                    .view()
                    .age_out(Duration::from_secs(age.max(0) as u64));
                Ok(object! {"ageout": true})
            }
            "debug-show-cursors" => {
                let watch = self.watched(args)?;
                let view = watch.root.view();
                let cursors = view.cursors.iter();
                Ok(object! {
                    "cursors": Value::Object(
                        cursors.map(|(name, ticks)| (name.clone(), (*ticks as i64).into())).collect(),
                    ),
                })
            }
            "debug-contenthash" => {
                let watch = self.watched(args)?;
                let stats = watch.root.view().hash_stats();
                Ok(Value::Object(
                    stats
                        .map(|(name, value)| (name.into(), value.into()))
                        .to_vec(),
                ))
            }
            "debug-get-asserted-states" => {
                let watch = self.watched(args)?;
                let states = watch.states.lock().unwrap();
                let states = states
                    .iter()
                    .map(|state| object! {"name": state.name.clone(), "state": "Asserted"})
                    .collect();
                Ok(object! {"root": path_value(&watch.root.path), "states": Value::Array(states)})
            }
            "debug-get-subscriptions" => {
                let watch = self.watched(args)?;
                let subscriptions = watch.subscriptions.lock().unwrap();
                let info = |sub: &Arc<Subscription>| {
                    object! {"info": object! {"name": sub.name.clone(), "client": sub.client.id as i64}}
                };
                Ok(object! {"subscribers": Value::Array(subscriptions.iter().map(info).collect())})
            }
            "debug-set-subscriptions-paused" => {
                let Some(Value::Object(wanted)) = args.get(1) else {
                    return Err("expected an object of names and booleans".into());
                };
                let mut paused = vec![];
                for (label, new) in wanted {
                    let new = new.is_true();
                    let found = self.watches.read().unwrap().values().find_map(|watch| {
                        let subscriptions = watch.subscriptions.lock().unwrap();
                        subscriptions
                            .iter()
                            .find(|sub| sub.name == *label && sub.client.id == client.id)
                            .cloned()
                    });
                    let sub = found.ok_or(format!(
                        "this client does not have a subscription named '{label}'"
                    ))?;
                    let old = sub.paused.swap(new, Ordering::Relaxed);
                    paused.push((label.clone(), object! {"old": old, "new": new}));
                }
                Ok(object! {"paused": Value::Object(paused)})
            }
            "debug-root-status" => {
                let watch = self.watched(args)?;
                let status = object! {
                    "path": path_value(&watch.root.path),
                    "cancelled": watch.root.canceled.lock().unwrap().is_some(),
                    "enable_parallel_crawl": false,
                    "recrawl_info": object! {"count": watch.root.view().recrawls as i64},
                    "crawl-status": "crawled",
                    "done_initial": true,
                };
                Ok(object! {"root_status": status})
            }
            _ => Err(format!(
                "watchman::CommandValidationError: failed to validate command: unknown command {name}"
            )),
        }
    }

    fn subscribe(
        self: &Arc<Self>,
        client: &Arc<Client>,
        watch: &Arc<Watch>,
        label: String,
        spec: &Value,
        after: &mut Option<After>,
    ) -> Result<Value> {
        let query = Query::parse(spec, false).map_err(|error| {
            format!("watchman::QueryParseError: failed to parse query: {error}")
        })?;
        if matches!(query.since, Some(Since::Time(_))) {
            return Err("unix timestamp since clocks are not supported for subscriptions".into());
        }
        let names = |key: &str| -> Result<Vec<String>> {
            match spec.get(key) {
                None => Ok(vec![]),
                Some(value) => value
                    .array()
                    .and_then(|names| names.iter().map(Value::text).collect())
                    .ok_or(format!("{key} field must be an array of strings")),
            }
        };
        let unique = self
            .setting(Some(watch), "enforce_unique_subscription_names")
            .is_some_and(|value| value.is_true());
        let same = |sub: &Arc<Subscription>| sub.name == label && sub.client.id == client.id;
        if unique && watch.subscriptions.lock().unwrap().iter().any(same) {
            return Err(format!("subscription name '{label}' is not unique"));
        }
        let warn = watch.subscriptions.lock().unwrap().iter().any(same);
        let subscription = Arc::new(Subscription {
            name: label.clone(),
            client: client.clone(),
            query: Mutex::new(query),
            started: AtomicBool::new(false),
            defer: names("defer")?,
            drop: names("drop")?,
            defer_vcs: spec.get("defer_vcs").is_none_or(Value::is_true),
            paused: AtomicBool::new(false),
        });
        let states: Vec<_> = {
            let states = watch.states.lock().unwrap();
            let wanted = |state: &&State| {
                subscription.defer.contains(&state.name) || subscription.drop.contains(&state.name)
            };
            states
                .iter()
                .filter(wanted)
                .map(|state| state.name.clone())
                .collect()
        };
        let clock = watch.root.view().clock().to_string();
        let mut response =
            object! {"subscribe": label.clone(), "clock": clock, "asserted-states": states};
        if warn {
            response.set(
                "warning",
                format!("subscription name '{label}' is not unique"),
            );
        }
        let watch = watch.clone();
        let id = client.id;
        *after = Some(Box::new(move || {
            let mut subscriptions = watch.subscriptions.lock().unwrap();
            subscriptions.retain(|sub| sub.name != subscription.name || sub.client.id != id);
            subscriptions.push(subscription.clone());
            drop(subscriptions);
            if !watch.holds(&subscription) {
                watch.publish(&subscription);
            }
        }));
        Ok(response)
    }

    fn flush(&self, client: &Client, args: &[Value]) -> Result<Value> {
        let watch = self.watched(args)?;
        let timeout = args[2]
            .get("sync_timeout")
            .ok_or("key 'sync_timeout' is not present in this json object")?
            .int()
            .filter(|timeout| *timeout >= 0)
            .ok_or("sync_timeout must be an integer value >= 0")?;
        let mine: Vec<_> = {
            let subscriptions = watch.subscriptions.lock().unwrap();
            subscriptions
                .iter()
                .filter(|sub| sub.client.id == client.id)
                .cloned()
                .collect()
        };
        let chosen = match args[2].get("subscriptions") {
            None => mine,
            Some(names) => {
                let error = "expected 'subscriptions' to be an array of subscription names";
                let mut chosen = vec![];
                for name in names.array().ok_or(error)? {
                    let name = name.text().ok_or(error)?;
                    if let Some(sub) = mine.iter().find(|sub| sub.name == name) {
                        chosen.push(sub.clone());
                        continue;
                    }
                    let elsewhere = self.watches.read().unwrap().values().find_map(|other| {
                        let subscriptions = other.subscriptions.lock().unwrap();
                        subscriptions
                            .iter()
                            .any(|sub| sub.name == name && sub.client.id == client.id)
                            .then(|| other.root.path.clone())
                    });
                    return Err(match elsewhere {
                        Some(root) => format!(
                            "subscription '{name}' is on root '{}' different from command root '{}'",
                            root.display(),
                            watch.root.path.display()
                        ),
                        None => format!("this client does not have a subscription named '{name}'"),
                    });
                }
                chosen
            }
        };
        watch.root.sync(Duration::from_millis(timeout as u64))?;
        let (mut synced, mut unneeded, mut dropped) = (vec![], vec![], vec![]);
        for sub in chosen {
            let drops = watch
                .states
                .lock()
                .unwrap()
                .iter()
                .any(|state| sub.drop.contains(&state.name));
            if drops {
                let clock = watch.root.view().clock();
                sub.query.lock().unwrap().since = Some(Since::Clock(clock));
                &mut dropped
            } else if watch.publish(&sub) {
                &mut synced
            } else {
                &mut unneeded
            }
            .push(sub.name.clone());
        }
        Ok(object! {"synced": synced, "no_sync_needed": unneeded, "dropped": dropped})
    }

    fn add_trigger(
        self: &Arc<Self>,
        watch: &Arc<Watch>,
        definition: &Value,
    ) -> Result<(String, &'static str)> {
        let name = definition
            .get("name")
            .and_then(Value::text)
            .ok_or("invalid or missing name")?;
        let command = definition
            .get("command")
            .and_then(Value::array)
            .unwrap_or_default();
        if command.is_empty() || command.iter().any(|part| part.bytes().is_none()) {
            return Err("invalid command array".into());
        }
        let mut spec = object! {"fields": Value::Array(vec!["name".into()])};
        for key in ["expression", "relative_root"] {
            if let Some(value) = definition.get(key) {
                spec.set(key, value.clone());
            }
        }
        match definition.get("stdin") {
            None => {}
            Some(fields @ Value::Array(_)) => spec.set("fields", fields.clone()),
            Some(value) => match value.text().as_deref() {
                Some("/dev/null" | "NAME_PER_LINE") => {}
                Some(other) => return Err(format!("invalid stdin value {other}")),
                None => return Err("invalid value for stdin".into()),
            },
        }
        if definition
            .get("max_files_stdin")
            .and_then(Value::int)
            .is_some_and(|max| max < 0)
        {
            return Err("max_files_stdin must be >= 0".into());
        }
        for stream in ["stdout", "stderr"] {
            if let Some(value) = definition.get(stream) {
                let value = value.text().ok_or(format!("{stream}: must be a string"))?;
                if !value.starts_with('>') {
                    return Err(format!(
                        "{stream}: must be prefixed with either > or >>, got {value}"
                    ));
                }
            }
        }
        let query = Query::parse(&spec, false)
            .map_err(|error| format!("failed to parse query: {error}"))?;
        let mut triggers = watch.triggers.lock().unwrap();
        let old = triggers.iter().position(|trigger| trigger.name == name);
        if old.is_some_and(|index| triggers[index].definition == *definition) {
            return Ok((name, "already_defined"));
        }
        let trigger = Arc::new(Trigger {
            name: name.clone(),
            definition: definition.clone(),
            query: Mutex::new(query),
            running: AtomicBool::new(false),
        });
        let disposition = if let Some(index) = old {
            triggers[index] = trigger;
            "replaced"
        } else {
            triggers.push(trigger);
            "created"
        };
        drop(triggers);
        watch.root.nudge();
        Ok((name, disposition))
    }

    fn fire(&self, watch: &Arc<Watch>, trigger: &Arc<Trigger>) {
        if trigger.running.load(Ordering::Acquire) {
            return;
        }
        let (since, clock, output, fields) = {
            let mut query = trigger.query.lock().unwrap();
            let mut view = watch.root.view();
            let since = match &query.since {
                Some(Since::Clock(clock)) => Some(*clock),
                _ => None,
            };
            let Ok(output) = query.run(&mut view) else {
                return;
            };
            let clock = view.clock();
            query.since = Some(Since::Clock(clock));
            (since, clock, output, query.fields.clone())
        };
        if output.count == 0 {
            return;
        }
        trigger.running.store(true, Ordering::Release);
        if let Err(error) = self.spawn(watch, trigger, since, clock, output.files, &fields) {
            self.log(&format!(
                "{}: posix_spawnp: {}: {error}",
                watch.root.path.display(),
                trigger.name
            ));
            trigger.running.store(false, Ordering::Release);
        }
    }

    fn spawn(
        &self,
        watch: &Arc<Watch>,
        trigger: &Arc<Trigger>,
        since: Option<Clock>,
        clock: Clock,
        files: Value,
        fields: &[String],
    ) -> std::io::Result<()> {
        let definition = &trigger.definition;
        let root = &watch.root.path;
        let relative = definition
            .get("relative_root")
            .and_then(Value::bytes)
            .map(|path| root.join(OsStr::from_bytes(path)));
        let base = relative.as_ref().unwrap_or(root);
        let words = definition.get("command").and_then(Value::array).unwrap();
        let mut words = words
            .iter()
            .map(|word| OsStr::from_bytes(word.bytes().unwrap()));
        let mut command = Command::new(words.next().unwrap());
        command.args(words).process_group(0);
        let Value::Array(mut files) = files else {
            unreachable!()
        };
        let names: Vec<Vec<u8>> = files
            .iter()
            .filter_map(|file| {
                file.bytes()
                    .or_else(|| file.get("name")?.bytes())
                    .map(<[u8]>::to_vec)
            })
            .collect();
        let mut overflow = false;
        if definition.get("append_files").is_some_and(Value::is_true) {
            let mut left = 128 * 1024;
            for name in &names {
                if name.len() + 1 > left {
                    overflow = true;
                    break;
                }
                left -= name.len() + 1;
                command.arg(OsStr::from_bytes(name));
            }
        }
        if let Some(max) = definition.get("max_files_stdin").and_then(Value::int)
            && files.len() > max as usize
        {
            files.truncate(max as usize);
            overflow = true;
        }
        let input = match definition.get("stdin") {
            Some(Value::Array(_)) => {
                let mut input = vec![];
                Value::Array(files).write_json(&mut input);
                input.push(b'\n');
                let _ = fields;
                Some(input)
            }
            Some(value) if value.text().as_deref() == Some("NAME_PER_LINE") => Some(
                names[..files.len()]
                    .iter()
                    .flat_map(|name| [&name[..], b"\n"].concat())
                    .collect(),
            ),
            _ => None,
        };
        let open = |stream: &str| -> std::io::Result<Stdio> {
            let Some(target) = definition.get(stream).and_then(Value::text) else {
                return Ok(match &*self.log.lock().unwrap() {
                    Some(log) => log.try_clone()?.into(),
                    None => Stdio::inherit(),
                });
            };
            let (append, path) = match target.strip_prefix(">>") {
                Some(path) => (true, path),
                None => (false, &target[1..]),
            };
            let mut options = OpenOptions::new();
            options
                .create(true)
                .write(true)
                .append(append)
                .truncate(!append);
            Ok(options.open(root.join(path))?.into())
        };
        command.stdout(open("stdout")?).stderr(open("stderr")?);
        command.stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        let chdir = definition.get("chdir").and_then(Value::bytes);
        command.current_dir(chdir.map_or(base.clone(), |path| base.join(OsStr::from_bytes(path))));
        command
            .env("WATCHMAN_ROOT", root)
            .env("WATCHMAN_TRIGGER", &trigger.name)
            .env("WATCHMAN_SOCK", &self.options.socket)
            .env("WATCHMAN_CLOCK", clock.to_string())
            .env_remove("WATCHMAN_FILES_OVERFLOW")
            .env_remove("WATCHMAN_SINCE");
        if let Some(relative) = &relative {
            command.env("WATCHMAN_RELATIVE_ROOT", relative);
        }
        if let Some(since) = since {
            command.env("WATCHMAN_SINCE", since.to_string());
        }
        if overflow {
            command.env("WATCHMAN_FILES_OVERFLOW", "true");
        }
        let mut child = command.spawn()?;
        self.log(&format!(
            "{}: posix_spawnp: {} pid={}",
            root.display(),
            trigger.name,
            child.id()
        ));
        let (watch, trigger) = (watch.clone(), trigger.clone());
        let server = self.this.clone();
        std::thread::spawn(move || {
            if let (Some(mut stdin), Some(input)) = (child.stdin.take(), input) {
                let _ = stdin.write_all(&input);
            }
            let _ = child.wait();
            trigger.running.store(false, Ordering::Release);
            if server.strong_count() > 0 {
                watch.root.nudge();
            }
        });
        Ok(())
    }
}

#[derive(Default)]
struct Object(Vec<(String, Value)>);

/// Either as given, or from the older syntax with patterns.
fn trigger_definition(args: &[Value]) -> Result<Value> {
    if let definition @ Value::Object(_) = &args[2] {
        return Ok(definition.clone());
    }
    let name = args[2].text().ok_or("invalid or missing name")?;
    let (expr, used) = query::simple(&args[3..], 3)
        .map_err(|error| format!("failed to parse query: {error}"))
        .or_else(|error| {
            // Only patterns have to be strings here.
            if args[3..].iter().any(|arg| arg.bytes() == Some(b"--")) {
                Err(error)
            } else {
                Ok((None, 0))
            }
        })?;
    let command = &args[3 + used..];
    if command.is_empty() {
        return Err("no command was specified".into());
    }
    if let Some(index) = command.iter().position(|word| word.bytes().is_none()) {
        return Err(format!(
            "failed to parse query: rule @ position {} is not a string value",
            3 + used + index
        ));
    }
    let mut definition = object! {
        "name": name,
        "append_files": true,
        "command": Value::Array(command.to_vec()),
        "stdin": vec!["name", "exists", "new", "size", "mode"],
    };
    if let Some(expr) = expr {
        definition.set("expression", expr);
    }
    Ok(definition)
}

fn filesystem(path: &Path) -> String {
    let mounts = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
    mounts
        .lines()
        .filter_map(|line| {
            let mut parts = line.split(' ');
            Some((parts.nth(1)?, parts.next()?))
        })
        .filter(|(mount, _)| path.starts_with(mount))
        .max_by_key(|(mount, _)| mount.len())
        .map_or_else(|| "unknown".into(), |(_, kind)| kind.into())
}

/// "`a`, `b`, and `c`"
fn listed(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| format!("`{name}`")).collect();
    match &names[..] {
        [names @ .., last] if !names.is_empty() => format!("{}, and {last}", names.join(", ")),
        names => names.concat(),
    }
}

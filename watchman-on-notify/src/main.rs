//! Enough of Watchman, on top of Notify, to run Watchman's own tests.

mod query;
mod root;
mod server;
mod value;

use root::Belief;
use server::{Options, Server};
use std::{
    io::{self, BufReader, Read, Write},
    os::unix::{ffi::OsStrExt, net::UnixStream},
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};
use value::{Encoding, Value};

const ROOT_COMMANDS: [&str; 20] = [
    "watch",
    "watch-project",
    "watch-del",
    "clock",
    "query",
    "find",
    "since",
    "subscribe",
    "unsubscribe",
    "trigger",
    "trigger-list",
    "trigger-del",
    "get-config",
    "state-enter",
    "state-leave",
    "flush-subscriptions",
    "debug-recrawl",
    "debug-ageout",
    "debug-show-cursors",
    "debug-root-status",
];

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1).peekable();
    let (mut foreground, mut json, mut persistent, mut spawn, mut pretty) =
        (false, false, false, true, true);
    let (mut socket, mut log, mut state, mut pid) = (None, None, None, None);
    let mut output = "json".to_owned();
    let mut command = vec![];
    let mut passed = vec![];
    while let Some(arg) = args.next() {
        if !arg.starts_with('-') || arg == "--" {
            if arg != "--" {
                command.push(arg);
            }
            command.extend(args);
            break;
        }
        let (name, mut given) = match arg.split_once('=') {
            Some((name, value)) => (name.to_owned(), Some(value.to_owned())),
            None => (arg.clone(), None),
        };
        let mut value = || given.take().or_else(|| args.next()).unwrap_or_default();
        match name.as_str() {
            "--foreground" | "-f" => foreground = true,
            "--json-command" | "-j" => json = true,
            "--persistent" | "-p" => persistent = true,
            "--no-spawn" => spawn = false,
            "--no-pretty" => pretty = false,
            "--pretty" => pretty = true,
            "--no-local" | "--no-save-state" | "-n" => {}
            "--version" | "-v" => {
                println!("20260101.000000.0-notify");
                return ExitCode::SUCCESS;
            }
            "--sockname" | "-U" | "--unix-listener-path" | "-u" => socket = Some(value()),
            "--logfile" | "-o" => log = Some(PathBuf::from(value())),
            "--statefile" => state = Some(PathBuf::from(value())),
            "--pidfile" => pid = Some(PathBuf::from(value())),
            "--output-encoding" => output = value(),
            "--log-level" | "-g" | "--server-encoding" | "--named-pipe-path" => drop(value()),
            "--test-state-dir" => {
                let user = std::env::var("USER").unwrap_or_else(|_| "root".into());
                let directory = Path::new(&value()).join(format!("{user}-state"));
                let _ = std::fs::create_dir_all(&directory);
                socket = Some(directory.join("sock").display().to_string());
                log = Some(directory.join("log"));
                state = Some(directory.join("state"));
                pid = Some(directory.join("pid"));
            }
            _ => {
                eprintln!("unknown option {name}");
                return ExitCode::FAILURE;
            }
        }
        if !matches!(
            name.as_str(),
            "-j" | "--json-command" | "-p" | "--persistent" | "--no-pretty" | "--pretty"
        ) {
            passed.push(arg);
        }
    }
    let socket = socket
        .or_else(|| std::env::var("WATCHMAN_SOCK").ok())
        .unwrap_or_else(|| {
            std::env::temp_dir()
                .join("watchman-on-notify.sock")
                .display()
                .to_string()
        });
    if foreground {
        let belief = match std::env::var("WATCHMAN_BELIEF").as_deref() {
            Ok("trust") => Belief::Trust,
            _ => Belief::Hint,
        };
        let options = Options {
            socket: socket.into(),
            log,
            state,
            pid,
            belief,
        };
        return match Server::run(options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    spawn &= std::env::var_os("WATCHMAN_NO_SPAWN").is_none();
    let request = if json {
        let mut input = vec![];
        let _ = io::stdin().read_to_end(&mut input);
        match value::read(&mut &input[..]) {
            Ok(Some((encoding, request))) => {
                // Answer in the same way.
                match encoding {
                    Encoding::Json => {}
                    Encoding::Bser1 => output = "bser".into(),
                    Encoding::Bser2 { .. } => output = "bser-v2".into(),
                }
                request
            }
            Ok(None) => return fail("failed to parse command from stdin: empty"),
            Err(error) => return fail(&format!("failed to parse command from stdin: {error}")),
        }
    } else {
        Value::Array(
            command
                .into_iter()
                .map(|word| word.parse().map_or_else(|_| Value::Text(word), Value::Int))
                .collect(),
        )
    };
    match talk(
        &socket,
        absolute(request),
        spawn,
        persistent,
        &passed,
        &output,
        pretty,
    ) {
        Ok(code) => code,
        Err(error) => fail(&format!(
            "unable to talk to your watchman on {socket}! ({error})"
        )),
    }
}

fn fail(error: &str) -> ExitCode {
    let mut out = vec![];
    let version = ("version".to_owned(), "20260101.000000.0-notify".into());
    Value::Object(vec![version, ("error".into(), error.into())]).write_json(&mut out);
    println!("{}", String::from_utf8_lossy(&out));
    ExitCode::FAILURE
}

/// The server doesn't know where the command was given.
fn absolute(mut request: Value) -> Value {
    if let Value::Array(args) = &mut request
        && args
            .first()
            .and_then(Value::text)
            .is_some_and(|name| ROOT_COMMANDS.contains(&&name[..]))
        && let Some(path) = args.get(1).and_then(Value::text)
        && !path.starts_with('/')
        && let Ok(path) = std::fs::canonicalize(&path)
    {
        args[1] = Value::Bytes(path.as_os_str().as_bytes().to_vec());
    }
    request
}

fn talk(
    socket: &str,
    request: Value,
    spawn: bool,
    persistent: bool,
    passed: &[String],
    output: &str,
    pretty: bool,
) -> io::Result<ExitCode> {
    let mut stream = match UnixStream::connect(socket) {
        Err(_) if spawn => {
            Command::new(std::env::current_exe()?)
                .arg("--foreground")
                .args(passed)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let start = Instant::now();
            loop {
                match UnixStream::connect(socket) {
                    Err(_) if start.elapsed() < Duration::from_secs(10) => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    result => break result?,
                }
            }
        }
        result => result?,
    };
    stream.write_all(&Encoding::Bser2 { capabilities: 0 }.encode(&request))?;
    let mut input = BufReader::new(stream);
    let mut code = ExitCode::SUCCESS;
    while let Some((_, response)) = value::read(&mut input)? {
        if response.get("error").is_some() {
            code = ExitCode::FAILURE;
        }
        let bytes = match output {
            "bser" => Encoding::Bser1.encode(&response),
            "bser-v2" => Encoding::Bser2 { capabilities: 0 }.encode(&response),
            _ if pretty => {
                let compact = Encoding::Json.encode(&response);
                match serde_json::from_slice::<serde_json::Value>(&compact) {
                    Ok(json) => format!("{json:#}\n").into(),
                    Err(_) => compact,
                }
            }
            _ => Encoding::Json.encode(&response),
        };
        io::stdout().write_all(&bytes)?;
        io::stdout().flush()?;
        if !persistent {
            break;
        }
    }
    Ok(code)
}

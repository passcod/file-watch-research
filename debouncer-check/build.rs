//! Copies the source of notify-debouncer-full, and swaps its clock and its one look at the disk.

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo::rerun-if-env-changed=NOTIFY_SRC");
    println!("cargo::rerun-if-changed=build.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let source = match env::var_os("NOTIFY_SRC") {
        Some(checkout) => PathBuf::from(checkout).join("notify-debouncer-full/src"),
        None => pinned_source(),
    };
    println!("cargo::rerun-if-changed={}", source.display());
    println!("cargo::rustc-env=DEBOUNCER_SRC={}", source.display());

    for name in ["cache", "file_id_map"] {
        let text = fs::read_to_string(source.join(format!("{name}.rs"))).unwrap();
        fs::write(out.join(format!("{name}.rs")), adapt(&text)).unwrap();
    }

    let mut text = adapt(&fs::read_to_string(source.join("lib.rs")).unwrap());
    replace(&mut text, "mod testing;\n", "mod testing {}\n");
    replace(&mut text, "mod time;\n", "use crate::clock as time;\n");
    replace(
        &mut text,
        "event.paths[0].exists()",
        "crate::disk::exists(&event.paths[0])",
    );
    for name in ["cache", "file_id_map"] {
        let module =
            format!("mod {name} {{ include!(concat!(env!(\"OUT_DIR\"), \"/{name}.rs\")); }}\n");
        replace(&mut text, &format!("mod {name};\n"), &module);
    }
    text.push_str(
        "
/// The debouncer without its thread and its watcher.
pub struct Machine<C>(DebounceDataInner<C>);

impl<C: FileIdCache> Machine<C> {
    pub fn new(mut cache: C, timeout: Duration, root: &Path) -> Self {
        cache.add_path(root, RecursiveMode::Recursive);
        let mut inner = DebounceDataInner::new(cache, timeout);
        inner.roots.push_back(WatchRoot::new(root.into(), RecursiveMode::Recursive));
        Self(inner)
    }

    pub fn add_event(&mut self, event: Event) {
        self.0.add_event(event);
    }

    pub fn poll(&mut self) -> Vec<DebouncedEvent> {
        self.0.debounced_events()
    }

    pub fn is_idle(&self) -> bool {
        self.0.is_idle()
    }
}
",
    );
    fs::write(out.join("lib.rs"), text).unwrap();
}

/// Removes the tests and what can't be in an included file, and corrects the paths.
fn adapt(text: &str) -> String {
    let text = text.split("\n#[cfg(test)]\nmod tests {").next().unwrap();
    text.lines()
        .filter(|line| !line.starts_with("//!") && !line.starts_with("#!["))
        .map(|line| line.replace("crate::", "crate::debouncer::") + "\n")
        .collect()
}

/// Fails if the source has changed too much for this to work.
fn replace(text: &mut String, from: &str, to: &str) {
    assert_eq!(text.matches(from).count(), 1, "expected one {from:?}");
    *text = text.replace(from, to);
}

fn pinned_source() -> PathBuf {
    let output = Command::new(env::var_os("CARGO").unwrap())
        .args([
            "metadata",
            "--format-version=1",
            "--offline",
            "--filter-platform",
        ])
        .arg(env::var_os("TARGET").unwrap())
        .output()
        .unwrap();
    let metadata = String::from_utf8(output.stdout).unwrap();
    let end = metadata
        .find("/notify-debouncer-full/Cargo.toml\"")
        .expect("notify-debouncer-full among the dependencies");
    let start = metadata[..end].rfind('"').unwrap() + 1;
    PathBuf::from(&metadata[start..end]).join("notify-debouncer-full/src")
}

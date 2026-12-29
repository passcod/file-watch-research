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

    let fsevent = source.join("../../notify/src/fsevent.rs");
    println!("cargo::rerun-if-changed={}", fsevent.display());
    fs::write(
        out.join("fsevent.rs"),
        translation(&fs::read_to_string(fsevent).unwrap()),
    )
    .unwrap();

    for name in ["cache", "file_id_map"] {
        let text = fs::read_to_string(source.join(format!("{name}.rs"))).unwrap();
        fs::write(out.join(format!("{name}.rs")), adapt(&text)).unwrap();
    }

    let mut text = adapt(&fs::read_to_string(source.join("lib.rs")).unwrap());
    replace(&mut text, "mod testing;\n", "mod testing {}\n");
    replace(&mut text, "mod time;\n", "use crate::clock as time;\n");
    // Which of these there are depends on the version.
    let looks = [
        (
            "event.paths[0].exists()",
            "crate::disk::exists(&event.paths[0])",
        ),
        (
            "path.symlink_metadata().is_err()",
            "!crate::disk::exists(path)",
        ),
    ];
    assert!(looks.iter().any(|(look, _)| text.contains(look)));
    for (look, swapped) in looks {
        text = text.replace(look, swapped);
    }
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

/// The flags, and the function which turns them into events, from Notify's FSEvents backend.
fn translation(text: &str) -> String {
    let item = |start: &str| {
        let start = text
            .find(start)
            .unwrap_or_else(|| panic!("expected {start:?}"));
        let end = start + text[start..].find("\n}\n").unwrap() + 3;
        text[start..end].to_owned()
    };
    // The values of the constants in Apple's FSEvents.h.
    let constants = [
        ("None", 0),
        ("MustScanSubDirs", 0x1),
        ("UserDropped", 0x2),
        ("KernelDropped", 0x4),
        ("EventIdsWrapped", 0x8),
        ("HistoryDone", 0x10),
        ("RootChanged", 0x20),
        ("Mount", 0x40),
        ("Unmount", 0x80),
        ("ItemCreated", 0x100),
        ("ItemRemoved", 0x200),
        ("ItemInodeMetaMod", 0x400),
        ("ItemRenamed", 0x800),
        ("ItemModified", 0x1000),
        ("ItemFinderInfoMod", 0x2000),
        ("ItemChangeOwner", 0x4000),
        ("ItemXattrMod", 0x8000),
        ("ItemIsFile", 0x1_0000),
        ("ItemIsDir", 0x2_0000),
        ("ItemIsSymlink", 0x4_0000),
        ("OwnEvent", 0x8_0000),
        ("ItemIsHardlink", 0x10_0000),
        ("ItemIsLastHardlink", 0x20_0000),
        ("ItemCloned", 0x40_0000),
    ]
    .map(|(name, value)| format!("    pub const kFSEventStreamEventFlag{name}: u32 = {value};\n"));
    // Leaves out creations that were already reported. Not every version does.
    let creations = if text.contains("struct ReportedCreations") {
        let imports = "use std::{collections::BTreeSet, ops::Bound, path::{Path, PathBuf}, \
                       time::{Duration, Instant}};\n\
                       const REMEMBER_CREATIONS: Duration = Duration::from_secs(60);\n";
        [
            imports,
            "#[derive(Default)]\n",
            &["recent", "older", "since", "with_renames"]
                .iter()
                .fold(item("struct ReportedCreations"), |text, field| {
                    text.replace(&format!("    {field}:"), &format!("    pub {field}:"))
                }),
            &item("impl ReportedCreations").replacen("fn", "pub fn", 1),
        ]
        .concat()
        .replacen("struct", "pub struct", 1)
    } else {
        "use std::{path::Path, time::Instant};
        #[derive(Default)]
        pub struct ReportedCreations { pub with_renames: bool }
        impl ReportedCreations {
            pub fn filter(&self, _: &Path, _: &mut StreamFlags, _: Instant, _: impl FnOnce() -> bool) {}
        }
        "
        .to_owned()
    };
    // Uses the IDs of the files. Not every version does.
    let files = if text.contains("struct ReportedFiles") {
        let imports = "use std::{collections::{BTreeMap, HashMap}, sync::atomic::{AtomicUsize, Ordering}};\n\
                       use notify_types::event::RenameMode;\n\
                       const REMEMBER_FILES: Duration = Duration::from_secs(120);\n\
                       pub const HAS_FILES: bool = true;\n";
        let imports = if text.contains("struct ReportedCreations") {
            imports.to_owned()
        } else {
            format!("use std::{{ops::Bound, path::PathBuf, time::Duration}};\n{imports}")
        };
        let context = {
            let start = text.find("const CONTEXT_FLAGS").unwrap();
            text[start..start + text[start..].find(";\n").unwrap() + 2].to_owned()
        };
        [
            &imports,
            &context,
            "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub ",
            &item("enum FileAtPath"),
            "#[derive(Debug, Default)]\npub ",
            &item("struct Report {")
                .replace("    parts:", "    pub parts:")
                .replace("    rename:", "    pub rename:"),
            "#[derive(Debug)]\n",
            &item("struct OpenRename"),
            "#[derive(Debug, Default)]\npub ",
            &item("struct ReportedFiles").replace("    with_renames:", "    pub with_renames:"),
            &item("impl ReportedFiles").replacen("fn", "pub fn", 1),
        ]
        .concat()
    } else {
        "use notify_types::event::RenameMode;
        pub const HAS_FILES: bool = false;
        pub enum FileAtPath { Nothing, File(u64) }
        pub struct Report { pub parts: Vec<StreamFlags>, pub rename: Option<(RenameMode, usize)> }
        #[derive(Default)]
        pub struct ReportedFiles { pub with_renames: bool }
        impl ReportedFiles {
            pub fn report(&self, _: &Path, _: u64, _: StreamFlags, _: Instant, _: impl FnOnce() -> FileAtPath, _: impl FnOnce() -> bool) -> Option<Report> { None }
        }
        "
        .to_owned()
    };
    format!(
        "#[allow(non_upper_case_globals)]\nmod fs {{\n{}}}\n{}\n{}\n{creations}\n{files}",
        constants.concat(),
        item("bitflags::bitflags! {")
            .replace(
                "#[derive(Debug)]",
                "#[derive(Clone, Copy, Debug, PartialEq, Eq)]"
            )
            .replace("    struct StreamFlags", "    pub struct StreamFlags"),
        item("fn translate_flags_with(").replacen("fn", "pub fn", 1),
    )
}

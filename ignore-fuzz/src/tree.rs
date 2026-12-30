//! Whole projects, with rules in several directories.
use crate::{Answer, Random, from_above};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Rules that every implementation reads the same by themselves, so what differs is about the tree.
const PLAIN: &[&str] = &[
    "a", "b", "/a", "a/", "/ab/", "*.o", "*", "!a", "!/a", "!a/", "!*.txt", "a/b", "/a/b", "/a/*",
    "a/**", "**/b", "a/**/b", "!a/b", "?", "[ab]", "# a", "d.*", "!d.txt", "", "!*/", "/*", "!/ab",
    "/a/*/b", "/b/c.o", "/b/*.o", "!b/c.o", "b/a/",
];

type Files = BTreeSet<String>;

fn listed(root: &Path) -> Files {
    let output = Command::new(crate::program())
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--others", "--exclude-standard"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.split('\0')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// What the `ignore` crate's own walk finds. It's asked to do as Git does.
fn walked(root: &Path, from: &Path) -> Files {
    let walk = ignore::WalkBuilder::new(from)
        .hidden(false)
        .ignore(false)
        .git_global(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    walk.map(Result::unwrap)
        .filter(|entry| entry.file_type().is_some_and(|kind| kind.is_file()))
        .map(|entry| {
            let path = std::path::absolute(entry.path()).unwrap();
            path.strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn all_files(root: &Path, below: &Path, files: &mut Files) {
    for entry in fs::read_dir(below).unwrap().flatten() {
        if entry.file_name() == ".git" {
        } else if entry.file_type().unwrap().is_dir() {
            all_files(root, &entry.path(), files);
        } else {
            files.insert(
                entry
                    .path()
                    .strip_prefix(root)
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
            );
        }
    }
}

/// The nearest file with a rule for it wins.
fn with_gix(root: &Path, files: &Files) -> Files {
    let mut rules = BTreeMap::new();
    for name in files
        .iter()
        .filter(|name| Path::new(name).ends_with(".gitignore"))
    {
        let mut search = gix_ignore::Search::default();
        let how = gix_ignore::search::Ignore {
            support_precious: false,
        };
        search
            .add_patterns_buffer(&fs::read(root.join(name)).unwrap(), name, None, how)
            .unwrap();
        rules.insert(name.trim_end_matches(".gitignore").to_owned(), search);
    }
    let one = |path: &str, is_directory| -> Answer {
        let mut above: Vec<usize> = path.match_indices('/').map(|(at, _)| at + 1).collect();
        above.insert(0, 0);
        above.into_iter().rev().find_map(|at| {
            rules
                .get(&path[..at])?
                .pattern_matching_relative_path(
                    path[at..].into(),
                    Some(is_directory),
                    gix_glob::pattern::Case::Sensitive,
                )
                .map(|found| !found.pattern.is_negative())
        })
    };
    files
        .iter()
        .filter(|path| from_above(path, false, one) != Some(true))
        .cloned()
        .collect()
}

fn with_ignore_files(root: &Path, files: &Files) -> Files {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    runtime.block_on(async {
        let (found, errors) = ignore_files::from_origin(root).await;
        assert!(errors.is_empty(), "{errors:?}");
        let filter = ignore_files::IgnoreFilter::new(root, &found).await.unwrap();
        files
            .iter()
            .filter(|path| {
                !filter
                    .match_path_or_ancestors(&root.join(path), false)
                    .is_ignore()
            })
            .cloned()
            .collect()
    })
}

#[derive(Default)]
struct Count {
    projects: usize,
    wrong_projects: usize,
    files: usize,
    wrong_files: usize,
    /// Those with the fewest rules.
    examples: BTreeMap<(usize, usize), String>,
}

pub fn compare(random: &mut Random, runs: usize, shown: usize) {
    let mut counts: BTreeMap<&str, Count> = BTreeMap::new();
    let start = std::env::current_dir().unwrap();
    for run in 0..runs {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        assert!(
            Command::new(crate::program())
                .arg("-C")
                .arg(&root)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success()
        );
        fs::create_dir_all(root.join(".git/info")).unwrap();
        fs::write(root.join(".git/info/exclude"), "").unwrap();
        let mut rules = vec![];
        let mut directories = vec![PathBuf::new()];
        let mut every = vec![];
        for depth in 0..4 {
            for parent in std::mem::take(&mut directories) {
                every.push(parent.clone());
                for name in ["a", "b", "ab", "c.o", "d.txt"] {
                    let path = parent.join(name);
                    if depth < 3 && !name.contains('.') && random.below(3) > 0 {
                        fs::create_dir(root.join(&path)).unwrap();
                        directories.push(path);
                    } else {
                        fs::write(root.join(&path), "").unwrap();
                    }
                }
                if random.below(6) == 0 {
                    let text: Vec<_> = (0..1 + random.below(3)).map(|_| random.of(PLAIN)).collect();
                    let text = text.join("\n");
                    fs::write(root.join(&parent).join(".gitignore"), &text).unwrap();
                    rules.push((parent, text));
                }
            }
        }
        let wanted = listed(&root);
        let mut files = Files::new();
        all_files(&root, &root, &mut files);
        // Somewhere that isn't ignored itself.
        let below: Vec<_> = every
            .iter()
            .filter(|path| path.components().next().is_some())
            .filter(|path| wanted.iter().any(|name| Path::new(name).starts_with(path)))
            .collect();
        let mut check = |name: &'static str, within: &Path, found: Files| {
            let count = counts.entry(name).or_default();
            let files: Vec<_> = files
                .iter()
                .filter(|name| Path::new(name).starts_with(within))
                .collect();
            let wrong: Vec<_> = files
                .iter()
                .filter(|name| wanted.contains(**name) != found.contains(**name))
                .collect();
            count.projects += 1;
            count.files += files.len();
            count.wrong_files += wrong.len();
            if let Some(path) = wrong.first() {
                count.wrong_projects += 1;
                let is_ignored = !wanted.contains(**path);
                let size = rules.iter().map(|(_, text)| text.len()).sum();
                let text = format!(
                    "from /{}, for Git {path} is ignored: {is_ignored}. Rules: {rules:?}",
                    within.display()
                );
                count.examples.insert((size, run), text);
            }
        };
        let everything = Path::new("");
        check("ignore-files", everything, with_ignore_files(&root, &files));
        check("gix-ignore", everything, with_gix(&root, &files));
        check(
            "ignore's walk, from the root",
            everything,
            walked(&root, &root),
        );
        if !below.is_empty() {
            let from = below[random.below(below.len())];
            check(
                "ignore's walk, from below, absolute",
                from,
                walked(&root, &root.join(from)),
            );
            std::env::set_current_dir(root.join(from)).unwrap();
            check(
                "ignore's walk, from below, as `.`",
                from,
                walked(&root, Path::new(".")),
            );
            std::env::set_current_dir(&root).unwrap();
            check(
                "ignore's walk, from below, relative to the root",
                from,
                walked(&root, from),
            );
            std::env::set_current_dir(&start).unwrap();
        }
    }
    for (name, count) in counts {
        println!(
            "{name}: of {} projects, {} differ. Of {} files, {} differ",
            count.projects, count.wrong_projects, count.files, count.wrong_files
        );
        for text in count.examples.values().take(shown) {
            println!("    {text}");
        }
    }
}

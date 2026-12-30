// Compares ignore-files with Git in random projects. RUNS sets how many, 600 if not given.
// Needs ignore-files, tempfile, and tokio with "full".
use std::{fs, path::Path, process::Command};
#[tokio::main(flavor = "current_thread")]
async fn main() { compare().await }
/// Random rules in random places. Git is asked what it thinks.
async fn compare() {
    let (mut wrong_runs, mut wrong, mut total, mut shown) = (0, 0, 0, 0);
    if Command::new("git").arg("--version").output().is_err() {
        return eprintln!("left out, as there's no Git");
    }
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |end: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % end as u64) as usize
    };
    let names = ["a", "b", "ab", "c.o", "d.txt"];
    let patterns = [
        "a", "b", "/a", "a/", "/ab/", "*.o", "*", "!a", "!/a", "!a/", "!*.txt", "a/b", "/a/b",
        "a/*", "a/**", "**/b", "a/**/b", "!a/b", "?", "[ab]", "# a", "\\!a", "d.*", "!d.txt",
        "a b", "", "!*/", "/*", "!/ab",
    ];
    for run in 0..std::env::var("RUNS").map_or(600, |n| n.parse().unwrap()) {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let git = |arguments: &[&str]| {
            let mut command = Command::new("git");
            command.arg("-C").arg(&root).args(arguments);
            command
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .unwrap()
        };
        assert!(git(&["init", "-q"]).status.success());
        fs::write(root.join(".git/info/exclude"), "").unwrap();
        let mut paths = vec![];
        let mut directories = vec![root.clone()];
        for depth in 0..3 {
            for parent in std::mem::take(&mut directories) {
                for name in names {
                    let path = parent.join(name);
                    if depth < 2 && !name.contains('.') && below(3) > 0 {
                        fs::create_dir(&path).unwrap();
                        directories.push(path.clone());
                    } else {
                        fs::write(&path, "").unwrap();
                    }
                    paths.push(path);
                }
                if depth == 0 || below(3) == 0 {
                    let rules: Vec<_> = (0..1 + below(4))
                        .map(|_| patterns[below(patterns.len())])
                        .collect();
                    fs::write(parent.join(".gitignore"), rules.join("\n")).unwrap();
                }
            }
        }
        let args = ignore_files::IgnoreFilesFromOriginArgs::new_unchecked(&root, Vec::<std::path::PathBuf>::new(), Vec::<std::path::PathBuf>::new());
        let (files, errors) = ignore_files::from_origin(args).await;
        assert!(errors.is_empty(), "{errors:?}");
        let filter = ignore_files::IgnoreFilter::new(&root, &files).await.unwrap();
        let mut was_wrong = false;
        let wanted = git(&["ls-files", "-z", "--others", "--exclude-standard"]).stdout;
        let wanted = String::from_utf8(wanted).unwrap();
        let wanted: Vec<_> = wanted.split('\0').filter(|name| !name.is_empty()).collect();
        for path in paths.iter().filter(|path| path.is_file()) {
            let name = path
                .strip_prefix(&root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            let is_ignored = !wanted.contains(&name.as_str());
            total += 1;
            if filter.match_path_or_ancestors(path, false).is_ignore() != is_ignored {
                wrong += 1; was_wrong = true;
                if shown < 6 { shown += 1;
                    println!("run {run}: for Git, {name} is ignored: {is_ignored}. Rules:");
                    for directory in path.ancestors().skip(1).take_while(|path| path.starts_with(&root)) {
                        if let Ok(text) = fs::read_to_string(directory.join(".gitignore")) { println!("    /{}: {text:?}", directory.strip_prefix(&root).unwrap().display()); }
                    }
                }
            }
        }
        wrong_runs += usize::from(was_wrong);
    }
    println!("ignore-files: {wrong} of {total} files in {wrong_runs} projects differ from Git");
}

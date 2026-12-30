//! Compares how Git, `ignore`, and `gix-ignore` read `.gitignore` files. See the README.
mod tree;

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// One `.gitignore`, and the paths to ask about. They're relative to it, with whether it's a directory.
#[derive(Clone, Default)]
struct Case {
    rules: Vec<u8>,
    paths: Vec<(String, bool)>,
}

/// None: no rule. Otherwise if it's ignored.
type Answer = Option<bool>;

/// Random numbers that are the same in each run.
struct Random(u64);
impl Random {
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }
    fn of<'a, T: ?Sized>(&mut self, all: &[&'a T]) -> &'a T {
        all[self.below(all.len())]
    }
}

/// Set `GIT` to compare with another version.
fn program() -> std::ffi::OsString {
    std::env::var_os("GIT").unwrap_or_else(|| "git".into())
}

/// Asks Git about all cases at once. Each has its own directory.
fn git(cases: &[Case]) -> Vec<Vec<Answer>> {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let run = |arguments: &[&str]| {
        let mut command = Command::new(program());
        command.arg("-C").arg(&root).args(arguments);
        command
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    };
    assert!(run(&["init", "-q"]).status().unwrap().success());
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/exclude"), "").unwrap();
    let mut input = vec![];
    for (index, case) in cases.iter().enumerate() {
        let top = root.join(format!("d{index}"));
        fs::create_dir(&top).unwrap();
        fs::write(top.join(".gitignore"), &case.rules).unwrap();
        for (path, is_directory) in &case.paths {
            if *is_directory {
                fs::create_dir_all(top.join(path)).unwrap();
            }
            input.extend(format!("d{index}/{path}\0").as_bytes());
        }
    }
    let mut child = run(&["check-ignore", "--no-index", "-v", "-n", "-z", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = std::thread::spawn(move || stdin.write_all(&input).unwrap());
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    assert!(output.status.code().is_some_and(|code| code < 2));
    // Source, line, pattern, path.
    let mut fields = output.stdout.split(|byte| *byte == 0);
    cases
        .iter()
        .enumerate()
        .map(|(index, case)| {
            case.paths
                .iter()
                .map(|(path, _)| {
                    let source = fields.next().unwrap();
                    fields.next().unwrap();
                    let pattern = fields.next().unwrap();
                    assert_eq!(
                        fields.next().unwrap(),
                        format!("d{index}/{path}").as_bytes()
                    );
                    (!source.is_empty()).then(|| !pattern.starts_with(b"!"))
                })
                .collect()
        })
        .collect()
}

/// As Git does it: nothing in an ignored directory can be included again.
fn from_above(path: &str, is_directory: bool, one: impl Fn(&str, bool) -> Answer) -> Answer {
    for (end, _) in path.match_indices('/') {
        if one(&path[..end], true) == Some(true) {
            return Some(true);
        }
    }
    one(path, is_directory)
}

/// The `ignore` crate, as `ignore-files` uses it. An error is about a rule that it refuses.
fn with_ignore(case: &Case) -> Result<Vec<Answer>, String> {
    let root = Path::new("/top");
    let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
    let Ok(rules) = std::str::from_utf8(&case.rules) else {
        return Err("not UTF-8".into());
    };
    for line in rules.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        builder
            .add_line(Some(root.into()), line)
            .map_err(|error| error.to_string())?;
    }
    let rules = builder.build().map_err(|error| error.to_string())?;
    let one = |path: &str, is_directory| match rules.matched(root.join(path), is_directory) {
        ignore::Match::None => None,
        ignore::Match::Ignore(_) => Some(true),
        ignore::Match::Whitelist(_) => Some(false),
    };
    Ok(case
        .paths
        .iter()
        .map(|(path, is_directory)| from_above(path, *is_directory, one))
        .collect())
}

fn with_gix(case: &Case) -> Result<Vec<Answer>, String> {
    let mut search = gix_ignore::Search::default();
    let how = gix_ignore::search::Ignore {
        support_precious: false,
    };
    search
        .add_patterns_buffer(&case.rules, ".gitignore", None, how)
        .map_err(|error| error.to_string())?;
    let one = |path: &str, is_directory| {
        search
            .pattern_matching_relative_path(
                path.into(),
                Some(is_directory),
                gix_glob::pattern::Case::Sensitive,
            )
            .map(|found| !found.pattern.is_negative())
    };
    Ok(case
        .paths
        .iter()
        .map(|(path, is_directory)| from_above(path, *is_directory, one))
        .collect())
}

const TOKENS: &[&str] = &[
    "a",
    "b",
    "ab",
    ".",
    "-",
    "*",
    "**",
    "?",
    "/",
    "[ab]",
    "[!a]",
    "[^a]",
    "[a-c]",
    "[]a]",
    "[!]a]",
    "[",
    "]",
    "[[:alpha:]]",
    "[[:digit:]a]",
    "[a-]",
    "[/a]",
    "[!/]",
    "\\a",
    "\\*",
    "\\\\",
    "\\",
    "\\ ",
    " ",
    "!",
    "#",
    "{a,b}",
    "{",
    "é",
    "A",
    "/**/",
    "**/",
    "/**",
    "\\[",
    "[\\]a]",
    "[*]",
    "$",
];
/// What stands in for something in a pattern.
const PARTS: &[&str] = &[
    "a", "b", "c", "ab", "ba", "aa", ".", "-", "/", "a/b", "b/a/b", "*", "[", "]", "\\", " ", "!",
    "#", "{a,b}", "é", "A", "1", "$", "[ab]", "**", "?", "^",
];

/// A path that has a chance to match.
fn path_for(random: &mut Random, pattern: &[&str]) -> Option<(String, bool)> {
    let mut path = String::new();
    for token in pattern {
        match random.below(12) {
            0 => path += random.of(PARTS),
            1 => {}
            _ => match *token {
                "*" => path += random.of(&["", "a", "ab", "b", "*", ".a"]),
                "**" => path += random.of(&["", "a", "a/b", "b", "a/b/a"]),
                "/**/" => path += random.of(&["/", "/a/", "/a/b/"]),
                "**/" => path += random.of(&["", "a/", "a/b/"]),
                "/**" => path += random.of(&["", "/a", "/a/b"]),
                "?" => path += random.of(&["a", "b", "é", "/", "?", "."]),
                "{a,b}" => path += random.of(&["a", "b", "{a,b}"]),
                "!" | "#" if path.is_empty() && random.below(2) == 0 => {}
                token if token.starts_with('[') && token.len() > 1 => {
                    path += random.of(&["a", "b", "c", "]", "-", "1", "/", "é", "^", "!", "\\"])
                }
                token if token.starts_with('\\') && token.len() > 1 => {
                    path += random.of(&[token, &token[1..]])
                }
                token => path += token,
            },
        }
    }
    if random.below(5) == 0 {
        path = format!("{}/{path}", random.of(&["a", "b", "ab"]));
    }
    if random.below(5) == 0 {
        path = format!("{path}/{}", random.of(&["a", "b", "ab"]));
    }
    let path: Vec<_> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != "." && *part != "..")
        .collect();
    let path = path.join("/");
    (!path.is_empty()
        && path.len() < 200
        && !path.contains(['\0', '\r', '\u{fffd}'])
        && !path
            .split('/')
            .any(|part| part.eq_ignore_ascii_case(".git") || part == ".gitignore"))
    .then(|| (path, random.below(2) == 0))
}

fn random_case(random: &mut Random, lines: usize, longest: usize) -> Case {
    let mut case = Case::default();
    let mut patterns = vec![];
    for _ in 0..1 + random.below(lines) {
        let mut pattern: Vec<&str> = (0..1 + random.below(longest))
            .map(|_| random.of(TOKENS))
            .collect();
        if lines > 1 && random.below(3) == 0 {
            pattern.insert(0, "!");
        }
        case.rules.extend(pattern.concat().as_bytes());
        case.rules.push(b'\n');
        patterns.push(pattern);
    }
    for _ in 0..12 {
        let pattern = &patterns[random.below(patterns.len())];
        case.paths.extend(path_for(random, pattern));
    }
    settle(&mut case);
    case
}

/// Splits a rule that somebody wrote, for [`path_for`].
fn pieces(rule: &str) -> Vec<&str> {
    let mut pieces = vec![];
    let mut rest = rule;
    while let Some(first) = rest.chars().next() {
        let length = match first {
            '*' if rest.starts_with("**/") => 3,
            '*' if rest.starts_with("**") => 2,
            '\\' => 1 + rest[1..].chars().next().map_or(0, char::len_utf8),
            '[' => rest[1..].find(']').map_or(1, |end| end + 2),
            '*' | '?' | '/' | '{' | '!' | '#' => 1,
            _ => rest
                .find(['*', '\\', '[', '?', '/', '{', '!', '#'])
                .unwrap_or(rest.len()),
        };
        pieces.push(&rest[..length]);
        rest = &rest[length..];
    }
    pieces
}

/// Ignore files that people wrote: whole, and each rule by itself.
fn corpus(random: &mut Random, directory: &Path, shown: usize) {
    let mut found = vec![];
    let mut waiting = vec![directory.to_owned()];
    while let Some(directory) = waiting.pop() {
        for entry in fs::read_dir(directory).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() && entry.file_name() != ".git" && !path.is_symlink() {
                waiting.push(path);
            } else if path.is_file()
                && path
                    .to_str()
                    .is_some_and(|name| name.ends_with(".gitignore"))
            {
                found.push(fs::read(path).unwrap());
            }
        }
    }
    found.sort();
    found.dedup();
    let mut rules = std::collections::BTreeSet::new();
    let whole: Vec<_> = found
        .into_iter()
        .map(|text| {
            let mut case = Case {
                rules: text.clone(),
                paths: vec![],
            };
            let text = String::from_utf8_lossy(&text).into_owned();
            for line in text
                .lines()
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
            {
                rules.insert(line.to_owned());
                case.paths
                    .extend((0..4).filter_map(|_| path_for(random, &pieces(line))));
            }
            settle(&mut case);
            case
        })
        .collect();
    let single: Vec<_> = rules
        .iter()
        .map(|rule| {
            let mut case = Case {
                rules: format!("{rule}\n").into(),
                paths: (0..40)
                    .filter_map(|_| path_for(random, &pieces(rule)))
                    .collect(),
            };
            settle(&mut case);
            case
        })
        .collect();
    compare("whole files", &whole, 0);
    compare("each rule", &single, shown);
}

/// A path can't be a file and a directory.
fn settle(case: &mut Case) {
    let mut directories = std::collections::BTreeSet::new();
    for (path, is_directory) in &case.paths {
        directories.extend(
            path.match_indices('/')
                .map(|(end, _)| path[..end].to_owned()),
        );
        if *is_directory {
            directories.insert(path.clone());
        }
    }
    for (path, is_directory) in &mut case.paths {
        *is_directory = directories.contains(path);
    }
    case.paths.sort();
    case.paths.dedup();
}

/// Every pattern of up to `longest` tokens, so that what is found is already short.
fn all_cases(random: &mut Random, longest: u32) -> Vec<Case> {
    let mut cases = vec![];
    for length in 1..=longest {
        for mut number in 0..TOKENS.len().pow(length) {
            let mut pattern = vec![];
            for _ in 0..length {
                pattern.push(TOKENS[number % TOKENS.len()]);
                number /= TOKENS.len();
            }
            let mut case = Case {
                rules: format!("{}\n", pattern.concat()).into(),
                paths: (0..14).filter_map(|_| path_for(random, &pattern)).collect(),
            };
            settle(&mut case);
            cases.push(case);
        }
    }
    cases
}

#[derive(Default)]
struct Count {
    cases: usize,
    refused: usize,
    wrong_cases: usize,
    paths: usize,
    wrong_paths: usize,
    causes: BTreeMap<&'static str, (usize, BTreeMap<(usize, String), String>)>,
}

/// Something in the rules that could be why they're read differently. The first that fits is taken.
fn cause(rules: &str) -> &'static str {
    let mut open = false;
    let mut in_class = false;
    let mut slash_in_class = false;
    for rule in rules.lines() {
        let bytes = rule.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            match bytes[index] {
                b'\\' if index + 1 == bytes.len() => return "ends with a backslash",
                b'\\' => index += 1,
                b'[' => {
                    let mut end = index + 1;
                    if matches!(bytes.get(end), Some(b'!' | b'^')) {
                        end += 1;
                    }
                    let first = end;
                    while end < bytes.len() && (bytes[end] != b']' || end == first) {
                        if bytes[end] == b'[' && bytes.get(end + 1) == Some(&b':') {
                            in_class = true;
                            end = rule[end..]
                                .find(":]")
                                .map_or(end, |length| end + length + 1);
                        }
                        slash_in_class |= bytes[end] == b'/';
                        end += 1 + usize::from(bytes[end] == b'\\');
                    }
                    open |= end >= bytes.len();
                    index = end;
                }
                _ => {}
            }
            index += 1;
        }
    }
    if rules.contains('{') {
        "braces"
    } else if open {
        "a `[` that is never closed"
    } else if in_class {
        "a class such as [:alpha:]"
    } else if slash_in_class {
        "a slash between brackets"
    } else if rules.contains("\\/") {
        "an escaped slash"
    } else if rules.contains("[") {
        "other brackets"
    } else if rules.contains("***") {
        "three stars or more"
    } else if rules.contains("**") {
        "two stars"
    } else if rules.contains('\\') {
        "other backslashes"
    } else {
        "something else"
    }
}

impl Count {
    fn add(&mut self, rules: String, text: String) {
        let (count, examples) = self.causes.entry(cause(&rules)).or_default();
        *count += 1;
        examples.insert((rules.len(), rules), text);
        if examples.len() > 100 {
            examples.pop_last();
        }
    }
}

type Matcher = fn(&Case) -> Result<Vec<Answer>, String>;
const MATCHERS: &[(&str, Matcher)] = &[
    ("ignore", with_ignore),
    ("gix-ignore", with_gix),
    ("ignore-files", with_ignore_files),
];

fn with_ignore_files(case: &Case) -> Result<Vec<Answer>, String> {
    let root = Path::new("/top");
    let mut filter = ignore_files::IgnoreFilter::empty(root);
    let rules = std::str::from_utf8(&case.rules).map_err(|error| error.to_string())?;
    filter
        .add_globs(&[rules], Some(&root.into()))
        .map_err(|error| error.to_string())?;
    let one = |(path, is_directory): &(String, bool)| {
        let found = filter.match_path_or_ancestors(&root.join(path), *is_directory);
        (!found.is_none()).then(|| found.is_ignore())
    };
    Ok(case.paths.iter().map(one).collect())
}

fn compare(name: &str, cases: &[Case], shown: usize) {
    let mut counts: Vec<Count> = MATCHERS.iter().map(|_| Count::default()).collect();
    for cases in cases.chunks(5_000) {
        for (case, wanted) in cases.iter().zip(git(cases)) {
            for ((_, matcher), count) in MATCHERS.iter().zip(&mut counts) {
                count.cases += 1;
                count.paths += case.paths.len();
                let rules = String::from_utf8_lossy(&case.rules)
                    .trim_end_matches('\n')
                    .to_owned();
                match matcher(case) {
                    Err(error) => {
                        count.refused += 1;
                        count.add(rules, format!("refused: {error}"));
                    }
                    Ok(answers) => {
                        let wrong: Vec<_> = (0..wanted.len())
                            .filter(|&index| answers[index] != wanted[index])
                            .collect();
                        count.wrong_paths += wrong.len();
                        if let Some(&first) = wrong.first() {
                            count.wrong_cases += 1;
                            let (path, is_directory) = &case.paths[first];
                            let slash = if *is_directory { "/" } else { "" };
                            let text = format!(
                                "{path:?}{slash}: Git {:?}, here {:?}",
                                wanted[first], answers[first]
                            );
                            count.add(rules, text);
                        }
                    }
                }
            }
        }
    }
    for ((matcher, _), count) in MATCHERS.iter().zip(counts) {
        println!(
            "{name}, {matcher}: of {} files, {} refused, {} differ. Of {} paths, {} differ",
            count.cases, count.refused, count.wrong_cases, count.paths, count.wrong_paths
        );
        for (cause, (count, examples)) in count.causes {
            println!("  {cause}: {count}");
            for ((_, rules), text) in examples.iter().take(shown) {
                println!("    {rules:?} | {text}");
            }
        }
    }
}

fn main() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let number = |index: usize, default| {
        arguments
            .get(index)
            .map_or(default, |text| text.parse().unwrap())
    };
    let shown = number(1, 30);
    let mut random = Random(0x9e37_79b9_7f4a_7c15);
    match arguments.first().map(String::as_str) {
        Some("all") => {
            let cases = all_cases(&mut random, number(2, 3) as u32);
            compare("every short pattern", &cases, shown);
        }
        Some("random") => {
            for (name, lines, longest) in [("one long pattern", 1, 9), ("several patterns", 5, 5)] {
                let cases: Vec<_> = (0..number(2, 50_000))
                    .map(|_| random_case(&mut random, lines, longest))
                    .collect();
                compare(name, &cases, shown);
            }
        }
        Some("corpus") => corpus(&mut random, Path::new(&arguments[2]), shown),
        Some("tree") => tree::compare(&mut random, number(2, 5_000), shown),
        _ => println!("all|random|tree [examples] [size]"),
    }
}

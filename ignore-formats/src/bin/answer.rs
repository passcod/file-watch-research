//! Answers questions, for `compare.py`. Each line is {"format", "content", "paths"}. A path that ends with a slash is a
//! directory.
use ignore_formats::{Format, Rules, git, read};
use serde_json::{Value, json};

fn main() {
    for line in std::io::stdin().lines() {
        let question: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let format = match question["format"].as_str().unwrap() {
            "hg" => Format::Mercurial,
            "bzr" => Format::Bazaar,
            "darcs" => Format::Darcs,
            _ => Format::Fossil,
        };
        let (rules, mut refused) = read(format, question["content"].as_str().unwrap().as_bytes());
        let (by_regex, more) = Rules::new(&rules);
        refused.extend(more);

        // For Git, the last rule wins.
        let mut lines = String::new();
        let mut by_level: Vec<_> = rules.iter().collect();
        by_level.sort_by_key(|rule| rule.level);
        let mut translated = vec![];
        let mut whole = true;
        for rule in by_level {
            match git::patterns(rule) {
                Ok(patterns) => {
                    for pattern in &patterns {
                        lines += &format!("{}{pattern}\n", if rule.ignores { "" } else { "!" });
                    }
                    translated.push(json!({"rule": rule.text, "git": patterns}));
                }
                Err("not valid") => {}
                Err(why) => {
                    whole = false;
                    translated.push(json!({"rule": rule.text, "why": why}));
                }
            }
        }
        let mut search = gix_ignore::Search::default();
        let how = gix_ignore::search::Ignore {
            support_precious: false,
        };
        search
            .add_patterns_buffer(lines.as_bytes(), "ignore", None, how)
            .unwrap();
        let one = |path: &str, is_directory| {
            let case = gix_glob::pattern::Case::Sensitive;
            let found =
                search.pattern_matching_relative_path(path.into(), Some(is_directory), case);
            found.is_some_and(|found| !found.pattern.is_negative())
        };
        let (mut regexes, mut gits) = (vec![], vec![]);
        for path in question["paths"].as_array().unwrap() {
            let path = path.as_str().unwrap();
            let is_directory = path.ends_with('/');
            let path = path.trim_end_matches('/');
            regexes.push(by_regex.is_ignored(path));
            let mut above = path.match_indices('/').map(|(end, _)| &path[..end]);
            gits.push(above.any(|path| one(path, true)) || one(path, is_directory));
        }
        let refused: Vec<_> = refused
            .iter()
            .map(|one| json!([one.text, one.why]))
            .collect();
        println!(
            "{}",
            json!({"regex": regexes, "git": gits, "whole": whole, "rules": translated, "refused": refused})
        );
    }
}

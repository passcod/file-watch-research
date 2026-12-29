//! Every short sequence of operations.

use notify_fuzz::ops::Op;
use std::{collections::BTreeMap, path::PathBuf};

/// Path to whether it's a directory.
type Fake = BTreeMap<String, bool>;

const NAMES: [&str; 6] = ["a", "b", "a/a", "a/b", "b/a", "b/b"];

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn below<'a>(tree: &'a Fake, path: &'a str) -> impl Iterator<Item = (&'a String, &'a bool)> {
    tree.iter().filter(move |(other, _)| {
        other
            .strip_prefix(path)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Takes `path` and what's below out of the tree, with paths relative to it.
fn take(tree: &mut Fake, path: &str) -> Fake {
    let paths: Vec<_> = below(tree, path)
        .map(|(path, _)| path.clone())
        .chain([path.to_owned()])
        .collect();
    paths
        .into_iter()
        .filter_map(|each| {
            let is_dir = tree.remove(&each)?;
            Some((each[path.len()..].to_owned(), is_dir))
        })
        .collect()
}

/// Everything that can be done next, and what the tree is then.
fn next(tree: &Fake, out: &[Fake], renames: bool) -> Vec<(Op, Fake, Vec<Fake>)> {
    let mut all = vec![];
    let mut add = |op, tree, out: &[Fake]| all.push((op, tree, out.to_vec()));
    for path in NAMES {
        if parent(path) != "" && tree.get(parent(path)) != Some(&true) {
            continue;
        }
        let target = PathBuf::from(path);
        let kind = tree.get(path);
        let with = |is_dir| {
            let mut tree = tree.clone();
            tree.insert(path.to_owned(), is_dir);
            tree
        };
        if kind.is_none() {
            add(Op::Mkdir(target.clone()), with(true), out);
        }
        if kind != Some(&true) {
            add(Op::Write(target.clone()), with(false), out);
        }
        if renames && let Some(last) = out.last() {
            let fits = match kind {
                None => true,
                Some(is_dir) => *is_dir == last[""] && below(tree, path).next().is_none(),
            };
            // Nothing deeper than the names above.
            let deep = parent(path) != "" && last.len() > 1;
            if fits && !deep {
                let mut tree = tree.clone();
                for (rest, is_dir) in last {
                    tree.insert(format!("{path}{rest}"), *is_dir);
                }
                add(Op::MoveIn(target.clone()), tree, &out[..out.len() - 1]);
            }
        }
        if kind.is_none() {
            continue;
        }
        let mut rest = tree.clone();
        let taken = take(&mut rest, path);
        add(Op::Remove(target.clone()), rest.clone(), out);
        if !renames {
            continue;
        }
        let more: Vec<_> = out.iter().cloned().chain([taken.clone()]).collect();
        add(Op::MoveOut(target.clone()), rest.clone(), &more);
        for to in NAMES {
            if to == path
                || to.starts_with(&format!("{path}/"))
                || path.starts_with(&format!("{to}/"))
                || (parent(to) != "" && rest.get(parent(to)) != Some(&true))
                || (parent(to) != "" && taken.len() > 1)
                || rest
                    .get(to)
                    .is_some_and(|is_dir| *is_dir != taken[""] || below(&rest, to).next().is_some())
            {
                continue;
            }
            let mut tree = rest.clone();
            for (below, is_dir) in &taken {
                tree.insert(format!("{to}{below}"), *is_dir);
            }
            add(Op::Rename(target.clone(), to.into()), tree, out);
        }
    }
    all
}

/// Swaps names. Two sequences which only differ by that are the same.
fn swapped(text: &str, top: bool, in_a: bool, in_b: bool) -> String {
    let swap = |name: &str| if name == "a" { "b" } else { "a" }.to_owned();
    text.split('"')
        .enumerate()
        .map(|(index, part)| {
            if index % 2 == 0 {
                return part.to_owned();
            }
            let (first, second) = part.split_once('/').unwrap_or((part, ""));
            let second = if !second.is_empty() && (if first == "a" { in_a } else { in_b }) {
                swap(second)
            } else {
                second.to_owned()
            };
            let first = if top { swap(first) } else { first.to_owned() };
            if second.is_empty() {
                first
            } else {
                format!("{first}/{second}")
            }
        })
        .collect::<Vec<_>>()
        .join("\"")
}

/// All sequences of `count` operations from `start`, which is a list of paths. Those of
/// directories end in `/`.
pub fn sequences(start: &[&str], count: usize, renames: bool) -> Vec<Vec<Op>> {
    let tree: Fake = start
        .iter()
        .map(|path| (path.trim_end_matches('/').to_owned(), path.ends_with('/')))
        .collect();
    let mut all = vec![];
    fn go(
        tree: &Fake,
        out: &[Fake],
        count: usize,
        renames: bool,
        ops: &mut Vec<Op>,
        all: &mut Vec<Vec<Op>>,
    ) {
        if count == 0 {
            all.push(ops.clone());
            return;
        }
        for (op, tree, out) in next(tree, out, renames) {
            ops.push(op);
            go(&tree, &out, count - 1, renames, ops, all);
            ops.pop();
        }
    }
    go(&tree, &[], count, renames, &mut vec![], &mut all);
    let begin = format!(
        "{:?}",
        tree.iter().map(|(path, _)| path).collect::<Vec<_>>()
    );
    let sorted = |text: &str| {
        let mut parts: Vec<_> = text
            .trim_matches(['[', ']'])
            .split(", ")
            .map(str::to_owned)
            .collect();
        parts.sort();
        parts
    };
    all.retain(|ops| {
        let text = format!("{ops:?}");
        (1..8).all(|bits| {
            let swap = |text: &str| swapped(text, bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
            sorted(&swap(&begin)) != sorted(&begin) || text <= swap(&text)
        })
    });
    all
}

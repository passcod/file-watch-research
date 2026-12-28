//! Real operations, seen through Watchman.
//!
//! The counterpart of `real` in `notify-fuzz`: the same operations for the same seed.

use notify_fuzz::{
    args::Args,
    follow::{difference, list},
    ops::{Mix, Op, generate, outside},
    rng::Rng,
};
use std::{
    fs,
    time::{Duration, Instant},
};
use watchman_check::{Message, Watched, follow};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = Args::from_env();
    let runs: u64 = args.value("--runs", 200);
    let first: u64 = args.value("--seed", 1);
    let count = args.value("--ops", 24);
    let pace: u64 = args.value("--pace", 0);
    let quiet = Duration::from_millis(args.value("--quiet", 100));
    let mix = Mix {
        renames: !args.flag("--no-renames"),
        outside: args.flag("--outside"),
        pause: 0,
    };
    let show: usize = args.value("--show", 1);
    args.finish();
    let base = std::env::temp_dir().join(format!("watchman-fuzz-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(base).unwrap();

    let (mut wrong, mut silent, mut fresh, mut named, mut blind, mut shown) = (0, 0, 0, 0, 0, 0);
    for seed in first..first + runs {
        let root = base.join(seed.to_string());
        fs::create_dir(&root).unwrap();
        let mut watched = Watched::new(&root).await;
        let mut tree = list(&root);
        let mut rng = Rng::new(seed);
        let mut done: Vec<Op> = vec![];
        for op in generate(&mut rng, count, mix) {
            if op.apply(&root).is_ok() {
                done.push(op);
            }
            if pace > 0 {
                tokio::time::sleep(Duration::from_micros(rng.below(pace))).await;
            }
        }
        fs::write(root.join("last"), b"content").unwrap();

        let mut settle = async |tree: &mut _, last: &str| {
            let last = root.join(last);
            let start = Instant::now();
            loop {
                match watched.next_within(quiet).await {
                    Some(message) => {
                        fresh += usize::from(matches!(message, Message::Fresh(_)));
                        named += follow(&root, tree, message);
                    }
                    None if tree.contains(&last) => return true,
                    None if start.elapsed() > Duration::from_secs(10) => return false,
                    None => {}
                }
            }
        };
        silent += usize::from(!settle(&mut tree, "last").await);
        let disk = list(&root);
        if tree != disk {
            wrong += 1;
            if shown < show {
                shown += 1;
                println!(
                    "seed {seed}: {}\n{done:#?}",
                    difference(&root, &tree, &disk)
                );
            }
        }
        // Is each directory still watched?
        tree = disk;
        for directory in tree.clone().iter().filter(|path| path.is_dir()) {
            fs::write(directory.join("probe"), b"content").unwrap();
        }
        fs::write(root.join("probe-last"), b"content").unwrap();
        settle(&mut tree, "probe-last").await;
        blind += usize::from(tree != list(&root));

        // The client has no function for this.
        let _ = std::process::Command::new("watchman")
            .arg("watch-del")
            .arg(&root)
            .output();
        let _ = fs::remove_dir_all(outside(&root));
        fs::remove_dir_all(&root).unwrap();
    }
    println!(
        "{runs} runs: {wrong} wrong, {blind} with an unwatched directory, {silent} without the last \
         change after 10 s, {fresh} fresh instances, {named} files named"
    );
    let _ = fs::remove_dir_all(base);
}

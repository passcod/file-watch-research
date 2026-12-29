//! Does the given operations on a real disk, and prints what the full debouncer reports.
//!
//! `debouncer-check` prints its findings in this form, for example
//! `replay write:a watch mv:a:b gap mv:b:a settle`. Several can be given, with `--` in between:
//! `replay $(sed 's/$/ --/' cases.txt)`.

use notify::{Event, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, new_debouncer};
use notify_fuzz::{
    follow::{Follower, describe, difference, list},
    ops::{Change, Op},
};
use std::{
    fs,
    sync::{Arc, Mutex},
    thread::sleep,
    time::Duration,
};

const TIMEOUT: Duration = Duration::from_millis(400);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let base = std::env::temp_dir().join(format!("notify-replay-{}", std::process::id()));
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(base).unwrap();
    let cases = args.split(|word| word == "--");
    for (index, words) in cases.filter(|words| !words.is_empty()).enumerate() {
        let root = base.join(index.to_string());
        fs::create_dir(&root).unwrap();
        println!("\nreplay {}", words.join(" "));
        let received = Arc::new(Mutex::new((Follower::new(&root), Vec::<Event>::new())));
        let mut debouncer = None;
        let mut moved = vec![];
        for word in words {
            let parts: Vec<&str> = word.split(':').collect();
            let op = match parts[..] {
                ["watch"] => {
                    // FSEvents can report changes from shortly before the watch.
                    sleep(Duration::from_millis(500));
                    received.lock().unwrap().0 = Follower::new(&root);
                    let handler = received.clone();
                    let mut new =
                        new_debouncer(TIMEOUT, None, move |result: DebounceEventResult| {
                            let mut received = handler.lock().unwrap();
                            for event in result.unwrap() {
                                received.0.follow(&event.event);
                                received.1.push(event.event);
                            }
                        })
                        .unwrap();
                    new.watch(&root, RecursiveMode::Recursive).unwrap();
                    debouncer = Some(new);
                    continue;
                }
                // Enough for the platform to deliver the events, but not for the debouncer.
                ["gap"] => {
                    sleep(Duration::from_millis(50));
                    continue;
                }
                ["half"] => {
                    sleep(TIMEOUT * 6 / 10);
                    continue;
                }
                ["settle"] => {
                    sleep(TIMEOUT * 2);
                    continue;
                }
                ["mkdir", path] => Op::Mkdir(path.into()),
                ["write", path] => Op::Write(path.into()),
                ["rm", path] => Op::Remove(path.into()),
                ["mv", from, to] => Op::Rename(from.into(), to.into()),
                _ => panic!("unknown word {word}"),
            };
            let changes = op.apply(&root).unwrap();
            moved.extend(changes.iter().filter_map(Change::moved_directory).cloned());
        }
        sleep(TIMEOUT * 4);
        drop(debouncer);
        let received = received.lock().unwrap();
        for event in &received.1 {
            println!("    {}", describe(&root, event));
        }
        let disk = list(&root);
        let told = received.0.told(&moved);
        if told == disk {
            println!("  right");
        } else {
            println!("  WRONG: {}", difference(&root, &told, &disk));
        }
    }
    let _ = fs::remove_dir_all(&base);
}

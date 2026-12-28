//! Compares the model of FSEvents with what a real Mac reported.
//!
//! Takes the output of `probe` from `notify-fuzz` on a Mac.

use debouncer_check::{
    daemon::{Daemon, SEEN, Translation},
    disk,
};
use notify_fuzz::{follow::describe, probe::cases};
use std::{collections::HashMap, fs, path::Path};

fn main() {
    let file = std::env::args().nth(1).expect("the output of probe");
    let mut real: HashMap<String, Vec<String>> = HashMap::new();
    let mut name = String::new();
    for line in fs::read_to_string(file).unwrap().lines() {
        if let Some(event) = line.strip_prefix("    ") {
            real.entry(name.clone()).or_default().push(event.into());
        } else {
            name = line.trim().into();
        }
    }

    let (mut same, mut different) = (0, 0);
    for (name, before, then) in cases() {
        for gap in [0, 300] {
            if gap > 0 && then.len() == 1 {
                continue;
            }
            disk::reset(&[]);
            let mut daemon = Daemon::new(SEEN, Translation::Notify);
            for op in &before {
                assert!(daemon.apply(op));
            }
            // Notify wasn't watching yet, but the service was.
            daemon.deliver();
            let mut model = vec![];
            for op in &then {
                assert!(daemon.apply(op));
                if gap > 0 {
                    model.extend(daemon.deliver());
                }
            }
            model.extend(daemon.deliver());
            let root = Path::new(disk::ROOT);
            let model: Vec<_> = model.iter().map(|event| describe(root, event)).collect();
            let name = format!("{name}, {gap} ms apart");
            let real = real.get(&name).cloned().unwrap_or_default();
            if model == real {
                same += 1;
            } else {
                different += 1;
                println!("{name}\n  model {model:#?}\n  real  {real:#?}");
            }
        }
    }
    println!("{same} the same, {different} different");
}

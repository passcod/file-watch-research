# debouncer-check

Runs Notify's full debouncer on *every* short sequence of operations, with every combination of
timings, and checks that following the debounced events gives the real tree. Unlike the fuzzer, it
doesn't sample: within its limits, a result of zero means that there is nothing to find.

It isn't a model of the debouncer. `build.rs` takes the debouncer's own source, swaps its clock for
one which only moves when told to, and points its one look at the disk to a disk in memory. That
gives about 50,000 cases a second.

```sh
cargo run --release                                     # the version in Cargo.toml
NOTIFY_SRC=~/notify cargo run --release                 # a checkout of Notify
cargo run --release -- --platform windows --show 10
cargo run --release -- --no-replace --ops 4             # 4 million cases, 90 seconds
```

| Option | Default | |
| --- | --- | --- |
| `--platform` | `inotify` | whose events to imitate: `inotify`, `windows`, or `fsevents` |
| `--ops N` | 3 | longest sequence |
| `--names N`, `--depth N` | 2, 2 | paths: this many names, this many levels |
| `--start N` | 2 | the most entries before the first operation |
| `--no-replace` | | leave out renames over something which exists |
| `--no-timing` | | deliver everything at once, which allows longer sequences |
| `--late` | | only vary whether events come late |
| `--ties` | | give events which come together the same time |
| `--show N` | 5 | examples, simplest first |
| `--show-early` | | also show entries which came before their directory |

After an operation, the debouncer gets the events at once (`Deliver`), or with the next ones
(`Hold`), or at once and then time passes: more than half its timeout (`Half`), or all (`Settle`).
Cases which only differ by swapped names are skipped. A sequence which goes wrong isn't continued.

Every example comes with a line for `replay` in [`notify-fuzz`](../notify-fuzz), which does the same
on a real disk. Do that before believing one: the events are made up, as described there.

## What it doesn't cover

- more operations, names, or levels than it was told to try
- several watched paths, non-recursive ones, links, moves into and out of the watched directory,
  lost events, and errors
- threads: it calls the debouncer's core directly

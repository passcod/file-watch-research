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

## A model of FSEvents

The service behind FSEvents is closed, so `src/daemon.rs` has a made-up one, in front of Notify's
real translation of its flags. It can do what was seen on real Macs, or other things that Apple's
documentation leaves open. No knowledge of the real service's internals went into it.

| | Documented | Seen in CI, December 2026 |
| --- | --- | --- |
| Changes are merged | Yes, over the latency given, and by directory | For the same file at the same path |
| Earlier flags are repeated | No | Yes, for the same file at the same path |
| Order in one delivery | No promise found. IDs belong to a path's latest change, and increase | By the last change of each |
| A scan notice instead of details | Yes | Not seen |

`compare` checks the model against the output of `probe` on a real Mac: all 22 cases are the same.

```sh
cargo run --release --bin compare -- probe.txt
cargo run --release --bin fsevents -- --show
```

`--show-debounced N` lists the first N cases that only the debouncer gets wrong, with the service as
seen in CI.

`fsevents` runs every sequence of up to 3 operations against each behaviour. Wrong results from
Notify itself, on main, and if it checked that a removed path is really gone:

| Behaviour | Cases | Notify | With the check |
| --- | --- | --- | --- |
| As seen | 29,355 | 0 | 0 |
| No merging, or no repeated flags | 29,355 | 0 | 0 |
| Only scan notices, if the consumer scans | 29,355 | 0 | 0 |
| Merges by path | 28,902 | 647 | 0 |
| Repeats flags by path | 28,449 | 1,420 | 0 |
| Merges and repeats by path | 28,449 | 1,420 | 0 |
| Each by its first change | 29,355 | 30 | 30 |
| Backwards | 28,695 | 901 | 504 |

So Notify relies on the order of a delivery, which seems a safe bet, and on flags being merged by
file, which isn't quite enough: a hard link can bring the same file back. That's
[a real bug](../handoffs/notify-fsevents-removal). The operations here have no hard links, which is
why the first row has 0.

The debouncer then adds wrong results of its own in the first row: 5,612 on main, 325 with
notify-rs/notify#1153 at `e84179f3`, and 253 with [the prototype](../handoffs/notify-debouncer-seal).
With #1153 at `96275a19` it's 957, see [why](../handoffs/notify-1153-macos-renames).

Those numbers are for files that were all made just before the watch, which FSEvents then reports as created.
With `--old`, what is there before the watch had been there for a while, as most files are. Then it's 705 on main, 393
with #1153, and 219 with [file IDs](../handoffs/notify-fsevents-file-ids) as well. Without repeated flags main has 690, so
for older files these hardly matter. An earlier version of this page said that most wrong results come from them.

"Created again" counts the cases where something is created that was already known.

## What it doesn't cover

- more operations, names, or levels than it was told to try
- several watched paths, non-recursive ones, links, moves into and out of the watched directory,
  lost events, and errors
- threads: it calls the debouncer's core directly

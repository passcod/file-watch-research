# watchexec-fuzz

Tests what Watchexec itself does with events, after Notify.

```sh
export WATCHEXEC_SRC=~/src/watchexec   # a checkout, to take `throttle_collect` from
cargo run --release --bin gather
cargo run --release --bin runs -- --watchexec ~/src/watchexec/target/release/watchexec
```

- **`gather`** runs the real source of `throttle_collect`, which gathers events into batches, with
  a fake clock. It sends random events with random priorities and filter results, changes the
  throttle duration, and keeps the action handler busy. Every event that passes the filter should
  arrive once, in order, and no later than the throttle duration after it could be read.
- **`runs`** starts the real program, and changes files at random times, often just as a run
  starts or ends. The command writes down which version it read, and which files it was told about.
  Only for Linux and macOS.

Not covered: `signal` mode, `--delay-run`, interactive keys, and quitting.

## Findings, 28 December 2026, at `38d0b56`

`gather`, 100,000 runs: nothing lost, repeated, late, or wrongly filtered. **18,748 were out of
order.**

`runs`, 160 of each mode, with 2 to 8 changes each:

| Mode | Last change not seen by any run | Files that no run was told about | Told only to runs that were stopped |
| --- | --- | --- | --- |
| `queue` | 0 | 195, or 0 [with a fix](../handoffs/watchexec-queued-events) | 0 |
| `restart` | 0 | 227 | 139 |
| `do-nothing` | 43, which is what it's for | 236 | 0 |

### Events come out of order

The queue between the sources and the action worker is an `async-priority-channel`. It's a binary
heap that only compares priorities, so events of the same priority come out in any order. With the
real program and `--only-emit-events`, of 50 files that were created and removed at once, 13 to 18
had the creation as their last event.

This doesn't change when commands run, but it does for a program that follows the events, and for
users of the library. Ways to fix it:

- In `async-priority-channel`: number the messages, and compare that after the priority. It's a few
  lines, and doesn't change its interface, but it's someone else's crate, last released years ago.
- In Watchexec: put the number in the priority, or replace the channel. Both change public types, as
  `action::worker` and the sources take the channel's ends.

### Runs aren't told about every change

Each batch of events replaces the previous ones as what the next run is told, with
`--emit-events-to`. In `queue` mode, a run that stands for several batches is only told about the
last. That's fixed in the handoff.

In the other modes it's a decision. With `do-nothing`, should the next run hear about the changes
that were ignored? With `restart`, should a run hear about the changes given to the run that it
replaced? Something that only handles the files it's told about, like a formatter, would need both.

# Watchman on Notify

A [Watchman](https://github.com/facebook/watchman) server in Rust, which gets its events from
Notify. It's there to test Notify: Watchman has a test suite of its own, and its queries promise
that they include everything that happened before them, which takes a lot from the events below.

It was written from Watchman's documentation and tests, not from its source.

    cargo build --release
    cd path/to/watchman/watchman/integration
    WATCHMAN_BINARY=…/target/release/watchman pytest

`--config 'patch."https://github.com/notify-rs/notify".notify.path="…"'` builds it with another
Notify. `WATCHMAN_BELIEF` says how far it believes Notify:

- `hint`, the default: an event says where to look. A new folder is read again.
- `trust`: only the paths in events are looked at. This is the one that tests Notify.

`WATCHMAN_TRACE=1` prints every event, and `WATCHMAN_ONLY_COOKIES=1` turns off the barrier which is
described below.

## Watchman's tests

On Linux, from Watchman's `135a7be`:

| Server | Passed | Failed | Skipped |
| --- | --- | --- | --- |
| Watchman 2025.12.29 | 367 | 29 | 34 |
| This, on notify-rs/notify#1152, `trust` | 385 | 11 | 34 |

The tests are newer than that release, which is why it fails more of them. What fails here: dropping
privileges (2), refusing to start under `nice` (2), the full list of capabilities (3), Node (1), and
a site's spawner (1), which are left out, and 2 for a root that is replaced by another directory.
Those expect the first query to time out, where this mostly notices and answers. Sometimes it does
time out there, and then the second query can as well, which is a bug here that isn't found yet.

The tests that depend on watching are races, so these are 6 runs of them, 918 tests in all:

| Notify | `trust` | `hint` |
| --- | --- | --- |
| main, `8b60b15` | 97 failed | 8 failed |
| notify-rs/notify#1152, `9b81c38` | 0 failed | 2 failed |

An earlier build also had 0 failures in `trust` with the rename patch on top of #1152.

## What it says about Notify

All of this is inotify.

1. **#1152 still loses changes after a folder is renamed, on a busy machine.** `bench/case.py` with
   6 busy loops on 2 cores: 23 of 600 rounds, against 0 of 600 with
   [`notify-rename-paths`](../handoffs/notify-rename-paths). Files are reported under the old name,
   or not at all.
2. **What's in a new folder can be reported after later events.** Notify reads events until there are
   none, and only then walks the new folders. Watchman's marker files rely on the order, and overtook
   the files of a new folder in 29 of 1,500 rounds of `bench/order.py` on a busy machine. The way
   around it is to call `configure` once the marker is seen, as Notify's thread only answers between
   batches: 0 of 1,500. A call which says "everything so far has been reported" would be better.
3. **A new folder is reported before it is watched.** Who lists the folder on that event may see
   something that is renamed or removed before the watch is there, and is never told. That's the 2
   failures with `hint`: with #1152, reading a new folder again does harm.

## Speed

`bench/perf.py`, on 20,000 folders and 100,000 files in memory, on 2 cores:

| | Watchman | This, on #1152 |
| --- | --- | --- |
| Ready after `watch` | 570 ms | 790 ms |
| Memory | 71 MB | 87 MB |
| `clock`, synced | 0.15 ms | 0.17 ms |
| Write, then `since` | 0.2 ms | 0.24 ms |
| Write, to its notice in a subscription | 20.7 ms | 20.6 ms |
| 20,000 files by suffix | 61 ms | 33 ms |
| Everything, 5 fields | 600 ms | 900 ms |
| One glob | 0.3 ms | 0.5 ms |
| 20,000 new files, then a query | 176 to 229 ms | 154 ms |
| Removing them, then a query | 175 to 196 ms | 251 ms |

## Left out

Saved state, source control aware queries, `debug-` commands that the tests don't need, and anything
but Linux, which hasn't been tried.

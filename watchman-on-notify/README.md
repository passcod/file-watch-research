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

`bench/perf.py`, on 20,000 folders and 100,000 files in memory, on 2 cores. The middle one of 3 runs
each, taking turns:

| | Watchman | This, with marker files | This, with `Watcher::sync` |
| --- | --- | --- | --- |
| Ready after `watch` | 584 ms | 530 ms | 529 ms |
| Memory | 71 MB | 68 MB | 68 MB |
| `clock`, synced | 0.16 ms | 0.16 ms | 0.12 ms |
| Write, then `since` | 0.21 ms | 0.22 ms | 0.13 ms |
| `since`, not synced | 0.08 ms | 0.08 ms | 0.07 ms |
| Write, to its notice in a subscription | 20.7 ms | 20.6 ms | 20.6 ms |
| 20,000 files by suffix | 62 ms | 31 ms | 33 ms |
| Everything, 5 fields | 593 ms | 903 ms | 905 ms |
| One glob | 0.29 ms | 0.43 ms | 0.46 ms |
| 20,000 new files, then a query | 200 ms | 232 ms | 235 ms |
| Removing them, then a query | 196 ms | 250 ms | 253 ms |

Of the memory, Notify has about 14 MB, for 20,000 watches, and the list of 120,000 files about 40 MB,
of which 152 bytes for each file's details. Listing everything adds about 11 MB, which stays.

It leaves out Notify's access events (`EventKindMask::CORE`). A crawl opens every directory, and the
events for that took another 19 MB, 200 ms at the start, and up to 6 ms at the first queries.

The last column needs [`notify-sync.patch`](notify-sync.patch) here, Notify with
[`handoffs/notify-sync`](../handoffs/notify-sync), and `WATCHMAN_NOTIFY_SYNC=1`. It only changes what
waits for Notify, which is one part of a query that has to be up to date.

### Where memory could still be saved

None of these are done. The amounts are estimates, for the 120,000 files above.

- **Smaller details for each file, about 10 MB or more.** `Node` has 152 bytes, and could have about 60: times as one
  number of nanoseconds rather than two numbers (24 bytes less), when it was deleted in a separate
  map as few files are (16), ticks only, with one table of when each tick was (16), and the device,
  mode, and owner as a number for each combination, as there are few of those (about 20).
- **Paths by directory, about 5 MB.** Every file has its whole path in an allocation of its own, for 13
  bytes of path on average. A map for each directory would only need names, and could share them.
- **What stays after a big answer, about 11 MB.** An answer is built as a tree of values, and then
  written. Writing it as it goes would avoid that, and be faster. Giving freed memory back with
  `malloc_trim` is easier, and also helps after the first crawl.
- **Notify's own, up to about 10 MB.** It has about 700 bytes for each watch on Linux, as the path is in
  `watches`, `watch_paths`, `paths`, and the watch's own `reported_path`. That would help everyone
  who uses Notify, with an `Arc<Path>` for all four, for example.

## Left out

Saved state, source control aware queries, `debug-` commands that the tests don't need, and anything
but Linux, which hasn't been tried.

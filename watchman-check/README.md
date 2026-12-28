# watchman-check

Tries a real [Watchman](https://facebook.github.io/watchman/) server, for the question of whether
Watchexec should be able to use one. It needs `watchman` in the `PATH`.

- **`fuzz`** does the same random operations as `real` in `notify-fuzz`, and follows them through
  Watchman.
- **`compare.py`** and **`steady.py`** compare Watchexec's own watching with its
  [Watchman backend](../handoffs/watchexec-watchman).

## Findings, 29 December 2026

On Linux 6.18, with Watchman `20251228.093049.0`, Notify at `8b60b15`, and Watchexec at `a39aee3`.

**What it reports is right.** 900 runs of up to 24 operations, and 300 of up to 200, with none
wrong. In the first 300, without pauses, Notify missed something in 51.

**It waits for quiet.** Subscriptions are only notified after 20 ms without any change in the whole
watched directory. With a write every 15 ms or less, like from a busy log, they say nothing at all
until it stops. Queries don't wait, so a client can ask by itself from time to time.

**It says what is different, not what happened.** There are no renames, and nothing for something
that came and went. The field for "this is new" is deprecated for being unreliable. A folder counts
as changed when something in it does.

**Speed**, for a tree of 20,000 folders with 100,000 files:

| | Until ready | Until a change is noticed | Watchexec's memory | Watchman's memory |
| --- | --- | --- | --- | --- |
| Own | 2,300 ms | 2.6 ms | 63 MB | |
| Own, with 90% of it ignored | 230 ms | 2.6 ms | 16 MB | |
| Watchman, not running yet | 510 ms | 23 ms | 10 MB | 55 MB |
| Watchman, already watching | 100 ms | 23 ms | 10 MB | 55 MB |

The time until ready is measured in steps of 80 ms. The debounce is set to 1 ms, so with the default
of 50 ms, the difference in noticing changes is smaller than it looks here.

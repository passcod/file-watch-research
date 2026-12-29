# Notify: use less memory for each inotify watch

- **Patch:** [`watch-memory.patch`](watch-memory.patch), for `git am`
- **Base:** `inotify-rename-paths` at `c639866`, so on top of notify-rs/notify#1152. It changes the same
  code as both, and wouldn't merge with them.
- **Files:** `notify/src/inotify.rs`, `notify/src/walk.rs`, a few lines in `notify/src/kqueue.rs`, and
  the changelog

## What it does

1. **Stores the path once.** It was in four allocations: the keys of `watches` and `watch_paths`, the
   paths of the descriptor, and the watch's `reported_path`. They now share an `Arc<Path>`.
2. **Doesn't allocate a list for one path.** Only links and bind mounts give a descriptor several.
3. **Gives memory back.** Hash maps don't shrink by themselves, so after unwatching, Notify kept what
   its largest tree ever needed. They shrink once less than a quarter is used.

## Results

20,402 directories with paths of 60 bytes on average, on 64-bit Linux:

| | Before | After |
| --- | --- | --- |
| Memory for each watch | 577 bytes | 309 bytes |
| Resident memory for all | 13.2 MB | 6.8 MB |
| Still held after unwatching | 4.5 MB | 5 KB |
| Watching all | 120 ms | 118 ms |
| Unwatching all | 48 ms | 35 ms |
| 200,000 writes, CPU time of Notify's thread | 786 ms | 758 ms |
| 200 renames of 100 folders, the same | 96 ms | 88 ms |

It saves more with longer paths. [`bench`](bench) measures the first five rows.

All of Notify's tests pass, with 3 new ones. `notify-fuzz` finds the same with and without it: a few
known problems, and nothing new.

## To check in review

- **The test changes look large.** About 70 lines of the inotify tests look into the maps, and need
  `as_path()` now. What they check is the same.
- **A path keeps its spelling.** `Path` compares by component, so `dir` and `dir/` are equal, but
  `reported_path` must stay how the user wrote it. It's only shared if the bytes are the same, and
  `a_reported_path_keeps_its_spelling` tests that.
- **A relative watch saves less**, as the reported paths are then different from the absolute ones.

## Not done

- **kqueue** has the same copies, and more to gain, as it watches every file. The helpers in `walk.rs`
  now take either type, so it can follow, best after
  [`notify-kqueue-new-entries`](../notify-kqueue-new-entries). That patch needs `to_path_buf()` instead
  of `clone()` where it uses `reported_path`, if this is merged first.
- **`watches` and `watch_paths` hold the same keys**, as a hash map and a sorted set. One sorted map
  would save maybe another 50 bytes for each, but make every event's lookups slower.

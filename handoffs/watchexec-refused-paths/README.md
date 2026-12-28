# Watchexec: paths that we aren't allowed to watch, and devices

- **Patch:** [`refused-paths.patch`](refused-paths.patch), also the branch `refused-paths` in
  watchexec/watchexec
- **Base:** watchexec main at `38d0b56`
- **Files:** `crates/lib/src/sources/fs.rs` and `fs/recursor.rs`, `crates/cli/src/config.rs`,
  `crates/cli/src/args/filtering.rs`

## The problems

On Linux, as an ordinary user, with some folders that it can't read:

1. **Each refused folder starts the whole watcher again, twice.** Any error when adding a folder is
   treated as a broken watcher. Events that were waiting in the old one may be lost.
2. **A folder that becomes readable later is never watched**, until Watchexec is restarted.
3. **Only one refusal is shown.** The CLI hides repeated messages for a while, but they were all just
   "Native fs watcher error", without the path or the reason.

And `-w /dev/something` is accepted. It reports what programs write to that file, if at all.

2,000 readable folders, and some that aren't, after 20 seconds with a debug build under `strace`:

| Refused | Watchers started, before | After | Watches added, before | After |
| --- | --- | --- | --- | --- |
| 0 | 1 | 1 | 2,001 | 2,001 |
| 1 | 3 | 1 | 3,924 | 2,002 |
| 5 | 11 | 1 | 7,992 | 2,006 |
| 20 | 41 | 1 | 26,924 | 2,021 |
| 50 | 75, unfinished | 1 | 38,400, unfinished | 2,051 |

## The changes

- "Permission denied" skips the path at once. Other errors still start the watcher again.
- The recursor remembers what was refused, and tries it again when its metadata changes. If the
  refused path is one that was asked for, it watches the closest folder above that it can, like it
  does for paths that don't exist yet.
- Messages have the whole chain of causes on one line.
- Watching a character or block device by name is an error. `/dev/null` still means "watch nothing".
  Pipes and sockets are still accepted, and so is a folder with devices in it.

It doesn't check permissions itself, or hide events: what may be seen is for the system to decide.

## Testing

- 5 new tests, and all of the existing ones for `watchexec` and `watchexec-cli` pass on Linux.
- Tried by hand as `nobody`: closed, listable, and searchable folders, named or inside a tree, opened
  or closed later, ignored, and with polling.
- Not tried: macOS, Windows, or FreeBSD.

## To decide, or check

- Refusing devices breaks `-w /dev/ttyUSB0` to notice that it's plugged in or out. The error suggests
  watching the folder and filtering instead. It could be a warning.
- Every refused folder now has a message, so watching a large tree with many can be noisy.
- With `--poll`, each unreadable path is still reported at every scan. Now that messages are
  different, more of them show. This probably needs its own fix.
- The documentation of `--watch` doesn't mention devices.

# Watchexec: paths that we aren't allowed to watch, and devices

- **Pick up:** the refusals are taken. Yes for the part about devices, the last commit on the branch.
- **Patch:** [`refused-paths.patch`](refused-paths.patch), also the branch `refused-paths` in
  watchexec/watchexec
- **Base:** watchexec main at `38d0b56`
- **Files:** `crates/lib/src/sources/fs.rs` and `fs/recursor.rs`, `crates/cli/src/config.rs`,
  `crates/cli/src/args/filtering.rs`

## Partly submitted

watchexec/watchexec#1258 has everything here except for devices, which are a separate decision. It's
on top of #1254, and differs from the patch:

- What's in a directory that is opened isn't reported as created. #1254 would otherwise do that.
- A path several levels inside a directory that can't be searched is found when that is opened.
  The CLI refuses such a path at the start, so this is for users of the library.
- What was refused is in an ordered set, so that each change doesn't look at all of it.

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
- Watching a character or block device by name prints a warning. If the system doesn't report what
  programs write to devices, it's an error instead. `/dev/null` still means "watch nothing". Pipes
  and sockets are still accepted, and so is a folder with devices in it.

It doesn't check permissions itself, or hide events: what may be seen is for the system to decide.

## Devices

On Linux 6.18, with a terminal:

| | Watched by name | Through its folder |
| --- | --- | --- |
| A program writes to it | `MODIFY` | Nothing |
| Someone types | Nothing | Nothing |
| A program reads what was typed | `ACCESS`, which Notify doesn't ask for | Nothing |

The second column is [a change from December
2025](https://mirrors.lzu.edu.cn/git/linux-nf/-/commit/635bc4def026a24e071436f4f356ea08c0eed6ff),
because it showed activity to people who can't read the device. Watching it by name needs read
access, so the same reason doesn't apply there.

To find out if it works, `device_writes_are_reported` watches `/dev/null`, writes a byte to it, and
waits up to a second for an event. The kernel has no difference between devices here, and a write to
any other device could do something. It only runs if a device is named, and not with `--poll`.

This adds `notify` as a dependency of the CLI. It was already one through the library.

## Testing

- 5 new tests, and all of the existing ones for `watchexec` and `watchexec-cli` pass on Linux.
- Tried by hand as `nobody`: closed, listable, and searchable folders, named or inside a tree, opened
  or closed later, ignored, and with polling.
- Not tried: macOS, Windows, or FreeBSD.

## To decide, or check

- The error for devices is untested on a real system that needs it. It was only simulated, by making
  the watch fail silently. macOS may be such a system, as FSEvents may not cover `/dev`.
- Every refused folder now has a message, so watching a large tree with many can be noisy.
- With `--poll`, each unreadable path is still reported at every scan. Now that messages are
  different, more of them show. This probably needs its own fix.
- The documentation of `--watch` doesn't mention devices.

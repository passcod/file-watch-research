# Notify: a fanotify backend, one directory at a time

**A prototype to learn from**, not something to merge. [`fanotify.patch`](fanotify.patch) is for `git apply` on `main` at
`69fda31`. It adds `notify/src/fanotify.rs` with a `FanotifyWatcher`, and doesn't change what `RecommendedWatcher` is.

## What came out

It needs no root, and it's as correct as I could get inotify to be:

| Every timing of 6,438 sequences of three operations | inotify, main | inotify, with `notify-watch-before-telling` | fanotify |
| --- | --- | --- | --- |
| Something missing | 399 | 0 | **0** |
| Something left over | 241 | 0 | **0** |
| Reported at a path where it never was | Not compared | 39 | 14 |

- **1,800 random runs as an ordinary user**, on ext4, Btrfs, and overlayfs: nothing wrong.
- **When events are lost**, or a watch is refused, once at each possible place, with two operations: nothing missing. In 4 sequences of the refused
  kind, a directory stays unwatched after its parent was renamed. The error had named its old path.
- **Cost**, for 50,000 directories: about as fast as inotify to begin (0.34 and 0.35 s), but 36 MB of memory instead of 23.

## Is it worth it?

**Not to replace inotify now, I think.** With the inotify patch, both are equally correct, and this one uses more memory, and is
blocked by Docker's default rules, so inotify would have to stay as well. What speaks for it:

- **It's simpler.** Each event has the identity of the directory and of what changed. The directories are a tree by identity, so a rename
  moves one node, and there are no paths to rewrite. A directory is opened once, checked, watched, and listed through the same
  descriptor. It can't be mixed up with another one that has taken its path.
- **A rename is one event** with both names, so there's no pairing and no waiting for the second half.
- **It could also watch a whole filesystem** where there are the rights for it: one mark, ready in about 1 ms, and no gap for new
  directories. See [`probes`](../../probes). That's where fanotify is clearly better, and the format of the events is the same.

## What makes it hard

- **The kernel merges events.** All that happens to one entry goes into the *first* event for it that still waits, also if there are
  others in between. So a deletion can come before the renames that led up to it, and `a` → `b` → `a` → `b` is only two events.
  Everything that waits has to be read first, then `sort_merged` and `check_renames` repair it.
- **Listing gets ahead of the events.** A new directory is watched and then listed, and the listing shows things for which older events still
  wait. What was found wins over those (`is_outdated`, `is_ahead`).
- **A watch can't be removed from a directory that has left**, as that needs its path. Its events are ignored, and the
  memory is lost until the watcher is dropped.

## Not done

Links are never followed, files can't be watched by themselves, watches must not overlap, and there are no unit tests. The kernel has to be
6.5 or newer because of one flag (`AT_HANDLE_FID`). Without that flag, 5.17 should do, but I only tried 6.18 and 7.0.

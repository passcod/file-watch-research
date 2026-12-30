# Notify: fanotify, with and without root

**Prototypes to learn from**, not something to merge. They are now also [a crate of their own](https://github.com/watchexec/notify-external/tree/main/crates/fanotify), which is where they should go on. [`fanotify.patch`](fanotify.patch) is for `git apply` on `main` at
`69fda31`. It adds four things, and doesn't change what `RecommendedWatcher` is:

| | What it is | Needs |
| --- | --- | --- |
| `WholeFanotifyWatcher` | One mark for the whole filesystem | Root |
| `FanotifyWatcher` | A mark for each directory | Nothing, but Linux 5.17 |
| `FanotifyWatcher::from_descriptor` | One mark that another process made as root | A helper that starts as root |
| `LinuxWatcher` | Tries these in order for each path, then inotify | Nothing |

## What came out

**With root, it's much better than inotify. Without root, it isn't worth it by itself.**

50,000 directories with 4 files each, on ext4 and Linux 6.18, measured with [`watch-cost`](../../watch-cost). The kernel's memory is what stays after its
caches are dropped:

| | Process | Kernel | Start | Start, nothing cached |
| --- | --- | --- | --- | --- |
| inotify, main | 22.5 MB | 65 MB | 367 ms | 2.4 s |
| inotify, with `notify-watch-memory` | 12.5 MB | 65 MB | 357 ms | 2.4 s |
| fanotify, each directory | 6.0 MB | 64 MB | 331 ms | 2.4 s |
| **fanotify, whole filesystem** | **0.06 MB** | **about 0** | **0.1 ms** | **0.6 ms** |
| fanotify, descriptor from a helper | 6.0 MB | 0.1 MB | 299 ms | 2.3 s |
| fanotify, helper sends the events | 0.06 MB, and 0.26 MB in the helper | about 0 | 1.3 ms | 2.6 ms |

- **Most of the memory is the kernel's.** A watch on a directory keeps its inode in memory, about 1.3 KB on ext4, with inotify and
  fanotify alike.
- **One change** is reported after 0.12 to 0.16 ms by all of them, and programs that write in the tree are slowed down equally.
- **A queue that nobody reads** takes about 1 MB in the kernel for both.
- **The whole filesystem has a price:** what happens elsewhere on it. A program that made and removed 20,000 files outside the tree took 386 ms
  instead of 232, and the watcher used 69 ms. Before the kernel was told to ignore the busiest directories, it was 528 and
  208 ms. inotify takes no time for that.

Correctness, for every timing of 6,438 sequences of three operations with [`interleave`](../../interleave):

| | inotify, main | inotify, with `notify-watch-before-telling` | fanotify, each directory | fanotify, whole filesystem | fanotify, descriptor from a helper |
| --- | --- | --- | --- | --- | --- |
| Something missing | 399 | 0 | 0 | **0** | 0 |
| Something left over | 241 | 0 | 0 | **0** | 0 |
| Still watches what left | 0 | 0 | 1,314 | **0** | Doesn't apply |
| At a path where it never was | Not compared | 39 | 14 | **0** | 12 |
| Reported before its directory, or twice | Not compared | Not compared | 0 | **0** | 20 |

Random runs on ext4, XFS, btrfs, tmpfs, and overlayfs found nothing wrong either, where each of them works.

## With root

Nothing is listed, and no directory has to be known before something happens in it. So there's no gap for new directories, which is where most of
inotify's trouble comes from. `whole.rs` is under 700 lines.

An event has the handle of its directory. Root can open that, and `/proc/self/fd` says where it is now. It may have moved since
the event, but then the events that wait have a later one that moves or deletes it, and that says where it was before (`place`).
What has been found out is only kept while it's useful.

Where it doesn't work, `LinuxWatcher` goes on to the next one:

- **btrfs subvolumes** refuse it (`EXDEV`). Fedora and openSUSE have `/home` on one, so this matters.
- **overlayfs** can't open by handle, unless it's mounted with `nfs_export=on`.
- **Other filesystems mounted inside the tree** would need a mark each. The prototype refuses such a tree.

## Without all of it being root

[`split.py`](../../probes/split.py) shows what the kernel allows, and [`watch-cost/src/split.rs`](../../watch-cost/src/split.rs) has both
versions:

- **A helper that opens fanotify, places the mark, passes the descriptor on, and exits.** Reading needs no privileges at all. But then the process
  sees the names of everything that changes on that filesystem, also in private directories of other users, with process IDs. So
  it's for a machine with one user, or a process that is trusted with that. It has to know the tree, as it can't open by handle.
- **A helper that stays, and sends paths.** After the mark is placed, it only needs `CAP_DAC_READ_SEARCH`, to open directories by handle.
  It runs as an ordinary user apart from that, with a seccomp filter that lets it open directories but no files. It only sends what is in the watched
  directory. It would still have to check whether the user may see each directory. The prototype doesn't.

A thread with privileges in an otherwise ordinary process also works, as Linux has them per thread. But threads share their memory, so it
protects nothing.

A daemon that has root anyway can use `WholeFanotifyWatcher` directly.

## Choosing while running

`LinuxWatcher` (under 200 lines) tries, instead of comparing versions: it also depends on privileges, the sandbox, and the filesystem. What
[`fanotify-choice`](../../fanotify-choice) found, as root and as an ordinary user:

| Linux | ext4, XFS, btrfs, tmpfs, FAT | btrfs subvolume, FUSE | overlayfs |
| --- | --- | --- | --- |
| 5.15 | inotify | inotify | inotify |
| 5.17, 6.1, 6.4 | fanotify | inotify | inotify |
| 6.6 | fanotify | inotify | fanotify |
| 6.12, 6.15, 7.0 | fanotify | fanotify | fanotify |

- In Docker it's inotify, as the default rules block fanotify. With `CAP_SYS_ADMIN` it's fanotify.
- If something is mounted in the tree that fanotify can't watch, inotify takes over for that part.
- 5.4 and 5.10 didn't start in the test, so they weren't tried. The kernel's fanotify features were also
  [added to 5.10.220 later](https://github.com/notify-rs/notify/issues/497), which is another reason to try instead of comparing versions.
- It keeps all of the inotify code, so this doesn't make Notify simpler.
- Using the whole filesystem whenever there's root may surprise people, because of the cost above. It could be an option.

## What makes it hard

- **The kernel merges events.** All that happens to one entry goes into the *first* event for it that still waits, also if there are
  others in between. So a deletion can come before the renames that led up to it, and `a` → `b` → `a` → `b` is only two events.
  Everything that waits has to be read first, then `sort_merged` and `check_renames` repair it.
- **Listing gets ahead of the events**, with a mark for each directory. The listing shows things for which older events still wait. What was found
  wins over those (`is_outdated`, `is_ahead`).
- **A mark can't be removed from a directory that has left**, as that needs its path. Its events are ignored, and the
  memory is lost until the watcher is dropped. A mark for the whole filesystem doesn't have this problem.

## Not done

Links are never followed, files can't be watched by themselves (`LinuxWatcher` uses inotify for those), watches must not overlap, and there are no
unit tests.

# Notify: changes are lost between a new directory's event and its watch on Linux

- **Patch:** [`watch-before-telling.patch`](watch-before-telling.patch), for `git am`
- **Base:** `inotify-rename-paths` at `c639866`, so it goes after notify-rs/notify#1152 and
  [`notify-rename-paths`](../notify-rename-paths)
- **Files:** `notify/src/inotify.rs`, and the changelog

Found with [`interleave`](../../interleave), which runs the real backend and tries every place for file
operations between its system calls.

## The problems

**1. Notify reports a directory first, and watches it second.** Who hears of a new directory reads it, and
relies on events from then on. What changes in between is lost:

- A file that's deleted then is never reported as gone. It's enough to make a directory with a file, and to
  delete the file quickly.
- If the directory was moved there, new files and writes are lost as well.

The kqueue backend already does it the other way around, with a comment that says why.

**2. After lost events, some directories are never watched.** When the kernel's queue overflows, Notify sends
`Flag::Rescan`, so programs read everything again. But Notify itself does nothing. Directories that were
created in the lost part have no watch, and **nothing in them is reported from then on**. This is in 9.0.1 as well.

**3. The kernel merges two renames to the same name that directly follow each other**, as it only compares the
name and the kind. Notify then hears of the first only, and the directory of the second isn't watched.

## The change

- **Watch first, then tell.** The event for a new directory is sent once it's watched, and that for a moved
  one once everything in it is. If something else happens to it before, its event comes first.
- **After an overflow, all watches are added again, and then the rescan is sent.**
- **If a watch ends without a removal, and there's a directory at the path**, it's treated as moved there.
- Events through a directory that has already left aren't reported any more. They had paths that never existed.
- A directory that can't be watched is still reported, next to the error.

## Results

The number of sequences for which some timing breaks the contract. There are 564 with two operations, and
6,438 with three, in about 290,000 runs.

| | `main` | `inotify-rename-paths` | With the patch |
| --- | --- | --- | --- |
| Two operations: files missing, left over, or writes not reported | 23 | 0 | 0 |
| Two operations and a lost queue: a directory isn't watched any more | 188 | 188 | 0 |
| Three operations: missing | 399 | 63 | 0 |
| Three operations: left over | 241 | 86 | 0 |
| Three operations: writes not reported | 34 | 5 | 0 |
| Three operations: a directory isn't watched any more | 0 | 4 | 0 |
| Three operations: a program that believes each kind is misled | 302 | 66 | 0 |

- 213 tests of `notify` pass, with 3 new ones that fail without the patch, and those of the debouncers.
- One existing test expects something else now: a new directory below a renamed one is reported at its new path,
  and not at the old one as well.
- 2,800 random runs of `notify-fuzz` are clean.
- 10,000 new directories, writes, renames, and removals take as long as before.

## To check in review

- **It's a big change to the main loop**, about 380 lines without tests. The overflow part (`watch_again`) is
  separate and small, and could go first, on its own.
- **After an overflow, everything is walked again.** That's the price for being right.
- **When the limit of watches is reached**, the walk stops, and the error names one directory only.
- [`notify-watch-memory`](../notify-watch-memory) changes the same places, so one of them has to be adapted.

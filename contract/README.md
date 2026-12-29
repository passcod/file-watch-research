# What Notify could promise

A draft, to discuss with Notify's maintainers. Notify's documentation describes what each system does,
but never says what a program may rely on everywhere. This tries to, and says where it isn't true yet.

> Events may be late, repeated, or merged. But once things go quiet, a program that follows them has
> the real tree, or was told that it has to look again.

## Promises

**C1. The end is right.** Once changes stop and the events have arrived, following them gives the
paths that exist, and every file whose content changed was named at least once since its last change.
If Notify can't be sure of that, it says so, with C5 or C6.

**C2. From when `watch` returns.** Changes made after that are covered. Those made during the call may
be.

**C3. Watching something else doesn't lose anything.** Adding or removing a path keeps the events of the
paths that stay.

**C4. New directories come with their contents.** Whatever is in a directory that was created below a
recursive watch is reported, also if it was there before Notify saw the directory. A directory that is
*moved* somewhere below a watch is only sure to be reported itself. Its contents can be, but needn't.

**C5. Lost events are announced.** When the system drops events, or may have, there is an event with
`Flag::Rescan`. The program has to look at everything it watches again.

**C6. What can't be watched is an error, and only that.** If a part of a tree can't be watched, there is
an error with its path, and the rest is watched.

**C7. Paths are how they were asked for.** An event names a path below the one that was given to `watch`,
in the same spelling. It's the path at the time of the change, or a later one, never an earlier one.

**C8. A watch is for what was there when it began.** If that file or directory is removed or renamed,
there is an event for it. After a removal, the watch is over, and what appears at the same path later
isn't watched. To follow a path instead, watch the directory above it as well.

**C9. Nothing that is known is created again.** After a `Create` for a path, there's no other one until
it's removed, renamed, or replaced. Notify doesn't know what was there before it began to watch, so this
is only about what it has reported.

## Not promised

- **Every change.** Several writes can be one event. What was created and removed before Notify could
  look may never be named.
- **What exactly happened.** `Create`, `Modify`, and `Remove` are the best guess. A file that a program
  has read by itself can still be "created" later. Programs should look at the file.
- **Anything about the directories above a watched path.** If one is renamed or removed, there may be no
  event, and later ones can have the old path, or not come at all. A program that cares has to watch
  those directories too, as Watchexec does.
- **Renames as pairs.** A rename is either one event with both paths, or the old path gone and the new
  one there.
- **An order between different paths**, except that a directory comes before what's in it.
- **When.** There is no upper limit for how late an event is. See
  [`notify-sync`](../handoffs/notify-sync) for a way to wait for those that are due.
- **Anything about file systems that don't report changes**: network mounts, some containers, `/proc`.

## What a program has to do

1. Start to watch, and then read the tree. The other way around leaves a gap.
2. For each path in an event, look at what's there now, whatever the kind says.
3. If a directory appears, read it too. It can have been moved there, and on Windows that looks just like
   a new one, even if it came from another directory below the same watch.
4. For `Flag::Rescan`, read everything again.
5. Handle errors: one may mean that a part isn't watched.

## Where it holds now

From [`notify-fuzz`](../notify-fuzz), [`sync-check`](../sync-check), and
[`pathwatch-claims`](../pathwatch-claims), for main after 9.0.1. "Yes" means that no test broke it.

| | inotify | FSEvents | Windows | kqueue |
| --- | --- | --- | --- | --- |
| C1 | No: renames, [patch](../handoffs/notify-rename-paths) | Nearly: [hard links](../handoffs/notify-fsevents-removal), and [a watched path that comes back](../handoffs/notify-fsevents-root-returns) | Nearly: [files watched in another case](../handoffs/notify-windows-file-case) | No, [patch](../handoffs/notify-kqueue-new-entries) |
| C2 | Yes | Yes | Yes | Yes |
| C3 | Yes | Yes | Yes | Yes, with the patch |
| C4 | No: #1152 | Yes | Yes | No, [patch](../handoffs/notify-kqueue-new-entries) |
| C5 | Yes | Yes | Yes | Not needed: it looks for itself |
| C6 | Yes, but see below | Doesn't apply | Not tested | Yes, but see below |
| C7 | No: renames, [patch](../handoffs/notify-rename-paths) | Yes | Yes | No: some renames |
| C8 | Yes | No: the watch follows the path | Directories: yes. Files: no, the watch follows the path | Yes |
| C9 | Nearly: if a directory is made twice within a batch | No, [patch](../handoffs/notify-fsevents-repeated-creations) | Yes | Yes |

- **C6:** At the limit of watches, `watch` can fail and still watch a part.
- **C8:** `PollWatcher` follows the path too. After a rename, inotify and Windows go on with the old path,
  and kqueue ends the watch. C8 leaves that open.

With the debouncer, C1 doesn't hold on any system when a renamed path is used again. #1153 fixes some
of that, and [`notify-debouncer-seal`](../handoffs/notify-debouncer-seal) more. On macOS it also
doesn't hold for renaming a file soon after it's created, which
[`notify-debouncer-young-renames`](../handoffs/notify-debouncer-young-renames) fixes.

## Decided

By Félix, on 29 December 2026, for working with. The maintainers haven't seen it.

1. **A directory that is moved in** is reported by itself, as Linux and Windows do it (C4, and rule 3).
2. **`Create` isn't sent again** for a path that is known (C9). Only FSEvents does so regularly, and
   [it doesn't mean anything](../fsevents-flags).
3. **A watch ends with what it watches** (C8), as with inotify, kqueue, and directories on Windows.
4. **What happens above a watched path isn't noticed.** That's for the program to do.

## To decide

1. **What FSEvents should do about 3 and 4.** It can't follow a file that's moved. If it says nothing when a
   directory above is renamed, the watch just goes quiet, where the others go on under the old path. Now
   it reports that the path is gone.
2. **Whether to end watches of single files on macOS and Windows** when the file is replaced. C8 says so, but
   many editors save by replacing the file. Programs that watch one file work there now, and would stop
   after the first save, as they do on Linux.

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
recursive watch is reported, also if it was there before Notify saw the directory.

**C5. Lost events are announced.** When the system drops events, or may have, there is an event with
`Flag::Rescan`. The program has to look at everything it watches again.

**C6. What can't be watched is an error, and only that.** If a part of a tree can't be watched, there is
an error with its path, and the rest is watched.

**C7. Paths are how they were asked for.** An event names a path below the one that was given to `watch`,
in the same spelling. It's the path at the time of the change, or a later one, never an earlier one.

**C8. The end of a watch is reported.** If the watched path itself is removed or renamed, there is an
event for it, and it's documented whether the watch carries on.

## Not promised

- **Every change.** Several writes can be one event. What was created and removed before Notify could
  look may never be named.
- **What exactly happened.** `Create`, `Modify`, and `Remove` are the best guess. A file that's known can
  be "created" again, for instance when an editor replaces it. Programs should look at the file.
- **Renames as pairs.** A rename is either one event with both paths, or the old path gone and the new
  one there.
- **An order between different paths**, except that a directory comes before what's in it.
- **When.** There is no upper limit for how late an event is. See
  [`notify-sync`](../handoffs/notify-sync) for a way to wait for those that are due.
- **Anything about file systems that don't report changes**: network mounts, some containers, `/proc`.

## What a program has to do

1. Start to watch, and then read the tree. The other way around leaves a gap.
2. For each path in an event, look at what's there now, whatever the kind says.
3. If a directory appears, read it too, unless C4 also comes to cover directories that are moved in.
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
| C7 | No: renames, [patch](../handoffs/notify-rename-paths), and directories above | Yes | Except directories above | No: some renames, and directories above |
| C8 | Except directories above | Yes | Except directories above | Except directories above |

- **C6:** At the limit of watches, `watch` can fail and still watch a part.
- **C7 and C8:** When a directory *above* a watched path is renamed, nothing is reported, and later
  events have the old path. That can't be fixed without watching the directories above, so either the
  promise ends at the watched path, or Notify does that.

With the debouncer, C1 doesn't hold on any system when a renamed path is used again. #1153 fixes some
of that, and [`notify-debouncer-seal`](../handoffs/notify-debouncer-seal) more. On macOS it also
doesn't hold for renaming a file soon after it's created, which
[`notify-debouncer-young-renames`](../handoffs/notify-debouncer-young-renames) fixes.

## To decide

1. **A directory that is moved in.** On Linux and Windows, only the directory is reported. kqueue can't
   tell it from a new one, so its patch reports everything. Either C4 covers these too, which can mean
   very many events, or rule 3 above stays, and Notify's documentation has to say it.
2. **Whether `Create` can be sent again** for a path that is known. FSEvents does it, so C1 allows it.
3. **Whether to promise the end of a watch the same way everywhere** (C8). Today, half of the backends
   follow the path and half follow the file.
4. **Whether to notice renames above a watched path** (C7 and C8), or say that they aren't.

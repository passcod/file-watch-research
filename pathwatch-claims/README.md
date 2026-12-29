# pathwatch's complaints about Notify

[pathwatch](https://github.com/shulaoda/pathwatch) is a file watcher which was written for
[Rolldown](https://rolldown.rs), with [a list](https://github.com/shulaoda/pathwatch/issues/1) of 35
problems of Notify that it avoids. **The list is about Rolldown's fork of Notify** (at `08153c8`, in
October 2026), and partly about how Rolldown uses it. This acts them out with Notify itself.

    cargo run --release                 # all
    cargo run --release -- I1 W7        # some

CI runs it on Linux, macOS with FSEvents and kqueue, and Windows, and saves the output to the
`results` branch. The numbers are those of the list. C1 to C9 are [the draft of what Notify could
promise](../contract), and so are what makes something a bug here.

## In short

| | Complaints |
| --- | --- |
| **Bugs in Notify**, all with a patch now | 6: I1, F4, F5, D3, W7, K |
| **True, and not documented**, with a patch for the documentation | 5: I4, I5, I8, W1, W5 |
| **True, and a choice** that's documented | 8: I2, I3, I9, F7, W4, W8, D2, P3 |
| **True, and a choice** to think about | 3: F2, P2, W12 |
| **Not true for Notify** | 12: I6, I7, F1, F3, F6, W2, W3, W6, W9, W10, D1, P1 |
| **Can't tell** | 1: W11 |

## Bugs

| | What | Breaks | Where | Handoff |
| --- | --- | --- | --- | --- |
| I1 | Files in new folders aren't reported. Of 90, the worst of 5 tries had 0 to 86, against 90 with the patch | C4 | Linux | notify-rs/notify#1152 |
| K | Only the first of several new files is reported: 122 to 161 of 3,000, against all with the patch | C1, C4 | kqueue | [notify-kqueue-new-entries](../handoffs/notify-kqueue-new-entries) |
| F5, D3 | Renaming a file soon after it's created never says that the old name is gone. Not on Windows, unlike in the fork | C1 | macOS, debounced | [notify-debouncer-young-renames](../handoffs/notify-debouncer-young-renames) |
| F4 | FSEvents reports each change to a young file as a creation as well | C9 | macOS | [notify-fsevents-repeated-creations](../handoffs/notify-fsevents-repeated-creations) |
| W7 | A watched *file* whose path has other capitals than on the disk is accepted, and never reported | C1 | Windows | [notify-windows-file-case](../handoffs/notify-windows-file-case) |

Looking into F5 also showed that **notify-rs/notify#1153 breaks renames on macOS**: the old name is
reported again after them. That's in [notify-1153-macos-renames](../handoffs/notify-1153-macos-renames).

## True, but not documented

All are in [notify-doc-gaps](../handoffs/notify-doc-gaps).

| | What | Why it isn't a bug |
| --- | --- | --- |
| I4, I5, W5 | When a directory above a watched path is renamed, there's no event, and later ones have the old path. On inotify, kqueue, and Windows | These systems follow the file, and say nothing about what's above. Noticing it means watching every directory above. That's left to programs, and the draft says so |
| W1 | On Windows, a directory above a watched one can't be renamed by anyone | Windows refuses it while there's an open handle below |
| I8 | If the limit of watches is reached partway, `watch` fails, and yet a part is watched and `watched_paths` has it | Could be either way, but has to be said. In the fork, nothing is watched then |

## True, and a choice

pathwatch wants the same behaviour everywhere, and to follow *paths*. Notify reports what each system
says, and mostly follows what that system does. Neither is wrong, but these won't go away:

| | What | What Notify does instead |
| --- | --- | --- |
| I2, W4 | A watched file or directory that's removed or renamed, and made again, isn't watched | It reports the end, and has to be asked again. FSEvents and polling carry on. There's a table in the documentation |
| I3, W8 | A path that doesn't exist can't be watched | It's an error everywhere. Watch the directory above |
| I9 | Reading a file makes an event on Linux | On by default as in version 8, and `EventKindMask::CORE` turns it off |
| F7 | There's a limit for the number of paths on macOS | It protects from a bug of macOS, and says so |
| D2 | Removing a directory is one event with the debouncer | It's a feature. Programs have to forget what was below |
| P3 | Polling can miss a write of the same size within a tick of the clock | `with_compare_contents` finds it |

And three that could reasonably be changed:

- **F2:** On macOS, if a watched path goes away with a directory above it, and comes back, the last event
  says that it's removed. The draft now says that Notify needn't notice either, and that a watch ends
  with what it watches. What that means for FSEvents is
  [still to decide](../contract#to-decide), so
  [the patch](../handoffs/notify-fsevents-root-returns) that reported the return is on hold.
- **P2:** Polling reports a directory that it can't read at every scan, so 11 to 16 times in 1.5
  seconds. Once, until something about it changes, would be friendlier. kqueue's backend does
  something like that already.
- **W12:** Making a file read-only on Windows is `Modify(Any)`, the same as a write. Windows can tell
  them apart if they're asked for separately, but that needs a second handle for each directory.

## Not true for Notify

| | The complaint | What Notify does |
| --- | --- | --- |
| I6 | One unreadable folder stops the whole watch | It reports an error for that folder, and watches the others (C6) |
| I7, F6, W6 | Lost events are silent, or easy to miss | There's a rescan notice each time that anything was missing, on Linux, macOS, and Windows (C5) |
| F1, W9 | Watching more paths loses events | 400 of 400, on all three (C3) |
| F3 | Paths through a link are never matched | Events have the path as it was asked for (C7) |
| W2 | A removed directory is never let go, and breaks later calls | Its removal is reported, other watches carry on, and it can be watched again |
| W3 | One bad path fails the whole batch | Those before it are watched, and the error has the bad one and the rest |
| W10 | A failure to continue is silent | From the code: it's an error, and the watch ends |
| D1 | Watching a batch goes around the debouncer | Renames in it are paired |
| P1 | A file that's replaced by an older one is missed when polling | It's reported, whichever the date |

**W11** says that a directory without permission is read again at once, over and over. The code does
retry, and if Windows kept failing the same way it would be a busy loop. It wasn't seen, and there's
no easy way to provoke it.

## Not checked

- What the list says about Rolldown itself, such as that it ignores rescan notices.
- Its measurements of the fork.

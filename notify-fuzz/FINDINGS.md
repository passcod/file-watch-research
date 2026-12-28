# Findings

Counts are for Notify at `8b60b15` (just after 9.0.1) unless noted. "Seen" means that real events
showed it, not only made-up ones.

## Open

**Linux: a file created just after its directory is renamed gets the old path.** Seen, without the
debouncer. After `mv old new && touch new/file`, the creation is reported as `old/file` in 98 of 100
runs, and in none if the file comes 1 ms later. Notify handles a batch of events first, and only
then updates the paths of its watches. `after_rename` shows it. notify-rs/notify#1152 doesn't change
this.

**Windows: moving a directory into another one says nothing about its contents.** Seen. It arrives
as a removal and a creation, not as a rename, so a consumer can't tell that the "new" directory
may already have something in it. Either the contract asks consumers to list new directories, or
Notify does it for them.

**Debouncer: a rename over a file, then of that file, loses the removal.** Seen on Linux.
Rename `c` over `a`, then `a` to `b`: it reports `c` to `b`, and `a` seems to be still there. On
Linux and macOS the events don't say that something was replaced, so this needs a decision. The same
happens when a file is moved in over `b` and then renamed: `b` seems to be still there.

**Debouncer: an event is lost when its path is used again after a parent moved.** Made-up events
only. Create `b/a`, rename `b` to `c/b`, create `b`, and rename `c` to `b/a`: the creation of the
file is never reported.

## Looked at, and not a problem so far

**macOS: one notification for a deletion and a new creation.** Apple's documentation allows it, and
it would make Notify report the creation first and the removal last. It wasn't seen in the probes
or in 400 fuzz runs on a current macOS: flags were joined up to a removal, and the next creation
came separately. Older versions may differ. `--merge` still has this behaviour.

## Submitted

- notify-rs/notify#1152: files in new directories on Linux.
- notify-rs/notify#1153: events below renamed directories in the debouncer.

**A file which is created again after a rename is lost by the debouncer.** Seen on Windows, and
now fixed in notify-rs/notify#1153, from `e84179f3`. Create `b`, rename it to `a`, and create a new
`b`, as when rotating a log. The new `b` is never reported. If the new `b` exists before the
debouncer handles the first events, the file ID it caches for `b` is the new one, so it can't pair
the rename. It then skips the second creation as a duplicate of the first. The same happens on any
platform when the first `b` is moved out of the watched directory, which `--outside` does.

The pull request has [`debouncer-recreated-path.patch`](patches/debouncer-recreated-path.patch), and
a change to how a rename finds its first half. With the patch alone, a creation between the two
halves of a rename made the debouncer report the renamed file as gone. Neither fuzzer does that, so
only unit tests cover it.

Wrong only after the debouncer, in 6,000 runs of `synthetic --late 3` with made-up events:

| Options | main | #1153 at `f3cabaa6` | #1153 at `e84179f3` |
| --- | --- | --- | --- |
| `--platform windows` | 11 | 7 | 0 |
| `--platform windows --outside` | 7 | 6 | 0 |
| `--platform inotify --outside` | 20 | 18 | 2 |
| `--platform fsevents --outside` | 2 | 1 | 1 |

From one CI run on real machines, with operations as fast as possible:

| Test | Runs wrong on main | With the pull request |
| --- | --- | --- |
| #1152: Linux, raw events, no renames: something missing | 30 of 150 | 0 of 150 |
| #1152: Linux, raw events, renames: something missing | 20 of 150 | 0 of 150 |
| #1153: Windows, debounced: something missing | 13 of 300 | 7 of 300 |
| #1153: Windows, debounced: something left over | 6 of 300 | 0 of 300 |

That run had #1153 at `f3cabaa6`. What is left on Windows fits the lost file above, and the open
finding about directories.

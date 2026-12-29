# Findings

Counts are for Notify at `8b60b15` (just after 9.0.1) unless noted. "Seen" means that real events
showed it, not only made-up ones.

## Open

**Linux: a file created just after its directory is renamed gets the old path.** Seen, without the
debouncer. After `mv old new && touch new/file`, the creation is reported as `old/file` in 98 of 100
runs, and in none if the file comes 1 ms later. Notify handles a batch of events first, and only
then updates the paths of its watches. `after_rename` shows it. notify-rs/notify#1152 doesn't change
this. A patch is in
[handoffs/notify-rename-paths](../handoffs/notify-rename-paths).

**macOS: removing a file and linking the same file again ends with a removal.** Seen, without the
debouncer. With `a` and `other` as hard links to one file, `rm a; ln other a` reports a creation and
then a removal. The model in `debouncer-check` predicted it, and `relink` shows it. A patch is in
[handoffs/notify-fsevents-removal](../handoffs/notify-fsevents-removal).

**Debouncer: a rename over a file, then of that file, loses the removal.** Seen on Linux.
Rename `c` over `a`, then `a` to `b`: it reports `c` to `b`, and `a` seems to be still there. On
Linux and macOS the events don't say that something was replaced, so this needs a decision. The same
happens when a file is moved in over `b` and then renamed: `b` seems to be still there.

**Debouncer: events are lost or misplaced when a renamed path is used again.** Seen on
Linux, Windows, and macOS, on main and with notify-rs/notify#1153. Of the 13 in `cases.txt`, real
machines got this many right in CI: 2, 4, and 2 on main, and 5, 7, and 5 with #1153. For example, `touch dist/app && mv dist old && mkdir dist &&
touch dist/app` never reports the new `dist/app`. `debouncer-check` found this and others, which are
in [`cases.txt`](cases.txt). A design that fixes them is in
[handoffs/notify-debouncer-seal](../handoffs/notify-debouncer-seal).

**Debouncer: removing a directory drops the events of what was moved out of it.** Seen on all three.
Write `a/a/f`, `mv a/a b`, and `rm -r a`: `b/f` is never reported.

**macOS: creations are reported again.** Seen, in 129 of 877 with `real`. FSEvents repeats the created
flag with each change for up to half a minute, see [`fsevents-flags`](../fsevents-flags). A patch is in
[handoffs/notify-fsevents-repeated-creations](../handoffs/notify-fsevents-repeated-creations). On Linux,
0.1% are reported again, if a directory is removed and made again within one batch.

## Looked at, and not a problem so far

**Windows: moving a directory into another one says nothing about its contents.** Seen. It arrives
as a removal and a creation, not as a rename. [The draft](../contract) now leaves this to programs: they
read each directory that appears. The followers here do so since 29 December, and still count what's
missing from a directory that was really created. The runs on Windows in the tables below are older.

**macOS: one notification for a deletion and a new file.** This would make Notify report the
creation first and the removal last. Current macOS doesn't do it: flags are only merged for the
same file at the same path. `--merge` still has this behaviour, as Apple's documentation allows it.
When the same file comes back, it does happen: see above.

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

That run had #1153 at `f3cabaa6`. A later one had it at `e84179f3`, with the lost file above fixed:

| Test | Runs wrong on main | With #1153 |
| --- | --- | --- |
| Windows, debounced: something missing | 11 of 300 | 3 of 300 |
| Windows, debounced: something left over | 5 of 300 | 0 of 300 |
| Windows, debounced, `--outside`: something missing | 6 of 150 | 1 of 150 |
| Windows, debounced, `--outside`: something left over | 3 of 150 | 0 of 150 |

The four runs which are left on Windows all fit the open finding about directories. On macOS, nothing
was wrong with #1153.

Both pull requests together, on one Linux machine with `real`, 300 runs of each kind:

| Test | | main | #1152 | #1153 | Both |
| --- | --- | --- | --- | --- | --- |
| Raw events | missing | 32 | 0 | 27 | 1 |
| | left over | 1 | 2 | 3 | 1 |
| Debounced | missing | 38 | 4 | 36 | 2 |
| | left over | 5 | 6 | 0 | 2 |
| Debounced, `--outside` | missing | 52 | 27 | 24 | 2 |
| | left over | 3 | 4 | 0 | 0 |

Most of what is left looks like the open finding about files created just after a rename. One may be
something else, and wasn't traced: seed 16 without the debouncer, which creates `a`, renames it to `c`
and back, and then writes `a/b`. The last file is never reported. It doesn't happen on every run.

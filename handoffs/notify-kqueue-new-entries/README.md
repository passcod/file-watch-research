# Notify: kqueue only reports the first new entry

- **Branch:** `kqueue-new-entries` in notify-rs/notify, on `main`. No pull request yet.
- **Patch:** [`new-entries.patch`](new-entries.patch), the whole branch as one diff, for `git apply`
- **Base:** notify main at `69fda31`. It also applies to `8b60b15`, and doesn't need #1152.
- **Files:** `notify/src/kqueue.rs`, and the changelog

## The problem

kqueue only says that a directory changed. The backend then looks for *the first* entry without a
watch, reports that one, and watches the others without a word. So of several files that are created
before it wakes up, all but one are never reported, and neither is anything in a new directory. A
comment in one of its tests says as much. It concerns the BSDs, iOS, and macOS with `macos_kqueue`.

## The change

- Every new entry is reported, and everything in new directories, a directory before its contents.
- New directories are read again once their watches are registered, for what came in between.
- Those creations come after the other events of the same batch. They are what's there *now*, and the
  batch can have the removal of an earlier entry of the same name.
- Entries that can't be watched, such as FIFOs, are remembered, and reported once. They were reported
  again for every change in their directory, instead of what had really changed.
- What was in a directory that has become a file counts as gone, rather than as an error.

## Results

[`notify-fuzz`](../../notify-fuzz) on macOS in CI, runs where something was missing at the end:

| | main | With this |
| --- | --- | --- |
| At once, no renames | 112 of 150 | 0 of 150 |
| At once, with renames | 97 of 150 | 0 of 150 |
| Up to 3 ms apart, with renames | 9 of 100 | 0 of 100 |
| At once, with renames, through the full debouncer | 209 of 300 | 1 of 300 |
| The same, with moves in and out | Ran out of time | 0 of 150 |

Notify's kqueue tests pass there, with 6 new ones.

## To check in review

- **The order of a rename changed.** The new name used to be reported before the old one, now it's
  after. `rename_dir` expected the former, and is changed. `rename_file` accepts both.
- **A directory that is moved in has all of its contents reported as created.** kqueue can't tell it
  from a new one, and otherwise nobody would know of them. It can be many events.

## Changed in review

The BSDs found races that macOS hardly shows. Each is a commit on the branch:

- **An entry replaced before its watch is registered** is added again. This was the second point under
  "Still wrong" here. The device and inode from before opening it are compared with those after
  registration. The inode can't be reused in between, as the descriptor holds it.
- **An entry whose type changes during the walk** is added again. The walk had seen a file, so the
  watch on what was now a directory wasn't recursive, and nothing in it was reported.
- **An entry that is gone before it can be watched** isn't reported, even if the name exists again.
- **A directory that can only be watched at a second attempt** is read again after registration too.
- **The removal of entries that can't be watched**, such as FIFOs, is reported.

The first point under "Still wrong" was not the case: since 1.2.1, the `kqueue` crate returns every flag
of a kevent. A change and then a rename reports both on all of the systems below, and has a test.

## Results on the BSDs

Notify was cross-compiled, and run in QEMU with 4 cores. All kqueue tests pass, 67 of them, also as an
ordinary user, and on tmpfs or mfs (those two with an earlier version of the branch). The fuzzer's runs
where something was missing / left over / not watched any more:

| | main | First patch | Branch |
| --- | --- | --- | --- |
| FreeBSD 14.4, UFS | 121/13/8 of 170 | 3/0/8 of 850 | 0/0/0 of 2850 |
| FreeBSD 15.2, ZFS | 118/18/10 of 170 | 2/4/4 of 850 | 0/0/0 of 2850 |
| NetBSD 10.2, FFS | 133/17/3 of 170 | 0/1/2 of 850 | 0/0/0 of 2850 |
| NetBSD 11.1, FFS | 133/11/4 of 170 | 0/1/6 of 850 | 0/0/0 of 2850 |
| OpenBSD 8.0, FFS | 130/14/6 of 170 | 0/2/3 of 850 | 0/0/0 of 2850 |
| DragonFly 6.4.2, HAMMER2 | 139/2/2 of 170 | 0/0/0 of 850 | 0/0/0 of 2850 |

The runs are those of the table above. The branch also had 2,000 more on each system, and its five kinds
of runs went at the same time. [`bsd`](bsd) has the full outputs. The branch is as fast as main: on
FreeBSD, 5,000 new files were all reported within 45 ms, where main reported 188 of them.

What differs between the systems:

- **DragonFly's tmpfs has no event for a file or directory that is replaced by a rename**, so its watch
  stays on the old one. HAMMER2 has it. The one test which needs it is skipped on DragonFly.
- **`Remove` and `Name(Any)` of a rename over an entry** come in either order.

## Still wrong

- **A directory that is replaced by a file just before it's read** gives a "Not a directory" error. The
  events are right. It was 3 of 17,100 runs, and main has the same.
- **`Name(Any)` doesn't say which side it is.** It's always the old name with kqueue, but a consumer
  that checks whether the path exists can find another file there. `RenameMode::From` would be exact.
- **Entries created while a new recursive watch is being added** are only found at the next change in
  their directory.

## Without a Mac

[`fake-kqueue`](fake-kqueue) stands in for the `kqueue` crate on Linux: it compares files whenever it's
asked for events, and merges changes like the real one. With it, and Notify's `cfg`s changed to build
the kqueue backend on Linux, its tests and `notify-fuzz` run there. It found most of the mistakes on
the way, but not all: the Mac found the last.

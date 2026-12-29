# Notify: kqueue only reports the first new entry

- **Patch:** [`new-entries.patch`](new-entries.patch), for `git am`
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

## Still wrong, before and after

1. **A change and then a rename of the same file or directory, before Notify wakes up, loses the
   rename.** They're one kevent with two flags, and the `kqueue` crate only returns the first that it
   checks for. The old name stays, and so does its watch. When reading a directory, looking for watched
   entries that aren't in it anymore would find these.
2. **An entry that's replaced by another of the same name between being opened and being registered.**
   The watch is then on the old one. This is likely the 1 of 300 above, and 2 other runs which left a
   directory unwatched, but that isn't confirmed. Comparing the inode from before it's opened with
   the one after registration would find it.

## Wanted: a run on the BSDs

All of the results above are from macOS on ARM. kqueue is an option there, but it's the default on
OpenBSD, NetBSD, DragonFly, and FreeBSD before 14.5, and none of those have been tried.

Cross-compile, and run the binaries in the VMs. A cross-compiled Notify uses kqueue on any version of
FreeBSD, unless the feature `freebsd_inotify` is on. Built on FreeBSD 14.5 or later itself, it would
pick inotify, and none of this code would run.

`x86_64-unknown-freebsd` and `x86_64-unknown-netbsd` have a prebuilt standard library in rustup.
`x86_64-unknown-openbsd` and `x86_64-unknown-dragonfly` don't, so they need nightly, `rust-src`, and
`-Z build-std`. All need a linker and the system's libraries for the target.

For Notify at `8b60b15`, without and then with the patch, this prints the path of the test binary:

    cargo test -p notify --lib --no-run --target $TARGET

Then the fuzzer, in `notify-fuzz` here. No feature is needed, as kqueue is the default. For the patched
one, add this to its `Cargo.toml`, with `path` for each of `notify`, `notify-types`,
`notify-debouncer-full`, and `file-id`:

    [patch."https://github.com/notify-rs/notify"]
    notify = { path = "…/notify/notify" }

    cargo build --release --target $TARGET

In the VM, with the test binary, `probe`, and `real`:

    ulimit -n 10000     # kqueue needs a descriptor for each file
    ./notify-… kqueue
    ./probe
    ./real --runs 150 --no-renames --show 3
    ./real --runs 150 --show 3
    ./real --runs 100 --pace 3000 --show 3
    ./real --runs 300 --debounce 50 --show 6
    ./real --runs 150 --outside --debounce 50 --show 3

Without the patch it can take half an hour, as it waits for events that never come. `--runs 30` is
enough to see the problem. Please put the outputs in a folder `bsd/` beside this file, with the system
and its version in their names.

What could differ from macOS:

- **Order and merging.** macOS sends a directory's write before the event of the entry itself. The fix
  shouldn't depend on that, but has only been seen with it.
- **Opening files.** FIFOs, sockets, and unreadable files are remembered as unwatched, which relies on
  what fails there and how. `entries_without_a_watch_are_reported_once` tests FIFOs.
- **Flags.** The systems don't agree on when a directory gets `NOTE_WRITE`, `NOTE_LINK`, and
  `NOTE_EXTEND`. If one only gets `NOTE_EXTEND` for a new entry, it isn't read at all, with or without
  the patch.
- **The file system.** UFS, ZFS, FFS, HAMMER2, and tmpfs may differ too, so please note which it was.

## Without a Mac

[`fake-kqueue`](fake-kqueue) stands in for the `kqueue` crate on Linux: it compares files whenever it's
asked for events, and merges changes like the real one. With it, and Notify's `cfg`s changed to build
the kqueue backend on Linux, its tests and `notify-fuzz` run there. It found most of the mistakes on
the way, but not all: the Mac found the last.

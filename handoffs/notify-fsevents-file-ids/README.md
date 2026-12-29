# Notify: pair macOS renames by file ID

- **Patches**, for `git am`:
  1. [`file-ids.patch`](file-ids.patch), on `fsevents-removal-order` at `93918f1`: `notify/src/fsevent.rs`, `Cargo.toml`,
     and the changelog
  2. [`debouncer.patch`](debouncer.patch), on notify-rs/notify#1153 at `5abd0e2`: `notify-debouncer-full`
- **They go together.** Without the second one, the first makes the debouncer worse: 6 of 400 random runs on a Mac
  had files left over, against 0. The debouncer also needs the rest of #1153.
- **It replaces** [`notify-fsevents-repeated-creations`](../notify-fsevents-repeated-creations), and does more. Don't
  apply both.

## What changes

| On macOS | Now | With the patch |
| --- | --- | --- |
| Rename `a` to `b` | `Any a`, `Any b`, in no way linked | `From a`, `To b`, with the same tracker |
| Rename `a` to `A` | Both paths look as if they exist | `From a`, `To A` |
| Save by renaming over a file | Another rename of the file, for the one it replaced | Only the real one |
| Edit a file that was just created or renamed | It's created or renamed again | Only the edit |

FSEvents gives the ID of the file with each notice, if asked for *extended data*. Notify compares that with
the ID of what is at the path now, and with what it last reported there, in one table (`ReportedFiles`) that forgets after
2 to 4 minutes. The table has no macOS code in it, so [`debouncer-check`](../../debouncer-check) runs the real one.

What the notices look like was checked with [`renames.py`](../../fsevents-flags/renames.py) on macOS 15 and 26,
on APFS, HFS+, and exFAT. The side that was left always came first, in 200 of 200 renames at once.

## Results

Random operations on a Mac in CI ([`notify-fuzz`](../../notify-fuzz)). Both columns include #1153:

| | Without | With both patches |
| --- | --- | --- |
| Repeated creations, no renames | 363 of 1,763 | 0 of 1,468 |
| With renames | 103 of 1,308 | 0 of 1,227 |
| With renames, and moves in and out | 112 of 1,144 | 0 of 1,016 |
| With renames, up to 3 ms apart | 214 of 1,049 | 0 of 822 |
| Runs of these where something was missing or left over | 0 of 1,100 | 0 of 1,100 |
| The same, debounced | 0 of 1,000 | 0 of 1,000 |

Every short sequence, in `debouncer-check --bin fsevents`, where the debounced events are wrong:

| | main | #1153 | #1153 and both patches |
| --- | --- | --- | --- |
| Up to 3 operations (29,355 cases) | 705 | 393 | 219 |
| Up to 4 operations | Not run | 20,647 | 12,827 |
| 3, if all files are from just before the watch | 5,523 | 957 | 873 |

The first two rows are with `--old`: what was there before the watch had been there for a while. On Linux and Windows
nothing changes (717 and 152 cases, before and after). Notify's 128 tests pass on macOS 15 and 26, with 17 new
ones, and the debouncer's 181, with 1 new one. Some tests that expected `Any` now expect `From` and `To`.

## To check in review

- **Paths that aren't UTF-8.** With file IDs, FSEvents leaves such a path out, and there's no other way to ask for IDs.
  Notify then asks for a rescan of all its watches, once per batch. Now it reports the path. APFS doesn't
  allow such names. HFS+ does, and probably some network disks. Félix agreed to this on 30 December.
- **Programs that only look for `RenameMode::Any`** on macOS don't see renames anymore. It's still what they
  get on exFAT, where the IDs in the notices don't match the disk.
- **A chain has several `From`.** After `a` → `b` → `c` at once: `From a`, `From b`, `To c`, all with one tracker.
- **`FsEventWatcher` looks at the disk** once for each creation, rename, and removal. I haven't measured what
  that costs with many files.
- **macOS 10.12** has no file IDs. The code expects plain paths there, which I couldn't test.
- **Files from just before the watch** can still be "created" by their first edit.

## What it doesn't fix

The wrong debounced cases that I looked at in what's left are all of one kind, and happen on Linux too (717 of 120,681
short cases with #1153): a file is replaced by a rename, and then its replacement is renamed as well. Nothing says that the first path is
gone. The shortest, with both `a` and `b` there: rename `a` to `b`, then `b` to `a`. The debouncer says that `a` was renamed
to `a`, and `b` seems to be still there.

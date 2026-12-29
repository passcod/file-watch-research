# Notify: notify-rs/notify#1153 breaks renames on macOS

- **Patches**, for `git am`, in this order:
  1. [`any-renames.patch`](any-renames.patch), the fix for the pull request
  2. [`young-renames-on-1153.patch`](young-renames-on-1153.patch), which is
     [`notify-debouncer-young-renames`](../notify-debouncer-young-renames) for the pull request
- **Base:** `debouncer-rename-new-directory` at `e84179f`
- **Files:** `notify-debouncer-full/src/lib.rs`, and a line in `testing.rs`

**The first should be in the pull request before it's merged**, as main gets this right.

## The problem

With the pull request, the queues find the first half of a rename by its kind, `RenameMode::From`.
FSEvents and kqueue report both halves as `RenameMode::Any`, and those are queued as they are. So the
half isn't found, and everything about the old path stays behind the rename. On a Mac in CI, `old` is
created, and renamed to `new` a second later:

| | Reported |
| --- | --- |
| #1153 | `Create old`, `Name(Both) old > new`, `Create old`, `Name(Any) old` |
| With both patches | `Create old`, `Name(Both) old > new`, `Data new` |

Linux and Windows aren't affected, which is why its tests and most fuzzing didn't show it. Ours did
fuzz it on macOS, but only looks at which paths exist, and these events are about one that's gone.

## The change

- A rename without a direction, of a path that's gone, is queued as `From`. It was already treated as
  one, but kept its kind.
- FSEvents tells everything that happened to a path at once, and always a rename before what was
  modified. What follows the rename is thus put before it, as it's not about a new file.

## To check in review

- **What's delivered changes a little on macOS and kqueue:** a file that is moved out of the watched
  directories is now `Name(From)` rather than `Name(Any)`.

All tests pass, with 2 new ones. The first fails without the change, and passes on main.

## Review

Both are in the pull request, from `96275a19`, as `359f1479` and `96275a19`. The patches here are as
they were handed over.

**The second one can't wait.** `debouncer-check`'s `fsevents`, of 29,355 cases as seen in CI, wrong
only after the debouncer:

| Version | Wrong | Wrong here, right on main |
| --- | --- | --- |
| main | 5,612 | |
| #1153 at `e84179f3` | 325 | 23 |
| With the first patch | 5,304 | 2 |
| With both | 957 | 8 |

The bug hid the one of young files: the old path was created again, but then a rename said that it's
gone. So 325 looked better than it was. The 8 each have three renames in a row. Most of the others
are files which FSEvents still calls new when the watch starts, and which are changed and renamed
before anything is delivered: only `Create new` is.

Changed in review:

- There's no field for the last renamed path. The queue shows it: its last event is a `From`.
- What follows a rename only goes before it if nothing is at the path. If creations are masked, a
  change to a new file there was taken for one to the renamed file.
- `exists` followed symlinks, so the new path of a broken one would have been reported as `From`.

The same cases are wrong as with the patches.

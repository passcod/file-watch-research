# Notify: a new directory isn't watched on kqueue if the old one changed right before its rename

- **Patch:** [`lost-renames.patch`](lost-renames.patch), for `git am`
- **Base:** `kqueue-new-entries` at `10009b7`
- **Files:** `notify/src/kqueue.rs`, and the changelog

Found with [`interleave`](../../interleave). It's one of the two leftovers of
[`notify-kqueue-new-entries`](../notify-kqueue-new-entries).

## The problem

1. Something is created in `dir`, `dir` is renamed, and there's a new `dir`, all before Notify looks.
2. kqueue has one event for the old directory, with "write" and "rename". The `kqueue` crate returns only
   the first flag that's set, which is "write".
3. Notify keeps the watch of the old directory under the path `dir`. It takes the new one for known, and
   never watches it. **Nothing in it is reported from then on.**

## The change

When a path that a walk added changes, compare it with the open file of its watch. If the path leads elsewhere,
it's a rename, whatever the flag says. That costs an `fstat` and a `stat` for each event. If the directory
of the path is gone as well, something above was renamed, and nothing changes.

| Sequences of file operations that go wrong, on a fake kqueue | `main` | `kqueue-new-entries` | With the patch |
| --- | --- | --- | --- |
| Two operations (564): files missing | 85 | 0 | 0 |
| Two operations: events that mislead | 224 | 71 | 0 |
| Three, starting with one directory (591): files missing | Not run | 12 | 0 |
| Three: files left over | Not run | 10 | 10 |

## To check in review

- **What's left over** takes three changes within about 100 µs: a path is reported as renamed away, something new
  is there when the program looks, and it's gone before Notify looks. Then only the directory above is said
  to have changed. Notify can't know that the program saw it.
- **The crate could return all flags**, which would be better. This works without that.
- **Only Linux with a fake and macOS's kqueue have run this.** It would be good to run
  `a_rename_right_after_a_change_is_noticed` on the BSDs.

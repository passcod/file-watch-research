# Notify: files are created again and again on macOS

- **Patch:** [`repeated-creations.patch`](repeated-creations.patch), for `git am`
- **Base:** notify main at `69fda31`
- **Files:** `notify/src/fsevent.rs`, and the changelog

It's F4 of [pathwatch's complaints](../../pathwatch-claims), and C9 of [the draft](../../contract): Félix
decided that what's known to exist shouldn't be created again.

## The problem

Write to a file twice, a second apart, and Notify reports `Create` twice. FSEvents says "created" with every
notice for a file until it clears its notes, usually within 30 seconds. It's a summary, and doesn't mean
that there's a new file: see [`fsevents-flags`](../../fsevents-flags).

## The change

Notify remembers the paths that it reported as created, for 2 to 4 minutes, and takes the flag out when it
comes again. It forgets a path when it's removed or renamed, and everything after a rescan notice. If somebody
asks for creations but not renames, a renamed path counts as new.

| On a Mac, `notify-fuzz` | main | With the patch |
| --- | --- | --- |
| Repeated creations, no renames | 129 of 877 | 24 of 1,489 |
| With renames | 31 of 646 | 3 of 1,219 |
| With renames, up to 3 ms apart | 107 of 524 | 7 of 833 |
| Runs where something was missing or left over | 0 of 400 | 0 of 1,100 |

[`debouncer-check`](../../debouncer-check) finds nothing new wrong in 29,355 short cases. It found a mistake
in my first version, which lost the creation of a file that replaced a removed one.

The 115 tests of `notify` pass on a Mac, with 7 new ones, and those of the debouncer.

## To check in review

- **What's left.** If something new is already there when the removal is handled, the old file's `Create` still
  comes once more, right before its `Remove`. That's on purpose: a hard link can bring the same file back, and
  then that's the only notice.
- **Files from just before the watch** are still "created" by their first edit. Notify never heard of them.
- **Adding or removing a watch forgets everything**, as that begins a new stream. So a few can be repeated then.
- **Memory:** a path for each file created in the last 2 to 4 minutes, until the next event after that.
- **It doesn't help the debouncer.** Its trouble on macOS is with the rename flag, which is repeated the same way.

If [`notify-doc-gaps`](../notify-doc-gaps) went in first, this makes its section "FSEvents: repeated creations"
untrue, apart from files from just before the watch.

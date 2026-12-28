# Notify on macOS: a removal is reported after the creation that followed it

- **Pick up:** yes, it's finished on this side.
- **Patch:** [`removal.patch`](removal.patch), for `git apply`
- **Base:** notify-rs/notify main at `8b60b15`. It doesn't depend on #1152 or #1153.
- **Files:** `notify/src/fsevent.rs`, `notify/CHANGELOG.md`

## Picked up

The branch `fsevents-removal-order` in notify-rs/notify has this patch on main, unchanged. No pull
request is open yet.

## The bug

macOS, in a recursive watch, without a debouncer. `a` and `other` are hard links to the same file:

```sh
rm a; ln other a
```

Notify reports `Create(a)`, then `Remove(a)`, but `a` is there. It happens with 300 ms between the
two as well. `relink` in `notify-fuzz` shows it, in CI on macOS runners, December 2026.

## The cause

FSEvents merges changes into one notification with several flags, and repeats earlier flags in
later ones. Flags have no order, and `translate_flags_with` always puts the removal last.

What FSEvents does isn't documented in detail. From what we saw, it merges by file *and* path. So
replacing `a` by a new file is fine, as that's another file, but when the same file comes back to
the same path, both changes have the same flags. Apple's documentation doesn't promise that it's
only for the same file. If older or future versions merge by path alone, any quick replacement
would have this problem: see the table in [`debouncer-check`](../../debouncer-check).

## The fix

If a notification has a removal along with a creation or rename, `split_earlier_removal` looks at
whether the path exists. If it does, the removal can't have been last, so it's reported first. The
number of events and their kinds stay the same.

The check costs one `lstat`, only for those notifications. The path may change again just after,
but then there is another notification.

## Testing

- 3 new tests. One does the above with real files. They only run on macOS, and I had no Mac, so
  they were built and run in CI: see `fsevents-removal-macos-latest` on the `results` branch.
- In a model of FSEvents (`fsevents` in `debouncer-check`), over every sequence of up to 3
  operations, this makes the wrong results go from 1,420 to 0 of 28,449 if it merges by path.

## Left to do

- Renames: a file which is renamed away and back has two renames merged into one. A rename doesn't
  say in which direction it was, so a consumer has to look at the disk anyway.

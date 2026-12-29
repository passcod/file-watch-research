# Notify: a file watched in another case is never reported on Windows

- **Patch:** [`file-case.patch`](file-case.patch), for `git am`
- **Base:** notify main at `69fda31`
- **Files:** `notify/src/windows.rs`, two of its test files, and the changelog

It's W7 of [pathwatch's complaints](../../pathwatch-claims).

## The problem

To watch a file, Notify watches its directory, and compares the name in each notification with the one
that it was given. Windows ignores case, so `watch("src/FILE")` works for `src/file`, but the names are
never equal, and nothing is reported. Watching a directory in another case works.

## The change

When a file is watched, `FindFirstFileW` gives the name that its directory has for it. If it's another
one, notifications for that are matched too. This should also make short names such as `PROGRA~1` work,
but that isn't tested. Events still have the path as it was asked for.

## To check in review

- **If the file is removed, and made again in another case**, the name that was found is the old one, and
  it isn't matched. Comparing without case instead would find it, but needs another feature of
  `windows-sys`, and is wrong in directories that are case sensitive.
- **If two spellings of one file are watched**, only one gets the events, as before.

The Windows tests pass in CI, with 1 new one.

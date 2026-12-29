# Notify: a watched path that comes back is reported as removed on macOS

**Decided against** on 30 December 2026: following a path is for the layer above Notify, see
[the contract](../../contract#decided). It's kept for reference.

- **Patch:** [`root-returns.patch`](root-returns.patch), for `git am`
- **Base:** notify main at `69fda31`
- **Files:** `notify/src/fsevent.rs`, and the changelog

It's F2 of [pathwatch's complaints](../../pathwatch-claims).

## The problem

Watch `top/a/b`, rename `top/a` to `top/x`, and rename it back. FSEvents says "root changed" both times,
without telling how. Notify takes that for a removal, as it should the first time, but so the last thing
that's reported is that `top/a/b` is gone. The same happens if a watched path is removed and made again.

## The change

If the notice has no hint, and something is at the path, it's reported as created. That takes one
`lstat` for each such notice, and they're rare.

## To check in review

- **The kind.** It could also be `Modify(Name(To))`, but the same notice comes for a new directory.
- **What's in it isn't reported.** A program has to read a directory that appears anyway, see
  [the contract](../../contract).
- **A return that follows at once isn't noticed**, as FSEvents then sends nothing. The test waits a second.

The FSEvents tests pass on a Mac in CI, with 1 new one.

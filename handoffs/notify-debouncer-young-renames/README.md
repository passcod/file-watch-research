# Notify: the debouncer loses the old name of a young file on macOS

- **Patch:** [`young-renames.patch`](young-renames.patch), for `git am`
- **Base:** notify main at `69fda31`. For notify-rs/notify#1153, there's another version in
  [`notify-1153-macos-renames`](../notify-1153-macos-renames).
- **Files:** `notify-debouncer-full/src/lib.rs`, and its changelog

It's F5 and D3 of [pathwatch's complaints](../../pathwatch-claims).

## The problem

For a while after a file is created, FSEvents marks each of its changes as a creation as well. If it's
renamed then, that looks like: the old path was created, and renamed. The debouncer merges that into
the creation of the new path, as the old one was never heard of. But if its first creation was already
delivered, nothing says that it's gone. The same goes for directories, and for files that are only a
little older than the watch.

On a Mac in CI, `old` is created, and renamed to `new` a second later:

| | Reported |
| --- | --- |
| main | `Create old`, `Create new` |
| With this | `Create old`, `Name(Both) old > new`, `Name(Any) new` |

## The change

The creation of a path is skipped if the path is in the cache of file IDs, and isn't there anymore.

## To check in review

- **It needs the cache**, so it does nothing with `NoCache`. That's the default on Linux only, which
  doesn't have the problem.
- **A file that's created and gone at once** can be in the cache because its directory was read. Its
  creation is then skipped too, and what follows says that it's gone. That's allowed, and rare.

All tests pass, with 1 new one, which fails without the change.

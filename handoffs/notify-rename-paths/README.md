# Notify: changes in a directory that was just renamed get the old path

- **Patch:** [`rename-paths.patch`](rename-paths.patch), for `git apply`
- **Base:** notify-rs/notify#1152 at `9b81c385`. It changes the same function, so it needs that
  pull request first.
- **Files:** `notify/src/inotify.rs`, `notify/CHANGELOG.md`

## Picked up

The branch `inotify-rename-paths` in notify-rs/notify has this patch on top of #1152, and replaces
the patch file here. No pull request is open yet. It adds a commit with a test for each of three
cases which work in #1152, but not with the patch alone:

- A relative link which was renamed itself kept the watch of its old target. `to.join("")` ends in
  a slash, so the check for links followed the link.
- A dangling link in a directory wasn't followed when moving the directory gave it a target. A
  directory which gets another parent is now walked again too.
- A link to a directory which moved out of the watched tree kept its watch, if another directory
  then took the old path.

`real`, 20,000 runs each, 16,000 of them with `--outside`: the patch alone had 13 with something
missing and 28 with something left over, and the branch 19 and 32. That difference can be chance.
FreeBSD is still untested, and so is the branch together with #1153.

## The bug

Linux, in a recursive watch, without a debouncer:

```sh
mv old new && touch new/file
```

This reports `Create(old/file)`, which never existed, in about 97 of 100 runs. In most of the
others the file isn't reported at all. If the file comes 1 ms later, it's right.

No existing issue describes this. The nearest is notify-rs/notify#555, which is about renaming the
watched root itself, and isn't fixed by this.

## The cause

`handle_inotify` reads every event that is waiting before it changes any watch. On a rename, it
only queues the old path for removal, and the new one for a walk. Until then, the directory's
descriptor still leads to the old path. Then the watch is removed and added again, and what
happened in between is lost.

## The fix

An inotify watch follows the directory, so it doesn't need to be replaced. When both halves of a
rename have been read, `move_watches` changes the paths of the watches at and below the directory
at once. `move_walks` and `rebase_all` do the same for the work that is still queued.

The previous behaviour (remove, then walk) stays when:

- the source and the destination belong to different user watches
- there is a user watch at or below either path
- a descriptor has several paths
- there is a symbolic link below the directory, as a relative one may now lead elsewhere
- the directory is new and hasn't been walked (`unwalked_rename`, from #1152)
- the watch at the source, or above either path, is about to be removed

## Read this part most carefully: `has_older_events`

A walk happens after the events of a batch are read, so an event in the next batch can be older
than the watch at its path. Take `mkdir a; mv a b; mkdir a`: if the walk comes after all three, the
watch at `a` is of the *second* directory when the rename of the first is read. An early version of
this patch moved that watch, which left `b` unwatched in about 1 of 1,000 fuzz runs.

So, for events which may be older than the last walk:

- the watch is only moved if the new path leads to the watched directory, which
  `is_watched_directory` checks by adding the same watch again and comparing descriptors
- the directory is walked again too, as before, because the walk may have missed something in it

## Testing

- 8 new unit tests. All but the one for links fail without the part that they cover.
- All of Notify's tests pass on Linux with stable Rust. Not tried: FreeBSD, which uses the same
  file, and Rust 1.91.
- `notify-fuzz`, 15,000 runs of `real` with renames, 5,000 of them with `--outside`:

| | #1152 | With this patch |
| --- | --- | --- |
| `after_rename`: file has the new path | 0 of 100 | 100 of 100 |
| Something missing | 13 | 7 |
| Something left over | 55 | 11 |
| A directory left unwatched | 0 | 0 |

## Left to do

- Look at the runs that are still wrong. They seem to be renames that are older than a walk, where
  the previous behaviour applies.
- Try it on FreeBSD. notify-rs/notify's CI does that.
- Consider the cost of `is_watched_directory`: one system call for each such rename.

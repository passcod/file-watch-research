# Notify: wait until earlier changes are reported

- **Patch:** [`sync.patch`](sync.patch), for `git am`
- **Base:** notify-rs/notify#1152 at `9b81c38`. Without that, inotify never reports the files that a
  new folder already has when it's found.
- **Files:** a new method on `Watcher` in `notify/src/lib.rs`, and a small part in each backend

**To discuss with the maintainers first**, as it adds to the API.

## What it does

    fn sync(&self) -> Result<()>;

When it returns, the event handler has been called for every change made before the call. The default
implementation returns an error, like that of `watched_paths`, so other watchers keep compiling.

It's for whoever needs the events in order with something else, or needs to know that a change was
*not* reported. That includes tests, which now wait for a while and hope.

| Backend | How | After `sync`, changes reported in time |
| --- | --- | --- |
| inotify | Handles what the kernel has queued, and walks new folders | 1,200 of 1,200 |
| `ReadDirectoryChangesW` | Runs the completion routines that are queued | 1,200 of 1,200 |
| kqueue | Handles what the kernel has queued | 400 of 400 single changes |
| Polling | Scans, as `poll_blocking` does | 240 of 240 |
| FSEvents | Returns an error, see below | |

Those are from CI, half of them on a busy machine, except that kqueue was only checked on an idle one.
[`sync-check`](../../sync-check) is what checks it. It takes 10 to 350 µs, and about 40 ms with 8
busy threads on Windows, waiting for a turn.

It waits for the event handler, so calling it in the handler would block forever. `watch` has the
same problem. The documentation says so, but nothing prevents it.

## FSEvents

- **`FSEventStreamFlushSync` doesn't do this.** After it, 16 of 1,200 changes had been reported. The
  rest came about 12 ms later, as they do without it. It also delayed events by up to a second at
  times.
- **A marker does.** If the same stream also has a private temporary folder, a file written there is
  reported after every earlier change: 1,200 of 1,200, in about 12 ms, which is how long FSEvents
  takes to report anything. Nothing is written to the folders that are watched.

The marker isn't in the patch. It means that Notify writes files, and adding the folder restarts the
stream, which needs `&mut self` or doing it from the start. It was only tried with both folders on
one volume.

## Try it on something real

[`watchman-on-notify`](../../watchman-on-notify) uses marker files, as Watchman does, and a trick for
events that overtake those. With `sync` instead of both, the tests that depend on watching had 0
failures in 918, no file was late in 1,500 rounds on a busy machine, and a write followed by a query
took 0.13 ms rather than 0.24 ms.

## Found on the way, for kqueue

**What's already in a new folder is never reported**, in 88 to 100 of 100 rounds. It's what #1152
fixes for inotify: `add_walk_entry` watches those files, and tells no one. `sync` doesn't change
that. Bursts of 300 files also lost some every time, but that may just be macOS's limit of 256 open
files, as kqueue needs one for each.

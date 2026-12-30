# Notify: which paths a rescan event is about

Ready to review. [`rescan-paths.patch`](rescan-paths.patch) is for `git apply` on `main` at `69fda31`.

A `Rescan` event can already have paths: FSEvents sends the directory below which it lost something. But that's not
documented, the full debouncer loses it, and Windows doesn't say which watch it's about, though it knows.

- **Documentation:** with paths, only these and everything below them can be affected. Without, it's everything that is watched.
- **Full debouncer, a bug on macOS today:** of several rescan events that wait together, only the last one was kept, with its paths. The other
  directories were lost without a notice. Now they are merged. If one has no paths, neither has the result.
- **Windows:** each watch has a buffer of its own, so the event now has the path of the watch that lost something. A program that watches
  several directories only has to read that one again.

inotify has one queue for all watches, so its event stays without paths. Programs that treat every such event as
"everything" are still right.

At least two published programs work around the debouncer:
[hallouminate-daemon](https://crates.io/crates/hallouminate-daemon) (`src/watch/native.rs`) turns rescan events with paths into something else that it doesn't merge, and
[basemind](https://crates.io/crates/basemind) (`RescanTap` in `src/watcher.rs`) records the paths before the debouncer gets them.

## Good to know

- FSEvents can name a directory *above* a watched one. The documentation says so. A program has to look for its paths in both directions.
- The mini debouncer's `DebouncedEventBatch::Rescan` has no paths, and its documentation says that it's about everything. That's left alone, as adding
  a field would break programs.
- If the merged events have different `user_data`, the result has none, and also loses the hint in `info` about who dropped them.
- [`notify-windows-journal`](../notify-windows-journal) builds on this.

Tests: two new cases for the debouncer. The results on all systems are in the
[`outside-backends`](../../.github/workflows/outside-backends.yml) workflow.

# Watchexec: files in new directories, and changes during startup, are missed

- **Patch:** [`walk-changed-files.patch`](walk-changed-files.patch), for `git am`. It's also the
  branch `walk-reports-changed-files` in watchexec/watchexec.
- **Base:** Watchexec's main at `d886db4a`. Best done after
  [watchexec-event-bursts](../watchexec-event-bursts), which changes the same function.
- **Files:** `sources/fs.rs`, `sources/fs/recursor.rs`, and `tests/fs_worker_real.rs` in
  `crates/lib`

## Submitted

watchexec/watchexec#1254 replaces the patch file here. It was rewritten on top of the burst fix, and
differs from the prototype:

- Reports join the worker's backlog. They wait when the queue is full, and merge with native events,
  so new files aren't reported twice.
- A changed file is reported as created, written, or changed in its metadata. The prototype reported
  all of them as created, which `--fs-events` and `--no-meta` then got wrong.
- Everything in a new directory is reported, whenever the walk began. The prototype could miss it if
  the watched paths changed before the directory was walked.

Still missed: files deleted during startup, changes before the walk begins when `--postpone` is used,
and changes during startup to a file which is itself a watched path. macOS isn't covered.

Also found, and not traced: after quick random renames and deletions, some directories stay
unwatched. That was in 11 of 120 runs on main, and 8 with all three pull requests.

## The bug

On Linux, Watchexec watches each directory by itself, so it doesn't get the fix of
notify-rs/notify#1152, which is for recursive watches.

| Case | Missed on main | With the prototype |
| --- | --- | --- |
| Create a directory, and a file in it at once | 199 of 200 | 0 of 200 |
| `watchexec -e rs`, then create `src/m/mod.rs` and its directory: the command never runs | 22 of 30 | 0 of 30 |
| Change a file during startup, 1,000 directories | 20 of 60 | 0 of 60 |
| Change a file during startup, 10,000 directories | 47 of 60 | 0 of 60 |

## The approach

When a walk finds a file which changed since the walk began, it reports it as an ordinary event.
`--on-busy-update` decides what happens then, with no special case for startup. Félix agreed to
that.

The start time comes from the coarse clock which Linux uses for files. Startup took about 10%
longer.

## Left to do

- New files are reported twice, because a creation event also checks the file. #1152 has a way to
  avoid that.
- After the burst fix, reports must also wait when the queue is full. `report_changed_path` ignores
  that for now.
- Tests for changes during startup, and for directories which are moved in.
- macOS isn't covered, and Windows is untested. It uses creation and modification times there.
- Files deleted during startup are still missed.
- A file written a few milliseconds before launch can count as changed.

# Watchexec: a queued run is only told about the last changes

- **Patch:** [`queued-events.patch`](queued-events.patch), also the branch
  `queued-runs-get-every-event` in watchexec/watchexec
- **Base:** watchexec main at `38d0b56`
- **Files:** `crates/cli/src/config.rs`, `crates/cli/tests/queue.rs`

## Submitted

watchexec/watchexec#1257, which has a second commit. A run counted as queued until after it had
started, so a change right then was ignored. In 1,500 runs of `runs` in the queue mode, no run was
told about 4 files with the patch alone, and 0 with both. That race is in main too.

## The bug

With `--on-busy-update=queue --emit-events-to=file` (or another way to emit events), change `one`,
`two`, and `three` a while apart during a run. The next run is only told about `three`, and no run is
told about the others.

## The cause

Each action sets the job's spawn hook, which has that action's events. The queued run starts once,
with the hook of the last action.

## The fix

In queue mode, actions add their events to a list, and whichever run starts next takes all of it.
If the list is empty, it's told about the last action's events, as before.

## Testing

- A new test, which fails without the fix with `{"three"}`. The other CLI tests pass, on Linux.
- `runs` in [`watchexec-fuzz`](../../watchexec-fuzz): files that no run was told about go from 195 to
  0 in 160 runs, and are 0 in 300 more.

## To decide

- Should `restart` and `do-nothing` do this too? See
  [the findings](../../watchexec-fuzz/README.md#runs-arent-told-about-every-change).
- The list has no limit, so a very long run with many changes keeps all of their events in memory.
- It changes the same file as `refused-paths`, but other parts of it.

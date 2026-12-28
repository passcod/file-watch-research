# Watchexec: events are dropped in large bursts

- **Patch:** [`event-bursts.patch`](event-bursts.patch), for `git am`. It's also the branch
  `keep-events-in-bursts` in watchexec/watchexec.
- **Base:** Watchexec's main at `d886db4a`
- **Files:** `sources/fs.rs`, `config.rs`, `CHANGELOG.md`, and `tests/fs_worker_real.rs` in
  `crates/lib`

## The bug

The filesystem worker has two queues of 4,096 events. When either is full, events are dropped, with
only a debug message. After creating 3,000 `.txt` files and then one `.rs` file,
`watchexec -e rs` ran in 2 of 10 tries.

## The fix

- What doesn't fit in the first queue goes to an `Overflow`, which keeps the latest event of each
  kind for each path. Its size is limited by how many paths change, not by how often they do.
- When the second queue is full, the worker waits for room.

Sending a "something was lost" event instead would be simpler. But it would pass any filter, so a
command which writes many files could start itself again forever.

## Testing

- 2 new tests. The one on a real disk fails without the fix.
- The command above ran in 10 of 10 tries.
- Library tests pass on Linux. Not tried on macOS or Windows.

## Left to do

- Check the order of events around the overflow: `dispatch_callback_event` and the place in
  `run_worker` which takes from it.

# Watchexec: events are dropped in large bursts

- **Patch:** [`event-bursts.patch`](event-bursts.patch), for `git am`. It's also the branch
  `keep-events-in-bursts` in watchexec/watchexec.
- **Base:** Watchexec's main at `d886db4a`
- **Files:** `sources/fs.rs`, `config.rs`, `CHANGELOG.md`, and `tests/fs_worker_real.rs` in
  `crates/lib`

## Submitted

The branch `keep-events-in-bursts` in watchexec/watchexec has this patch and a fix on top, and
replaces the patch file here. It's watchexec/watchexec#1253. Don't use the patch alone: after a burst
of more than about 150,000 files, it kept a core busy and never ran the command.

- Merging events in Notify's callback made it slow enough for the kernel's queue to overflow. The
  callback now only sends events to an unbounded channel, and the worker merges them. There is no
  separate overflow any more, so its order isn't a question either.
- The rescan which follows such an overflow compared each change with every path in the queue. That
  was already so on main, which rarely got there. watchexec/watchexec#1252 fixes it, and two other
  slow lookups for each changed path.
- Bursts of 3,000 to 400,000 files: the command ran in 36 of 36 tries, and in 34 of 36 on main.
- The cost is memory and time in very large bursts: 347 MB and 3 seconds for 400,000 files.
- Still not tried on macOS or Windows.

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

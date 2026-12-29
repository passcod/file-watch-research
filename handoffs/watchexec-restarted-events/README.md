# Watchexec: a restarted run isn't told what the stopped one was

- **Patch:** [`restarted-events.patch`](restarted-events.patch), for `git am`. It's also the branch
  `restarted-runs-get-every-event` in watchexec/watchexec.
- **Base:** watchexec main at `a39aee3`. It replaces the list that was added in #1257.
- **Files:** `crates/cli/src/config.rs`, `crates/cli/tests/queue.rs`

## The problem

With `--restart --emit-events-to=file` (or another way to emit events), change `a`, and then `b`
while the command is still busy with `a`. That run is stopped, and the next is only told about `b`.
Nothing deals with `a`.

## The change

- `UntoldEvents` keeps what the last run was told. If that run is stopped for a restart, the next is
  told about those events first, and then about the new ones.
- Once a run ends by itself, its events are done with, even if it failed.
- Restarting with `r` in interactive mode does this too.
- `do-nothing` and `signal` stay as they were. `do-nothing` ignores changes on purpose, as they may
  be the command's own outputs.
- It doesn't keep any events if they aren't emitted, which is the default.

## Read this part most carefully: `restarts`

A second restart can be asked for while the first is still waiting for the command to stop. The run
between them starts and is stopped without another decision. So this counts the restarts, and hands
the events on when the next run starts, not when the restart is decided. A first version did the
latter, and missed 33 files in 300 fuzz runs.

## Testing

- 4 unit tests and one with the real program. All of the CLI's tests pass on Linux.
- `runs` in [`watchexec-fuzz`](../../watchexec-fuzz), in `restart` mode:

| | Before | With this patch |
| --- | --- | --- |
| Files no run was told about, seeds 1000 to 1299 | 586 | 0 |
| Files that only stopped runs were told about, same seeds | 222 | 0 |
| Either, seeds 5000 to 5299 | Not run | 0 |

- Not tried: Windows, where restarting takes another path, and interactive mode.

## To consider: servers

A server never ends by itself, so with `--restart` and emitted events, each start is told about every
file that changed since Watchexec started, instead of only the last ones. Identical events are only
kept once, so this doesn't grow for ever, but it's a visible change for anyone who uses the events
with a server. With the deprecated `environment` mode, thousands of files could make a variable too
long for Linux. If that's not wanted, this could need an option.

## Review

It's watchexec/watchexec#1266, rebased onto main at `82adf12`. The patch here is as it was handed over.

- The count of restarts matches the supervisor: they are decided in the job's own queue, and each
  starts one run. If the command ends first, the next run is only told something twice.
- **`environment` is left as it was with `--restart`**, as a server would be told about more files at
  each start, until they don't fit and it can't start. The rest is documented in the option's help.
- `r` in interactive mode was tried in a terminal on Linux, and works. Windows is still not tried.
- `runs` in `restart` mode, seeds 1000 to 1699: 0 and 0. In `queue` mode, seeds 5000 to 5299: 0 and 0.

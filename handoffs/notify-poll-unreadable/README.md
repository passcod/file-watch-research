# Notify: polling says that files were removed when it can't read a directory

- **Patches**, for `git am`, on `main` at `69fda31`:
  1. [`1-unreadable.patch`](1-unreadable.patch): the bug
  2. [`2-other-kind.patch`](2-other-kind.patch): a separate, smaller change, which can be left out

## The bug

`PollWatcher` scans everything, and takes what the scan didn't reach as removed. But a scan also doesn't reach what
can't be read: because of permissions, or because the network is down. Then it reports an error, and also a removal
of every file below. Polling is what people use on network disks, so that's where it happens.

Tried with an NFS share of 200 files, in CI (`poll-lab outage`, each version on its own machine):

| Scan | main | With the patch |
| --- | --- | --- |
| While the connection is cut | 200 errors, **200 removals** | 200 errors |
| When it's back | 191 creations, 9 errors | 10 errors |

A program that mirrors or builds from these files would delete everything, and then start over.

**The fix:** a path that failed with anything but "not found" or "not a directory" is kept, with everything below it. The
next scan that can read it reports what really changed. A link that leads to itself still counts as gone.

## The second patch

A file that was replaced by a directory between two scans is reported as `Modify`. With this it's `Remove` and `Create`, and
for a directory that became a file, also a `Remove` for all that was in it. It changes what the existing test
`removal_uses_last_observed_type` expects: that one wanted no event for a program that only asks for removals.

## Checked

- Notify's tests for polling pass on Linux, macOS, and Windows, with 3 new ones. As the root user, the main new one
  can't make anything unreadable, and does nothing.
- The new test for the bug fails without the patch.

## Not in here

- A scan during an outage takes long, as each file waits for its own timeout: almost 5 minutes for these 200. Threads would
  help, see [`poll-lab`](../../poll-lab).
- Polling still misses changes of permissions, and a file that's replaced by one with the same size and time. The change
  time (`ctime`) would show both, but would also report more, such as new hard links. Somebody has to decide that.

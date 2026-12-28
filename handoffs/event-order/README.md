# Watchexec: events come out of order

- **Pick up:** yes for the crate's patch. Not yet for Watchexec's, unless the crate doesn't take it.

Two patches for the same problem. **Only one is needed**, and the first is the better one:

1. [`async-priority-channel.patch`](async-priority-channel.patch) fixes the crate that Watchexec
   uses. Offer this first.
2. [`watchexec.patch`](watchexec.patch) replaces the crate in Watchexec. It's for if the first isn't
   taken up, and is a breaking change to the library.

| | Crate | Watchexec |
| --- | --- | --- |
| Applies to, with `git am` | [rmcgibbo/async-priority-channel](https://github.com/rmcgibbo/async-priority-channel) at `69ae01a`, same source as 0.2.0 | main at `38d0b56` |
| Changes for users | None | Another import, and `bounded` takes a `usize` |
| Also needed | A release, then a new minimum version in Watchexec's `crates/lib/Cargo.toml` | A new major version of `watchexec` |

## The bug

Events wait in an `async-priority-channel` between their sources and the action worker. It's a
binary heap that only compares priorities, so messages of the same priority, like all filesystem
events, may be received in any order.

Create 10 files, removing each at once, under `watchexec --only-emit-events
--emit-events-to=json-stdio`. For some, the removal is reported before the creation. In 5 rounds of
this, it was between 0 and 18 of 50 files.

It doesn't change when commands run. It does matter to a program that follows the events, and to
users of the library.

## Patch 1: the crate

Each message gets a number, from a counter that is under the same lock as the heap. The numbers are
compared after the priority. The documentation now promises the order.

- Memory: 8 more bytes for each message that is waiting.
- It has had no commits since January 2024, so it may take a while, or not happen.
- There are two new tests, which fail without the change. The other tests pass.

## Patch 2: Watchexec

A new public module, `watchexec::priority_channel`, has the parts of the crate's interface that
Watchexec uses, under the same names. Its messages are in one queue per priority, so they're in order
without numbers. Waiting uses Tokio's `Notify`.

It can't avoid being a breaking change, as the crate's types are in `RuntimeError`, `CriticalError`,
`action::worker`, and the workers in `sources`. For most users of those, this is enough:

```diff
-use async_priority_channel as priority;
+use watchexec::priority_channel as priority;
```

It removes three dependencies: the crate, `event-listener`, and `concurrent-queue`.

- 7 new tests, including one with 4 senders and 3 receivers on several threads. All of the
  workspace's tests pass on Linux.
- It also applies after `refused-paths` or `queued-runs-get-every-event`. It conflicts with
  `keep-events-in-bursts`, in `Cargo.lock`, the changelog, and the tests in `sources/fs.rs`.
- Read `send` and `recv` most carefully: they start listening before they try, so that they can't
  miss a wake-up.

## Testing both

With [`gather`](../../watchexec-fuzz), 100,000 runs, and with the real program, 3 times 50 files:

| | Runs out of order | Files where the removal isn't last |
| --- | --- | --- |
| Now | 18,748 | 5 |
| Patch 1 | 0 | 0 |
| Patch 2 | 0 | 0 |

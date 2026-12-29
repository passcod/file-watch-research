# Watchexec: get changes from Watchman

**Decided against, on 29 December 2026.** It reacts more slowly than Watchexec's own watching (23 ms
against 2.6 ms), doesn't report renames, and needs a separate server. Its reports are more accurate
than those of Notify's main branch, but fixing Notify is the better way to get that. The rest is kept
for reference.

A prototype, to decide whether this is worth having.

- **Patch:** [`watchman.patch`](watchman.patch), for `git am`. It's also the branch
  `watchman-backend` in watchexec/watchexec.
- **Base:** watchexec main at `a39aee3`
- **Files:** a new `crates/lib/src/sources/fs/watchman.rs`, and small changes to make it an option

## What it does

`watchexec --watchman` uses a Watchman server instead of Notify, and starts one if needed. It's
behind the new Cargo feature `watchman`, which is off by default, in the library and the CLI.

If the connection is lost, it connects again and asks what changed since the last time. If the server
doesn't know, as it was restarted, that's a rescan. This was tried by shutting down the server.

## Is it worth it?

See [`watchman-check`](../../watchman-check) for the measurements.

For:

- Starting is much faster in large trees: 0.1 s instead of 2.3 s for 20,000 folders, once the server
  is watching. Without a server, 0.5 s.
- Several programs share the same watches. On Linux those are limited, and are Watchexec's most
  common problem in large trees.
- It got every fuzz run right, where Notify's current version doesn't.

Against:

- Changes are noticed about 20 ms later.
- No renames, no access events, and a creation may be reported as a change, or the other way round.
- It watches ignored folders too, unless Watchman is configured not to, in `.watchmanconfig`.
  Watchexec on its own is about as fast when it can ignore most of a tree.
- `watch-project` may watch a parent folder, like the whole repository.
- The client crate brings 8 more dependencies, with an old `tokio-util`, and prints to stderr when
  the server goes away.

## Left to do, if so

- Tests: there are none, as they need a server.
- Only tried on Linux. The client supports macOS and Windows too.
- Symbolic links aren't followed, and `--follow-symlinks` is ignored without a warning.
- `--initial-events`, `--watch-file`, and unwatching weren't tried.
- Could `.watchmanconfig` be suggested when a large folder is ignored?

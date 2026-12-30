# Which parts of Watchexec could be used without it?

A look at Watchexec at `be6862c`, for parts that only need Notify. Two of them were tried as crates of their own.

## What people write again

Of 3,460 published crates that depend on Notify (30 December 2026), 3,222 use it in their source. These were found by searching for words, so the
numbers are rough. The script is [`demand.py`](demand.py).

| In the same file as the watcher | Crates | |
| --- | --- | --- |
| Its own debouncing or batching | 1,553 | 48% |
| A fixed list of directories to leave out, such as `node_modules` | 602 | 19% |
| Restarting a process | 534 | 17% |
| One of Notify's debouncers | 423 | 13% |
| Walking the tree, and watching each directory by itself | 347 | 11% |
| Handling rescan events | 283 | 9% |
| Comparing contents, to leave out changes that aren't | 211 | 7% |
| Rules from `.gitignore` | 149 | 5% |

And what of Watchexec's is already used by others, by recent downloads: `process-wrap` 22.5 million, `command-group` (the one before) 1.7 million, `clearscreen`
1.3 million, `watchexec` itself 0.4 million, and `ignore-files` 0.14 million. The parts that need nothing else from Watchexec did best.

## The parts

| Part | Lines, without tests | Where it could be | Why |
| --- | --- | --- | --- |
| Walking and watching without ignored directories (`recursor.rs`) | 2,900 | **In Notify, as a hook** | From outside, there's always a gap when a directory is new or renamed. Notify's own walk has none, with `notify-watch-before-telling`. The hook is [about 140 lines](../handoffs/notify-directory-filter) with its documentation |
| Which files are ignored (`ignore-files`, `filterer/ignore`) | 1,300 | **On top of Notify:** [`notify-ignore`](https://github.com/watchexec/notify-external/tree/main/crates/ignore) | Now it needs Tokio, and a search before watching. It's simpler if rules are read on the way |
| Queue and throttle (`Backlog`, `throttle_collect`) | 300 | **On top of Notify:** [`notify-batch`](https://github.com/watchexec/notify-external/tree/main/crates/batch) | Useful for anything that runs something. Watchexec's also takes signals and keys, so it can't be replaced as it is |
| Watching a path that doesn't exist yet (guards in `recursor.rs`) | Part of the 2,900 | On top of Notify | Not tried. [`extended-notify`](https://crates.io/crates/extended-notify) has this too |
| What changed while the first walk ran (`change_since`) | 100 | On top of Notify, or in it | Not tried |
| Comparing contents | None in the library, only for filter programs | On top of Notify | Not tried. 7% write this themselves |
| Events from elsewhere | None yet | [`notify-relay`](https://github.com/watchexec/notify-external/tree/main/crates/relay) | |
| `supervisor`, `signals`, keyboard, `project-origins`, `bosion` | 5,500 | Stay as they are | Nothing to do with Notify. `supervisor` and `signals` are crates already |
| Actions, jobs, `Filterer`, `Event` with tags, and the CLI | 9,000 | Watchexec | That's what Watchexec is: files, signals, and keys together, and what to do about them |

## What it would mean for Watchexec

It would get smaller by most of `sources/fs`. That needs Notify to have the hook, and the fix for new
directories. Until then `recursor.rs` is still needed: it does more than the hook, such as changing the filter while it runs, trying again after
permissions change, and paths that don't exist yet.

So the order would be: the open fixes in Notify, then the hook, then `notify-ignore` and `notify-batch` as crates, and only then Watchexec on top of them.

# Notify: leave out directories below a recursive watch

**Taken.** Pushed as `directory-filter`, on `main`. It goes further than the patch here, so where they differ, the branch is right:

- **It works with every backend.** kqueue doesn't open what is left out: with 500 directories and 4,500 files, of which 450 and 4,050 are left out,
  FreeBSD uses 514 file descriptors instead of 5,014. FSEvents and Windows still watch everything, but Notify drops the events.
- The creation, removal and renaming of a directory that's left out are reported everywhere, also with polling, and also when inotify finds it in a new directory.
- Unwatching a directory that's left out, or changing it to a non-recursive watch, no longer hands it to the recursive watch above.
- Polling only uses the filter for recursive watches.
- A link that's left out is no longer reported as a loop.
- `Config` keeps `UnwindSafe` and `RefUnwindSafe`. Losing them would be a breaking change.

**Other branches:** it merges with notify-rs/notify#1153 and `fsevents-removal-order` as it is. It conflicts with two others, and needs more than fixing the conflicts:

- [`on-inotify-rename-paths.patch`](on-inotify-rename-paths.patch) is the filter for `inotify-rename-paths`, which contains notify-rs/notify#1152. With a filter, watches
  aren't moved when a directory is renamed, as the filter can give another answer for the new path. Tested on Linux.
- [`on-kqueue-new-entries.patch`](on-kqueue-new-entries.patch) is the filter for `kqueue-new-entries`. The check for replaced entries has to know that a directory that's left
  out isn't entered. Tested on FreeBSD and NetBSD.

The rest is as it was handed over, before the changes above.

Félix decided to submit this even though others have open pull requests, as those have stopped. [`directory-filter.patch`](directory-filter.patch) is for `git apply` on `main` at
`69fda31`.

`Config::with_directory_filter` takes a function that says which directories a recursive watch goes into. inotify and polling don't watch or read
the others. In a project with 5,000 directories of its own and 45,000 in `node_modules`:

| | Watches | Start |
| --- | --- | --- |
| Now | 50,953 | 408 ms |
| Without `node_modules`, with the rules from [`notify-ignore`](https://github.com/watchexec/notify-external/tree/main/crates/ignore) | 5,052 | 46 ms |

Each watch also holds about 1.3 KB in the kernel (see [`notify-fanotify`](../notify-fanotify)).

## What others did

| | Where the filter is | Size | State |
| --- | --- | --- | --- |
| [#632](https://github.com/notify-rs/notify/pull/632), hugwijst | Each watch, a function | 170 lines | Open since August 2024. A maintainer wanted to merge it in November 2024, and asked for the conflict to be fixed and a changelog entry. There was no answer |
| [#717](https://github.com/notify-rs/notify/pull/717), boenrobot | Goes on from #632, and adds Windows and kqueue | 250 lines | Open since October 2025, with conflicts. In January 2026 a maintainer asked for tests, and to start with the systems that the author can test. There was no answer |
| [#950](https://github.com/notify-rs/notify/pull/950), daandemeyer | Each watch, a function, in all backends and the debouncer | 3,550 lines | Closed by its author |
| [#1042](https://github.com/notify-rs/notify/pull/1042), rlch | Each watch, a list of paths, for FSEvents and inotify | 530 lines | Open since October 2026, with conflicts. Nobody has answered it |
| This | The whole watcher, a function, for inotify and polling | 140 lines without the test | |

- **One filter for the watcher** avoids the hard question in #950: what if two watches overlap, and only one leaves something out?
- **A function** can follow `.gitignore`. A list of paths, as in #1042, can't, but FSEvents can only take a list, of up to 8.
- FSEvents and Windows always watch everything. There the filter does nothing, and events have to be dropped later, as `notify-ignore` does it.

It's asked for in [#204](https://github.com/notify-rs/notify/issues/204), [#291](https://github.com/notify-rs/notify/issues/291), and
[#598](https://github.com/notify-rs/notify/issues/598), and [#175](https://github.com/notify-rs/notify/issues/175) from rust-analyzer needs it too.

## For the pull request

- **#717 has the maintainers' conditions:** it needs tests, and may start with some systems and add others later. This has tests for both backends that it covers.
- **Say why the filter is for the whole watcher.** #632 and #717 add `watch_filtered`, with a filter for each watch, and no maintainer objected to that. If they prefer it,
  the changes in the backends stay useful, but overlapping watches need an answer.
- #717 filters what the walk returns, not where it goes: `node_modules` itself isn't watched, but the walk still goes in, and what is below is watched unless the filter
  also says no to each of those paths. Here, nothing below is looked at.
- Mention #632, #717, and #1042, and what is different here. #1042 is only two months old, and its author has done nothing wrong: no maintainer has answered. It also covers
  FSEvents, which this doesn't.
- The changelog entry is in the patch, as it was asked for in #632.

## What was checked

- Tests for inotify and polling are in the patch, and all of Notify's tests pass on Linux. CI ran an earlier version on macOS and Windows: only a test and a comment are new since.
- With inotify and polling, and absolute and relative roots: files in a directory that's left out, renaming it to a name that's accepted, and the other way round. All did what
  they should.
- The filter always gets absolute paths, also if the root is relative.
- It applies after each of `notify-watch-before-telling`, `notify-watch-memory`, and `notify-poll-unreadable`, and the tests pass. It needs none of them.

inotify still reports when a directory that's left out is created, renamed, or removed. Polling doesn't, as it never looks at it. This is documented.

## Not done

kqueue. Changing the filter: a program can watch the same path again, which adds what was left out before, but what is left out now stays watched.

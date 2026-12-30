# Notify: leave out directories below a recursive watch

**Ready to review.** Félix decided to submit this even though others have open pull requests, as those have stopped. [`directory-filter.patch`](directory-filter.patch) is for `git apply` on `main` at
`69fda31`.

`Config::with_directory_filter` takes a function that says which directories a recursive watch goes into. inotify and polling don't watch or read
the others. In a project with 5,000 directories of its own and 45,000 in `node_modules`:

| | Watches | Start |
| --- | --- | --- |
| Now | 50,953 | 408 ms |
| Without `node_modules`, with the rules from [`notify-ignore`](../../notify-ignore) | 5,052 | 46 ms |

Each watch also holds about 1.3 KB in the kernel (see [`notify-fanotify`](../notify-fanotify)).

## What others did

| | Where the filter is | Size | State |
| --- | --- | --- | --- |
| [#632](https://github.com/notify-rs/notify/pull/632), hugwijst | Each watch, a function | 170 lines | Open since August 2024. A maintainer wanted to merge it in November 2024, and asked for the conflict to be fixed and a changelog entry. There was no answer |
| [#950](https://github.com/notify-rs/notify/pull/950), daandemeyer | Each watch, a function, in all backends and the debouncer | 3,550 lines | Closed by its author |
| [#1042](https://github.com/notify-rs/notify/pull/1042), rlch | Each watch, a list of paths, for FSEvents and inotify | 530 lines | Open since October 2026, with conflicts. Nobody has answered it |
| This | The whole watcher, a function, for inotify and polling | 140 lines without the test | |

- **One filter for the watcher** avoids the hard question in #950: what if two watches overlap, and only one leaves something out?
- **A function** can follow `.gitignore`. A list of paths, as in #1042, can't, but FSEvents can only take a list, of up to 8.
- FSEvents and Windows always watch everything. There the filter does nothing, and events have to be dropped later, as `notify-ignore` does it.

It's asked for in [#204](https://github.com/notify-rs/notify/issues/204), [#291](https://github.com/notify-rs/notify/issues/291), and
[#598](https://github.com/notify-rs/notify/issues/598), and [#175](https://github.com/notify-rs/notify/issues/175) from rust-analyzer needs it too.

## For the pull request

- Mention #632 and #1042, and what is different here. #1042 is only two months old, and its author has done nothing wrong: no maintainer has answered. It also covers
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

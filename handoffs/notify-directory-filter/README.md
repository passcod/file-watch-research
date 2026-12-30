# Notify: leave out directories below a recursive watch

**Not to pick up yet: others have open pull requests for this**, so it should be talked about first. [`directory-filter.patch`](directory-filter.patch) is for `git apply` on `main` at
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
| [#632](https://github.com/notify-rs/notify/pull/632), hugwijst | Each watch, a function | 170 lines | Open since August 2024. A maintainer wanted to merge it in November 2024, but it has conflicts |
| [#950](https://github.com/notify-rs/notify/pull/950), daandemeyer | Each watch, a function, in all backends and the debouncer | 3,550 lines | Closed by its author |
| [#1042](https://github.com/notify-rs/notify/pull/1042), rlch | Each watch, a list of paths, for FSEvents and inotify | 530 lines | Open, with conflicts |
| This | The whole watcher, a function, for inotify and polling | 140 lines without the test | |

- **One filter for the watcher** avoids the hard question in #950: what if two watches overlap, and only one leaves something out?
- **A function** can follow `.gitignore`. A list of paths, as in #1042, can't, but FSEvents can only take a list, of up to 8.
- FSEvents and Windows always watch everything. There the filter does nothing, and events have to be dropped later, as `notify-ignore` does it.

It's asked for in [#204](https://github.com/notify-rs/notify/issues/204), [#291](https://github.com/notify-rs/notify/issues/291), and
[#598](https://github.com/notify-rs/notify/issues/598), and [#175](https://github.com/notify-rs/notify/issues/175) from rust-analyzer needs it too.

## Not done

kqueue. Changing the filter: a program can watch the same path again, which adds what was left out before, but what is left out now stays watched.

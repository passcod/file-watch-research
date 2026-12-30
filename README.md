# File watching research

Experiments on file watching, mainly for [Notify](https://github.com/notify-rs/notify) and
[Watchexec](https://github.com/watchexec/watchexec). Nothing here is a finished product, and
findings are leads until someone has checked them.

- [`notify-fuzz`](notify-fuzz): fuzzes Notify's watchers and full debouncer.
- [`debouncer-check`](debouncer-check): checks the full debouncer on every short sequence of
  operations, and has a model of macOS's FSEvents.
- [`interleave`](interleave): runs a real backend, and tries every place for changes between its system calls.
- [`watchexec-fuzz`](watchexec-fuzz): fuzzes how Watchexec gathers events, and which runs they lead to.
- [`watchman-check`](watchman-check): tries a real Watchman server, and compares it with Watchexec's own watching.
- [`watchman-on-notify`](watchman-on-notify): a Watchman server on top of Notify, to run Watchman's own tests on Notify.
- [`sync-check`](sync-check): checks a proposed call which waits until Notify has reported every
  earlier change.
- [`fsevents-flags`](fsevents-flags): what macOS's FSEvents says, without Notify in between.
- [`contract`](contract): a draft of what Notify could promise, and where that holds today.
- [`pathwatch-claims`](pathwatch-claims): acts out another watcher's complaints about Notify, and sorts them.
- [`watch-cost`](watch-cost): time and memory of a watcher, with the kernel's memory.
- [`fanotify-choice`](fanotify-choice): where fanotify works, on kernels from 5.15 to 7.0.
- [`windows-gap`](windows-gap): makes Windows lose events, and checks what Notify says then.
- [`notify-relay`](notify-relay): a Notify backend in a crate of its own, with a watcher in another process or on another machine.
- [`notify-fanotify`](notify-fanotify): Notify backends in a crate of their own, for fanotify with and without root.
- [`notify-ignore`](notify-ignore) and [`notify-batch`](notify-batch): parts of Watchexec, redesigned to go on top of Notify.
- [`watchexec-split`](watchexec-split): which parts of Watchexec could be used without it.
- [`handoffs`](handoffs): patches which are ready to be picked up, with their context.

Written with AI assistance: see [`handoffs`](handoffs) for which agent does what.

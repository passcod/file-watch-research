# Notify: what backends from other crates need

Ready to review. [`outside-backends.patch`](outside-backends.patch) is for `git apply` on `main` at `69fda31`, with or without
[`notify-rescan-paths`](../notify-rescan-paths) before it (then with `--3way`, as both change the same list of imports).

`Watcher` is a public trait, so other crates can have backends already. Two of them were written against Notify 9.0.1 as it's
published, to see what's missing: [`notify-relay`](https://github.com/watchexec/notify-external/tree/main/crates/relay) and [`notify-fanotify`](https://github.com/watchexec/notify-external/tree/main/crates/fanotify). It's little:

- **`WatcherKind::External(name)`**, as there is no kind they could return. `notify-relay` says `NullWatcher` now, and `notify-fanotify`
  says `Inotify`. The enum is `non_exhaustive`, so adding one breaks nothing.
- **`new_debouncer_with`** in both debouncers. They make the watcher themselves, with `Watcher::new`, which only gets a `Config`. A
  backend that needs an address or a command can't be used with them. The new function takes a closure that makes the watcher.
  `new_debouncer_opt` uses it too, and works as before.
  [basemind](https://crates.io/crates/basemind) hands its state over in a thread-local variable because of this.

## Has anyone done this before?

I looked through the source of 3,460 of the 3,673 crates on crates.io that depend on Notify, on 30 December 2026. The other 213 are over 3 MB and
weren't downloaded, nor was anything that's only on GitHub.

- **No published backend** for others to use.
- **Backends inside of programs:** FSEvents in [workmux](https://crates.io/crates/workmux) (taken from Notify) and
  [statsai-daemon](https://crates.io/crates/statsai-daemon), kqueue in [pixtuoid-core](https://crates.io/crates/pixtuoid-core), and polling in
  [zng-ext-fs-watcher](https://crates.io/crates/zng-ext-fs-watcher).
- **Wrappers** that filter or repair what `RecommendedWatcher` says, such as in birta, wsb-daemon, wiki-reader-core, hallouminate-daemon, and basemind.
- **Many fake watchers** for tests.

What Notify's maintainers have said:

- [#117](https://github.com/notify-rs/notify/issues/117) (2017) planned backends as crates, and [#203](https://github.com/notify-rs/notify/issues/203) (2019) notes that the trait
  allows them.
- [#497](https://github.com/notify-rs/notify/issues/497), fanotify: 0xpr03 suggested a crate for it, and later could imagine a feature flag. Amir Goldstein, who
  wrote the support for filesystem marks in the kernel, wrote there in July 2025 that he plans a system service to which users subscribe.
- [#628](https://github.com/notify-rs/notify/issues/628), eBPF: dfaust could imagine "additional `notify-bpf-*` crates".

## Not included

- **A way to test a backend.** #117 had a standard suite for that. [`notify-fuzz`](../../notify-fuzz) and the
  [contract](../../contract) could become one.
- `Error::set_user_data_opt`, `RecursiveMode::is_recursive`, and the path helpers are private. Each is a line or two to write again.

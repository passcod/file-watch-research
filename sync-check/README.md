# sync-check

Checks a proposed `Watcher::sync` for Notify: makes a change, calls it, and looks at whether the
change has been reported, without waiting. The patch and the results are in
[`handoffs/notify-sync`](../handoffs/notify-sync), and it needs that patch to build.

    cargo run --release --config 'patch."https://github.com/notify-rs/notify".notify.path="…"' -- [ROUNDS] [BUSY THREADS]

It also tries a marker file in another folder of the same watcher. CI runs it on Linux, macOS (with
FSEvents and kqueue), and Windows, and saves the output to the `results` branch.

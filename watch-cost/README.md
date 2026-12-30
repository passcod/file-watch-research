# What watching costs

Time, memory of the process, and memory of the kernel, which is most of it. Needs root, and a machine where nothing else runs.

```sh
./run.sh main ~/notify                # any checkout, or with `fanotify` for the prototypes in handoffs/notify-fanotify
/tmp/watch-cost-main inotify DIRECTORY SCRATCH
```

`DIRECTORY` is made on the first run, with 50,000 directories. `SCRATCH` is on the same filesystem, but isn't watched. The
results are in [`notify-fanotify`](../handoffs/notify-fanotify).

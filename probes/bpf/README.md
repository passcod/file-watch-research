# eBPF for watching

A small watcher in 110 lines of eBPF, `watch.bpf.c`, to see whether Notify should have a backend like that. It attaches to the two functions
in the kernel that inotify and fanotify get their events from, `fsnotify` and `__fsnotify_parent`. For each event it goes up from the file to see whether it's below the
watched directory, puts the path together, and sends it.

## Results

CI's own machine, with Linux 7.0. A program makes and removes 20,000 files, next to the same with `watch-cost`:

| | The program, in the watched directory | The program, elsewhere on the disk | The watcher, for what is elsewhere |
| --- | --- | --- | --- |
| Nothing watches | 900 ms | 902 ms | |
| inotify | 1,161 ms | 903 ms | 0 ms |
| fanotify, whole filesystem | 1,242 ms | 1,107 ms | 170 ms |
| eBPF | 1,651 ms | 961 ms | About 0 ms |

It wasn't made faster for the first column: it wakes the watcher for each event, and also sends when files are closed, which the others didn't.

- **What's good:** the path is the one at the time of the event, so nothing has to be repaired after renames, and no directory has to be
  known. What happens elsewhere stays in the kernel. Events aren't merged.
- **Kernels:** it worked on 6.6 and 7.0. On 5.15 and 6.1 it couldn't be attached (error 524, not supported), with Ubuntu's mainline builds. 6.12 didn't finish.
- **It depends on the inside of the kernel.** Neither function is an interface, and their arguments have changed before. Since about 6.9 the kernel skips them if nobody
  watches anything on the filesystem, so this also needs one inotify watch that does nothing.
- **It needs root**, or `CAP_BPF` and `CAP_PERFMON`. The sandbox that this was written in doesn't allow it, and containers usually don't either.
- **The kernel's checks are picky:** the same program had to be written in three ways until it was accepted.

Not tried: btrfs subvolumes, overlayfs, whether it ever misses something, and paths that are deeper than 32 directories, which it leaves out.

## So

Not for Notify itself. As a crate of its own it could make sense for a daemon with root on a disk where a lot happens elsewhere, which is the weak spot of
[fanotify](../../handoffs/notify-fanotify). For everything else fanotify is the better choice, as it's an interface, and it was exact in every timing that was tried.

There's work in Linux to let eBPF filter fanotify's events by directory. That would be the best of both, but it
[wasn't merged](https://lwn.net/Articles/1018493/) as of the last news found, from 2025.

`run.sh` needs root, clang, and libbpf.

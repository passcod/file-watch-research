# poll-lab

What Notify's `PollWatcher` costs and gets wrong, and what others have found out about scanning.

```sh
cargo run --release -- cost /tmp/tree     # 5,000 directories with 20 files each
cargo run --release -- wrong /tmp/wrong   # not as root
cargo run --release -- check /tmp/check   # is skipping directories right?
sudo ./net.sh target/release/poll-lab ../probes/relay.py   # on NFS and SMB
python3 locality.py REPOSITORY...
```

## What it gets wrong

| | Reported |
| --- | --- |
| **A directory can't be read for a moment** | An error, and then **every file in it as removed**. Confirmed by cutting the network to an NFS share |
| A file is replaced by a directory | `Modify`, not `Remove` and `Create` |
| Another file is renamed over `a`, with the same size and time | Nothing about `a` |
| Written with the same size, and the time put back | Nothing |
| Permissions change | Nothing |
| A directory is removed and made again | Nothing |

The last five need the inode, the kind, and the change time (`ctime`) in the comparison. All come with the metadata that's already
read. The first is the serious one, as polling is for network disks, where such moments are normal.

A write right after a scan was never missed, in 2,000 tries on ext4 and APFS. Linux 6.13 made times finer for this
reason ([multigrain timestamps](https://docs.kernel.org/filesystems/multigrain-ts.html)). Older kernels weren't tried.

## What it costs

One scan of 100,000 files in 5,000 directories, when nothing changed:

| | Linux | macOS |
| --- | --- | --- |
| Notify | 316 ms | 738 ms |
| Read each directory, but look files up relative to it | 238 ms | 423 ms |
| Don't read the names again if the directory's times are the same | 167 ms | 268 ms |
| The same, with 4 threads | 53 ms | 107 ms |
| Only the 2% of directories that changed last | 6 ms | 9 ms |

Skipping was never wrong in 3,000 scans with random changes in between (`check`), on ext4 and APFS.

### On a network

10,000 files in 500 directories, 1 ms away in each direction, when the client's cache is of no use (`actimeo=0`):

| | NFS | SMB |
| --- | --- | --- |
| Notify | 20.8 s | 91.2 s |
| One thread, files relative to their directory | 20.8 s | 50.9 s |
| 4 threads | 5.3 s | 25.6 s |
| 16 threads | **1.3 s** | **7.1 s** |

Here it's all waiting, so threads are what helps. Skipping the names of unchanged directories saves nothing.

**Don't skip them on NFS yet, either.** There, 14% of the scans in `check` differed from a scan from scratch. I haven't found out
whether names were missing or only times differed. SMB wasn't checked, as the run reached its time limit.

## What the papers say

- [SmartScan](https://www.pdl.cmu.edu/PDL-FTP/Storage/CMU-PDL-10-112.pdf) (Carnegie Mellon, 2010) is about exactly this. In a week,
  less than 1% of files changed on both servers it studied, and mostly near those that changed before. It scans recently changed directories often, and everything only now
  and then. It was 5 times as fast as a full scan with 10 threads. It fails for changes like backups, which make new files in
  new places, so the full scan has to stay.
- [Cho and Garcia-Molina](https://doi.org/10.1145/958942.958945) (2003) work out how often to look at each web page, given how often it changes. A page that changes too
  often to keep up with is best looked at less. That doesn't fit here, as it accepts missing changes.
- [Bisson and others](https://www.researchgate.net/publication/262402660_Designing_a_fast_file_system_crawler_with_incremental_differencing) (NetApp, 2012) compare one crawl with the next, on several threads. I only read the summary.
- [vNFS](https://www.usenix.org/system/files/conference/fast17/fast17-chen.pdf) (Stony Brook, 2017) shows that on a network, the waiting between requests costs most. So ask for many things at once.
- [Git](https://git-scm.com/docs/racy-git) has the rule for times that are too coarse: don't trust one that's as new as the last look.
- Among tools, TypeScript has `dynamicPriorityPolling`, which looks at files that seldom change less often. The Go language server slows its polling down when nothing happens.

## Does "changed lately" predict the next change?

From the history of some repositories: how many changed files were in the directories that changed most recently?

| | 2% of directories | 5% | 10% |
| --- | --- | --- | --- |
| Cargo | 85% | 91% | 94% |
| Astro | 59% | 76% | 84% |
| Django | 49% | 70% | 85% |
| Watchexec, only 72 directories | 19% | 49% | 63% |
| Tokio, only 119 directories | 12% | 27% | 42% |

Commits are only a stand-in for saves. Somebody who edits the same file all day makes this look worse than it is.

## What to do with it

1. Keep what's known when a directory can't be read. That's [a patch](../handoffs/notify-poll-unreadable) now.
2. Compare the inode, the kind, and `ctime`.
3. Use threads: a few on a local disk, more on a network. Skip the names of unchanged directories on local disks only.
4. Perhaps: look at recently changed directories more often than the rest, as an option.

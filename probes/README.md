# probes

One cheap experiment for each direction that had none, to see which deserve more. CI runs them on Linux, macOS, and
Windows, and saves the output to the `results` branch.

## fanotify (17): `fan.c`, `linux.py`, `unprivileged.py`, `split.py`, `queue.py`

| | Whole filesystem | One directory at a time |
| --- | --- | --- |
| Needs | Root, or a filesystem mounted in one's own user namespace (tried with tmpfs) | Nothing, from Linux 5.13 |
| Files made at once in new directories | 500 of 500 reported | The same gap as inotify, before the new directory is watched |
| Works on | ext4, XFS, btrfs, tmpfs | ext4, btrfs, and overlayfs, with [a prototype](../handoffs/notify-fanotify). tmpfs and btrfs subvolumes accept it |
| Doesn't work on | btrfs subvolumes, overlayfs with its default options | |
| To begin, with 50,000 directories | 1 ms, against 297 and 743 ms for inotify | About 1.5 times as long as inotify for each |
| Memory in the kernel | One mark | 95 to 111 bytes for each directory, about as inotify |
| In exchange | Everything else on the filesystem is reported too: 18,230 events for one of interest | |

In both modes, a rename is one event with both names and the identity of what moved. With inotify it's two that have to be matched.
But changes to one file are merged: "made, written, and removed" is one event, and nothing says in which order.
Turning an identity into a path needs a privilege, so an ordinary user has to keep a table, as Notify does for inotify.

## Mounts that hide changes (18): `linux.py`

Is a change reported, if it's made through the mount, or on the other side of it?

| | Through the mount | From the other side | Type in `statfs` |
| --- | --- | --- | --- |
| Bind mount | Yes | Yes | The one of the real filesystem |
| FUSE | Yes | **No** | `0x65735546` |
| NFS | Yes | **No** | `0x6969` |
| SMB | Yes | **No** | `0xfe534d42` |
| overlayfs, a change in its lower directory | Yes | **No** | `0x794c7630` |

Nothing says so: watching works, and stays quiet. But the type gives each of them away. 9p was set up wrongly here,
and virtiofs, which Docker Desktop uses, wasn't tried.

## The Windows change journal (20): `usn.py`

An ordinary user can read it with `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`, though Microsoft's pages say that all operations on it need
an administrator. There's a catch: the records have no names, only file IDs. All 152 files that were left had a record,
and could be looked up by ID, 202 lookups in 13 ms. The 50 that were removed couldn't, so one has to know their IDs
from before. On this machine, the journal went back 32 MB.
For what was lost while watching, the ID of the directory is enough: see
[`notify-windows-journal`](../handoffs/notify-windows-journal).

## Watching from a token (8): `history.py`

FSEvents was asked later what had happened while nobody watched. In 40 random runs, following the answer always
gave the real tree. After 20,000 new files it reported all of them, in 118 ms. The token was minutes old at most, with no restart in between.

| System | Is there an answer? |
| --- | --- |
| macOS | Yes |
| Windows, NTFS | Yes, if the program also kept a list of file IDs |
| Linux | No. Scan again |

## Hearing from the other side (30): `relay.py`

Félix's idea: something on the machine with the real disk watches it, and passes the events on, perhaps through a file on
the shared disk itself. Tried with a Linux server and client on one machine, and changes made directly on the server. Both
with their usual mount options.

| | NFS 4.2 | SMB 3.1.1, with Samba |
| --- | --- | --- |
| The server appends to one file, the client opens it for each look, every 20 ms | **100 of 100 lines, 11 ms** (median) | 1 of 100, within 8 seconds |
| The same, with the file kept open | 100 of 100, 1.8 s | 0 of 100 |
| Ask the server through `CIFS_IOC_NOTIFY_INFO` | Not possible | In the directory itself: 100 of 100 changes 50 ms apart, but 37 of 100 at once. Below it: nothing |

- **NFS** checks with the server when a file is opened, so this works by design.
- **SMB** probably reads its own cache, as Samba doesn't know of writes that go around it. `cache=none` or another way to
  pass messages wasn't tried.
- **SMB's own notifications** wait for one change at a time, and what happens between two calls is lost. There are
  [patches for that](https://ratatoskr.run/linux-cifs/2026/07/17197421/t). A Windows server may well report subdirectories.
- **NFS may get its own**: [patches from 2026](https://ratatoskr.run/linux-nfs/2026/06/17139034/t) let a Linux server tell clients about files that are created,
  removed, and renamed. How programs would hear of that wasn't looked into.

Others do this for Docker: [docker-windows-volume-watcher](https://github.com/merofeev/docker-windows-volume-watcher) sets each file's permissions to what they
are, inside the container, which makes an event there. [Mutagen](https://docs.ddev.com/en/stable/users/install/performance/) copies the files instead.
[FSMonitor](https://par.nsf.gov/servlets/purl/10167828) (Virginia Tech and Argonne) is a paper about one interface for the events of local and
distributed file systems.

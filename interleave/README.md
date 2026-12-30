# interleave

Runs a real backend of Notify, and tries **every place for file operations between its system calls**. Then
it checks what the program was told against [the contract](../contract).

A fuzzer finds a race if it's lucky. This has no luck in it: it replaces libc's `inotify_add_watch`, `opendir`,
`statx`, `read`, and `epoll_wait` for its own process. When Notify's thread calls one, the operations that are
due happen first, on that same thread. So the same choices always give the same run, and it can go through all of
them, one after the other. The disk, the kernel, and Notify are the real ones.

```sh
export TMPDIR=/dev/shm
sudo sysctl -w fs.inotify.max_user_instances=8192
./run.sh main ~/notify            # builds $TMPDIR/interleave-main with that checkout
$TMPDIR/interleave-main --ops 2   # 564 sequences, 2 seconds
$TMPDIR/interleave-main --ops 3 --start 1
./run.sh kq ~/notify kqueue       # the kqueue backend, on a fake kqueue
./run.sh fan ~/notify fanotify    # the prototype in handoffs/notify-fanotify
sudo sysctl -w fs.fanotify.max_user_groups=100000   # needed for that one
```

| Option | |
| --- | --- |
| `--ops N` | Operations in each sequence. 3 takes minutes, and for kqueue up to an hour |
| `--start N` | Only one of the 6 trees to start with |
| `--fault overflow` | The kernel loses events, once, at each possible place |
| `--fault limit`, `--fault refused` | A watch can't be added, once, at each possible place |
| `--watches` | Another watch is added and removed in between, above, in, or next to the first |
| `--relist` | The program also lists a directory again when it's said to be modified |
| `--list TEXT` | Print each sequence that breaks something with `TEXT` in its name |
| `--trace` | Show Notify's log between the events |

## What it checks

- **C1 missing, left over, write not reported:** for a program that does what the contract asks, and looks at each
  path that an event names. "For a slow program" means that it only looks at the end.
- **kinds mislead:** wrong only for a program that believes what each event says. That's not a promise.
- **C6, C7, C9, order:** see the contract.
- **not watched any more**, and **later changes aren't reported:** the tree is right, but Notify has lost sight of a
  part of it. It looks at the kernel's list of watches, and then writes a file into each directory.
- **still watches what left:** a watch that is only wasted.

## Results

For Linux, see [`notify-watch-before-telling`](../handoffs/notify-watch-before-telling), and [`notify-fanotify`](../handoffs/notify-fanotify)
for the fanotify prototype. For kqueue, main
misses files in 85 of 564 sequences with two operations, and the branch `kqueue-new-entries` in none, also not with
three. The `results` branch has the full output.

Not fixed:

- **kqueue, with watches that overlap:** while Notify adds a watch, it takes on what it finds. If something is
  created during that very call, and a recursive watch covers it as well, that one never reports it. If it's a new
  directory that is watched not recursively, and then unwatched, the recursive watch doesn't cover its contents
  any more. That's against C3, in 98 of 5,478 sequences on the fake, and in none on inotify. It's rare: on a real Mac,
  something made right *before* the call was reported 60 of 60 times ([`overlap`](overlap)).
- **kqueue, a ghost:** a path is reported as renamed away, something new is there when the program looks, and it's
  gone before Notify looks. Then only the directory above is said to have changed. It takes three changes within
  about 100 µs, and Notify can't know what the program saw.
- **kqueue, with version 1.2.0 of the crate:** it returns one of several merged changes, so a rename right after
  another change is lost, and a new directory at that path is never watched. 1.2.1 returns all. Notify asks for
  1.2.0 or later, and could ask for 1.2.1.
- **inotify, at the limit of watches:** the error names the first directory only, and others that weren't watched
  for the same reason aren't mentioned.
- **inotify:** if a file with a watch of its own is replaced by a rename, its removal is reported after that. A
  program that looks isn't misled.

## What it can't do

- **Windows and FSEvents** can't run here. There's not much to interleave: their watches cover a whole tree, and
  Notify only translates what it gets. [`debouncer-check`](../debouncer-check) has models of both.
- **Polling** compares whole trees, so a later scan makes up for any earlier one. It wasn't tried.
- More than 3 operations, 2 names in each directory, 2 levels, links, or several threads that change things.
- The fake kqueue is my reading of the BSD manuals: flags are merged for each file until they're read, and
  then returned one by one, as version 1.2.1 of the crate does.

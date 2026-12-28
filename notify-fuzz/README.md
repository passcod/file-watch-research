# notify-fuzz

Checks Notify against this working contract:

> Events may be late or duplicated, but once things go quiet, following them gives the real tree,
> or there was a rescan notice.

Each tool does random operations in a temporary directory, and compares the disk with the tree of
a consumer which only follows the events.

What it has found so far is in [FINDINGS.md](FINDINGS.md).

## Tools

- `real` uses the platform's own watcher. It's a race by nature, so counts vary between runs.
- `synthetic` does real operations, but makes up the events, and sends them through the full
  debouncer. It can use the events of any platform on any other. It prints three counts: cases where
  the events were already wrong before the debouncer, cases where only the debouncer was, and cases
  where the tree is right but only the debouncer reported an entry before its directory. The
  contract allows the last one, but it's awkward for a consumer.
- `probe` prints what the platform reports for a few fixed operations.
- `replay` does the operations given to it, and prints what the debouncer reports. `cases.txt` has
  what [`debouncer-check`](../debouncer-check) found.
- `after_rename` counts how often a file gets the old path of a directory which was just renamed.

```sh
cargo run --release --bin real -- --no-renames --show 1
cargo run --release --bin real -- --debounce 50
cargo run --release --bin synthetic -- --platform windows --show 3
cargo run --release --bin synthetic -- --platform fsevents --merge --late 3 --show 3
cargo run --release --bin probe
```

`--show N` prints examples, which `synthetic` first reduces to as few operations as it can.
On Linux, set `TMPDIR=/dev/shm` to spare the disk.

`--outside` makes `real` and `synthetic` also move things out of the watched directory and into it.
Without it, a seed gives the same operations as before the option was added.

Awkward behaviour which `synthetic` can add:

| Option | Effect |
| --- | --- |
| `--late N` | deliver events in groups, about one operation in N |
| `--merge` | FSEvents: join a path's changes into one notification even across a removal, which is allowed but hasn't been seen |
| `--duplicate` | deliver some creations and modifications twice |
| `--overflow` | sometimes lose a whole group, and send a rescan notice |

## Testing a branch

Change `rev` in both lines of `Cargo.toml` to a commit, branch, or tag of Notify, or run the
workflow by hand with that as its input.

## Assumptions

`shape.rs` has the events which `synthetic` makes up. They come from Notify's source and platform
documentation. A finding which depends on them needs to be seen with `real` or `probe` too.

CI runs `probe` and `real` on Linux, macOS, and Windows, and saves the output to the `results`
branch.

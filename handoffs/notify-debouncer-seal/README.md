# Notify: a design change for the debouncer

- **Pick up:** not yet, it needs a discussion with the maintainers first.
- **Patch:** [`seal.patch`](seal.patch), for `git apply`. It's a prototype to show that the idea
  works. **Please discuss it with the maintainers before opening a pull request**: it overlaps with
  notify-rs/notify#1104, which is recent.
- **Base:** notify-rs/notify#1153 at `e84179f3`
- **Files:** `notify-debouncer-full/src/lib.rs`, and one line in `testing.rs`

## The problem

The debouncer files events by path. After `mv dist old`, what was queued for `dist/app` stays there,
as that was its path at the time. If something new then arrives at `dist`, its events get mixed up
with the old ones:

```sh
touch dist/app && mv dist old && mkdir dist && touch dist/app
```

The new `dist/app` is never reported. This happens on real Linux and Windows machines, on
main and with #1153, and on macOS on main. There are
more like it in [`cases.txt`](../../notify-fuzz/cases.txt).

## What didn't work

Two versions that moved the old events to the new path fixed some cases, and broke others. For
`mv a b/a; mv b a`, with `b` a directory, there is no order in which the merged renames are both
right.

## The idea

When something arrives at a path which was just renamed away, stop merging across that point. All
that is queued goes into a sealed batch, in its final order, which is delivered before anything
later. Following it gives the tree as it is at that moment, so what comes later only has to be right
by itself.

One exception keeps the usual ways of saving a file compact: what is about the file that is being
renamed into place isn't sealed. So `mv f f~; write tmp; mv tmp f` still gives `f` to `f~`, and
`Create(f)`.

## Results

[`debouncer-check`](../../debouncer-check), Linux events, every sequence of up to 4 operations
without renames over something, 4.2 million cases:

| | main | #1153 | With this |
| --- | --- | --- | --- |
| Wrong tree | 52,704 | 12,380 | 0 |
| Right, but an entry came before its directory | 41,360 | 27,920 | 0 |

Up to 3 operations, 103,000 cases:

| Wrong tree | main | #1153 | With this |
| --- | --- | --- | --- |
| Linux | 896 | 80 | 0 |
| Windows | 880 | 452 | 440 |
| macOS | 5,398 | 1,068 | 862 |

It merges slightly less: 2.62 events for each case instead of 2.57, from 5.47 (Linux, up to 3
operations).

## What is left

- **20 of the debouncer's 174 tests fail.** Those that were looked at expect events to be merged
  across a reused path, or to wait for a rename in their queue. Nobody has gone through all of them.
- If this is accepted, much of the code which makes events wait (`Vacated`, `Held`, `hold_waiting`)
  may no longer be needed. That would be the real gain, and hasn't been tried.
- Still wrong on Linux: 32 of 105,000 cases with 5 operations, and removing a directory after
  something was moved out of it, which needs three levels: write `a/a/f`, `mv a/a b`, `rm -r a`.
  Both look like they need a second reason to seal.
- What is left on Windows involves moving directories into others, which Windows doesn't report as a
  rename. What is left on macOS wasn't looked into much: it repeats earlier flags, so old creations
  and renames come again.
- Renames over something which exists are a separate problem: see "Open" in
  [FINDINGS.md](../../notify-fuzz/FINDINGS.md).

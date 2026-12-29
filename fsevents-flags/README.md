# fsevents-flags

What FSEvents itself says, without Notify in between. `flags.c` prints each notice with its flags and
the ID of the file, and the scripts act out cases. CI runs them on macOS 15 and 26, and saves the output to
the `results` branch. It only looks at what the public API gives.

```sh
cc -O1 flags.c -o flags -framework CoreServices
python3 flags.py ./flags  # 5 minutes, or 15 with --long
python3 clearing.py ./flags
python3 renames.py ./flags
```

## Why existing files are "created"

A notice isn't about one change. It has the flags of *everything* that happened to that file at that path
since the service last cleared its notes. So a file that was created 20 seconds ago is "created" with each
edit, and also with its removal.

- **The notes are cleared for all files at once**, usually after 30 seconds, or sooner if there is a
  lot to note. Once it took 60, on macOS 26. On
  macOS 15, files made in the 29 seconds before all stopped being "created" in the same second.
- **It's never about another file.** In 400 tries on each version, a file that was removed and made again had
  a new ID, and a notice for each of the two, the old one's first.
- **It includes what came before the watch.** A file that's edited just after a watch begins can be "created",
  if it was made shortly before. Notify can't tell that this isn't news. The file's own time of creation
  doesn't help: a copy that keeps its times has the old one.
- **The other flags do the same.** A file that was renamed is "renamed" again with each edit.

## Other things it showed

- **Both halves of a rename have the same file ID**, on macOS 15 and 26. If a file is replaced, the old one has a
  notice at that path too, with its own ID. So IDs can pair renames, and tell a rename from a flag that's only
  repeated: that's [a patch](../handoffs/notify-fsevents-file-ids) now.
- **The old path of a rename comes first**, in 200 of 200 renames at once (`renames.py`).
- **IDs only match the disk on APFS and HFS+.** On exFAT they can be negative, and still pair a rename.
- **A path that isn't UTF-8 is missing** when IDs are asked for. HFS+ allows such names, APFS doesn't.
- **`WatchRoot` is only needed for what happens above.** If the watched folder itself is removed, renamed, or
  replaced, there's an ordinary notice for it as well. If one above it is renamed or removed, then "root
  changed" is all there is, and without that option there's nothing.
- **The stream follows the path.** After a rename, nothing is reported from where the folder is now, and
  whatever appears at the old path is.
- **After a quiet minute, a notice can take 1.5 seconds**, even with `NoDefer`.

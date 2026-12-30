# ignore-fuzz

Compares how `.gitignore` files are read by Git, the [`ignore`](https://crates.io/crates/ignore) crate, [`gix-ignore`](https://crates.io/crates/gix-ignore), and
Watchexec's `ignore-files`. Git is asked with `git check-ignore`, for thousands of files at once.

```console
$ cargo run --release all            # every rule of up to three pieces
$ cargo run --release random         # longer ones, and several in a file
$ cargo run --release corpus 10 DIR  # every *.gitignore in a directory
$ cargo run --release tree           # projects with rules in several folders
```

The next arguments are how many examples to show for each cause, and how much to try. `GIT=/path/to/git` compares with another version.

## Results, on 30 December 2026

With Git's `master` of 24 December, and as many paths for each: 5.5 million, in 482,530 files of rules.

| | Files refused | Files that differ |
| --- | --- | --- |
| `ignore` 0.4.35 | 82,461 | 46,828 |
| `gix-ignore` 0.25 | 0 | 0 |

- **What `ignore` reads differently:** `{a,b}` (which Git doesn't have), a `[` that is never closed, a `\` at the end, `\]` between brackets, a slash after a `\`, and
  `***/`. For rules that people wrote it's rare: 2 of 1,953 files. One has braces, and one starts with a byte order mark, which `ignore` handles only if it reads the file itself.
- **Git changed as well.** Until October 2025, `a**/b` matched `ab` and `a/x/b`. Git 2.43 still does that, which is the only difference to `gix-ignore` there.
- **Rules in several folders** are fine now, in 2,000 projects. `ignore` up to 0.4.23 read the rules of a parent folder wrong, if its walk started below it. That's fixed since 0.4.25 at
  the latest. Only the walk had this, which `ignore-files` doesn't use.

## Other systems

Watchexec reads the files of all of them as if they were Git's. A first look, with a few files each:

| | Read as Git's | |
| --- | --- | --- |
| Mercurial | Mostly wrong | The default is regular expressions, so usually nothing is ignored: 0 instead of 8 files with `\.pyc$` and similar. With `syntax: glob` it's right, apart from braces |
| Bazaar | Nearly right | `./name`, `RE:`, and `!!` aren't understood |
| Darcs, Fossil | Not tried | Darcs has regular expressions as well. Fossil's globs match slashes with `*` |

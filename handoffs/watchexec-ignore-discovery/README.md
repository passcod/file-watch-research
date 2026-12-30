# Watchexec: find all ignore files

**Ready to review**: the branch `ignore-discovery-order` in `watchexec/watchexec`, on `main` at `be6862c`. Two commits, each with tests and a changelog entry.

`ignore-files` matched rules correctly, but didn't always find every ignore file:

1. **Directories that are ignored, and un-ignored by a nearer file.** With `build` in the root's `.gitignore` and `!build` in `sub/.gitignore`,
   `sub/build/.gitignore` was never found. While listing `sub`, its directories were checked before `sub/.gitignore` was loaded. They are checked again when
   they are visited, so the early check is gone.
2. **`.ignore` against `.gitignore`.** The search let `.gitignore` win, but in the result `.ignore` does. So with `build` in `.gitignore` and `!build` in
   `.ignore`, ignore files in `build` weren't found. The same goes for files given with `--ignore-file`. Git doesn't know `.ignore`, so the comparison below doesn't cover this.

| 5,000 random projects, 145,144 files | Files that differ from Git | Projects |
| --- | --- | --- |
| Before | 23 | 14 |
| After | 0 | 0 |

The comparison is [`compare.rs`](compare.rs). Finding the files in a project with 48,000 directories, most of them ignored, took 480 ms, and 527 ms before. The tests of `ignore-files`,
both filterers, the library, and the CLI pass on Linux.

`.git` and the like are still never entered, whatever the rules say. Now that also holds if the root's `.gitignore` un-ignores everything.

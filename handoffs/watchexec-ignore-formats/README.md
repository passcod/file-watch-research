# Watchexec: read the ignore files of Mercurial, Bazaar, Darcs, and Fossil

**Submitted** as watchexec/watchexec#1270. Where it differs from what is below, the pull request is right:

- `.hgignore` is also read in the root of repositories below the project origin, as the origin can be a folder above the repository.
- A rule has to be valid by itself. `)|(` was valid once it was put in a group, and ignored everything.
- `a**` and `a++` are left out. `*.o` without `syntax: glob` is `.**.o`, which Mercurial refuses, but the `regex` crate reads as `.*.o`.
- `?*?` is a regular expression now, as Git's patterns would match a single `é`.
- `a{100000}` no longer takes very long: more than 4,096 pieces aren't translated.

Watchexec reads all of these as if they were Git's. In a test with 82 real ignore files, it missed 42% of the files that Mercurial ignores, 15% for Bazaar, and 7% for Fossil. Now each rule is translated to patterns for
Git, and matched by `gix-ignore` like the rest. How that works, and how it was compared with the tools, is in [`ignore-formats`](../../ignore-formats). Nothing is from `feat/homegrown-ignore-parsers`.

## What to look at

- **The second commit is a change of behaviour:** `.hgignore` is only used in the root of the project, as Mercurial does it. It can be left out without the first.
- **Regular expressions** are the fallback for rules that Git's patterns can't say, such as `^core\.[0-9]+$`: 7 of 1,647 real ones. `?` in Bazaar's and Fossil's files, and rules with
  characters that aren't ASCII, use it as well, as Git's `?` is one byte. `regex` and `regex-syntax` were already in the lock file.
- **What can't be read is left out, with a warning in the log:** look-around and backreferences (3 of the real rules), `include:` and `subinclude:`, and rules that aren't valid. Mercurial would refuse the
  last. The warning comes twice, as the files are also read while looking for more of them.
- **It goes by `IgnoreFile::applies_to`.** A `.hgignore` that is given with `--ignore-file` is still read as Git's, as the documentation says.
- **Exceptions in Bazaar's files** (`!name`) can also include again what a file with less precedence ignores, just like `!` in a `.gitignore`.

## What was checked

- `ignore-files` itself was compared with Mercurial, Breezy, Fossil, and `grep -E` for Darcs, on the real rules and thousands of random ones, also with names that aren't ASCII. All real rules agree, except for the 3 that are left out. The
  random ones differ only for rules such as a `[` that is never closed in Bazaar.
- `hg status`, `brz add`, and `fossil extras` on directories made for each real file. Only the same 3 rules differ.
- The tests of `ignore-files`, both filterers, and the CLI.
- [CI](https://github.com/watchexec/watchexec/actions?query=branch%3Aignore-other-systems): passed on Linux, macOS, and Windows.

## Later

`--ignore-file some/.hgignore` could be read as Mercurial's, by setting `applies_to` from the name of the file where the flag is handled. Félix decided to leave this for a follow-up. It would change what such a flag
does today, so it needs a line in the changelog.

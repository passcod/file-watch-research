# Watchexec: read ignore files like Git does

**Ready to review**: the branch `ignore-files-on-gix` in `watchexec/watchexec`, one commit on top of `ignore-discovery-order`, which is in
[`watchexec-ignore-discovery`](../watchexec-ignore-discovery). `ignore-files` reads the rules with `gix-ignore` now, and not with `ignore`.

## Why

**One line that `ignore` can't read stops Watchexec from starting.** `foo{`, a `\` at the end, or a byte that isn't UTF-8, in any ignore file in the project, is an
error for all of them, and Watchexec exits. Git goes on, and now Watchexec does too.

It also agrees with Git otherwise. [`ignore-fuzz`](../../ignore-fuzz) compares with the newest Git:

| | Refused | Differ |
| --- | --- | --- |
| `ignore`, 470,643 made-up files | 82,461 | 46,824 |
| `gix-ignore`, the same | 0 | 0 |
| `ignore`, 1,953 real files | 0 | 2 |
| `gix-ignore`, the same | 0 | 0 |

So for most people nothing changes. The made-up files are full of odd rules on purpose.

## What to look at

- **It's a breaking change for `ignore-files`.** `Match` and `Glob` were the types of `ignore`, and are its own now, so that updates of `gix-ignore` don't break anything. They have
  nearly the same methods, so `use ignore_files::Match` is mostly enough. `Error::Glob` has a boxed error. The version isn't changed.
- **Braces in ignore files are only braces**, as for Git. That also goes for `.ignore`, where ripgrep does read `{a,b}`. Watchexec's documentation says that all of them are
  read like Git's. If `.ignore` should follow ripgrep, it needs an exception.
- **`--filter '*.{js,css}'` and `--ignore` don't change.** They're in the globset filterer, which still uses `ignore`.
- **Dependencies:** `gix-ignore` and `unicode-bom` are new. `gix-glob` was there through `gix-config`. `radix_trie` is gone.
- **Speed:** a path takes 6.0 µs, and 5.2 µs before, with 9 rules. With 73 it's 7.7 and 6.0 µs, and with 4,400 it's 22 and 2.1 µs. Loading is faster, as nothing is compiled: 0.5
  and 17.6 ms for 4,400 rules.

## What was checked

- The tests of `ignore-files`, both filterers, the library, and the CLI. [CI](https://github.com/watchexec/watchexec/actions?query=branch%3Aignore-files-on-gix) passed on Linux, macOS, and Windows.
- The old and new version next to each other, for 3.2 million paths with rules in several folders and global ones, in the project and outside. `match_path_or_ancestors`, which is what
  Watchexec uses, always said the same. `match_path` differs in two ways, both on purpose: it doesn't panic any more if a folder next to the path has rules (`a` and `ab`), and `*/`
  doesn't mean the project itself.
- `a_burst_is_cut_short_when_not_every_event_is_needed`, in the library, often fails on the machine this was written on. It does so on `main` as well, and has nothing to do with this.

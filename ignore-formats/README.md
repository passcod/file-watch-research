# ignore-formats

Reads the ignore files of Mercurial, Bazaar, Darcs, and Fossil by translating them into patterns for Git, so that `gix-ignore` can do the matching. **A
prototype**, to see if Watchexec could do that. It works, and goes on in [`handoffs/watchexec-ignore-formats`](../handoffs/watchexec-ignore-formats), where `?` is also right for characters that aren't ASCII.

| | Rule | For Git |
| --- | --- | --- |
| Mercurial | `\.pyc$` | `*.pyc` |
| | `^build/` | `/build/` |
| | `(^\|/)tags$` | `tags` |
| | `^a.*b$` | `/a*b` and `/a*/**/*b` |
| | `glob:*.{o,obj}` | `*.o` and `*.obj` |
| Bazaar | `./tags` | `/tags` |
| Fossil | `src/*.c` | `/src/**/*.c` |
| Darcs | `(^\|/)CVS($\|/)` | `CVS` |

Each rule becomes a regular expression first, as these tools do it themselves, and patterns are made out of what `regex-syntax` parses. One rule can need several, as
nothing in Git's syntax matches a slash and other characters. On average it's 1.1.

## Does it agree with the tools?

[`compare.py`](compare.py) asks Mercurial 7.2.6, Breezy 3.3.26, and Fossil 2.23. For Darcs, which wasn't available, it asks `grep -E`, as both use the regular expressions of the C
library. The real files are from projects such as CPython, OpenJDK, Firefox, MySQL, Emacs, SQLite, and Tcl.

| | Files | Different rules | For Git | Wrong paths |
| --- | --- | --- | --- | --- |
| Mercurial | 51 | 1,085 | 1,076 | 0 of 49,991 |
| Bazaar | 21 | 383 | 383 | 0 of 12,423 |
| Darcs | 2 | 74 | 73 | 0 of 2,492 |
| Fossil | 8 | 105 | 105 | 0 of 4,659 |

With 8,000 random rules for each, there's nothing wrong for Mercurial and Fossil either. For Bazaar it's only rules with a `[` that is never closed, and for Darcs things from Perl, such as
`a+?`, which mean something else to it.

[`real.py`](real.py) makes directories with files that nearly match, and asks `hg status`, `brz add`, and `fossil extras`. Next to what Watchexec does now, which is to read all of these files as
if they were Git's:

| | Ignored files | Watchexec doesn't ignore | It ignores by mistake | Wrong when translated |
| --- | --- | --- | --- | --- |
| Mercurial | 2,953 | 1,249 | 144 | 3 |
| Bazaar | 861 | 127 | 0 | 0 |
| Fossil | 416 | 29 | 27 | 0 |

## What can't be translated

10 of the 1,647 rules, in 6 of the 82 files:

- 7 repeat something other than any character, such as `^sift/sift[0-9]*/` and `^doc/\w+/\w+\.info$`. The `regex` crate can do these: this has it as a second engine, which agrees with the
  tools as well as the patterns do.
  Git patterns could do them as well, but not as well:
  - `[0-9]*` as no digit, one digit, two, and so on, up to a limit. That's one pattern for each length, or 256 for two `\w+` of up to 16.
  - `/foo/*bar` and then `!/foo/*[!0-9]*bar`, which leaves out names with anything else in between. This has no limit, and it's exact for 6 of the 7. It goes wrong if a name can be read in two
    ways, or if two parts of a rule overlap, such as in `stamp-(vti|\d+)`. The `!` can also include what another rule ignores.
- 3 have a lookahead or a backreference, such as `^src/auto/(?!configure$)`. The `regex` crate doesn't have those. They're left out, with the reason.

## Not done

- **Other files:** `include:` and `subinclude:` in Mercurial.
- **Only the root:** Mercurial reads only the `.hgignore` in the root of the project, unless it includes others. Watchexec takes one from every directory.
- **Rules that aren't in the project:** Bazaar has its own, such as `*~` and `*.py[co]`, and all have files for the user.
- **Characters that aren't ASCII:** Git's `?` is one byte, but Bazaar's and Fossil's is one character.

## The parsers from 2025

The branch `feat/homegrown-ignore-parsers` in Watchexec parses the same formats, but doesn't match. Compared with what the tools read:

| | Real lines read wrong | |
| --- | --- | --- |
| Mercurial, lines | 192 of 1,278 | Any `\` but `\#` is an error, so `\.pyc$` is one |
| Mercurial, globs | 0 of 589 | Wrong for some that are nested or not closed |
| Bazaar | 0 of 403 | `!!` isn't known, and spaces are removed |
| Fossil | 0 of 105 | Lines that start with a space, or have a quote that isn't closed, are dropped |
| Darcs | 0 of 90 | |

Nothing here is from there, and nothing is copied from the tools, which have other licenses. Mercurial's and Breezy's sources were read to learn what they do.

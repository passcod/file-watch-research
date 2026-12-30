# Notify: say where to look after Windows lost events

**A prototype that works.** It builds on [`notify-rescan-paths`](../notify-rescan-paths), and needs one change for that, see below. [`journal.patch`](journal.patch) is for `git apply` on
`main` at `69fda31`.

When too much happens at once, `ReadDirectoryChangesW` drops everything that waits, and Notify can only say `Rescan`. NTFS keeps
a journal of what changed on the whole volume, though. With this patch, the `Rescan` event has the directories in its `paths` where
something happened. Anything directly in those can be new, gone, or changed, and nothing else has to be looked at. Without a journal, or with more
than 10,000 directories, it's the same event as today, without paths.

## How it works

- **An ordinary user can read the journal** with `FSCTL_READ_UNPRIVILEGED_USN_JOURNAL`. The records then have no names, and don't say what's a directory, only
  the ID of the file and of its directory. The directory can be opened by its ID, so that's enough, also for files that are
  gone. If the directory is gone too, there's a record for that, with the one above.
- **From when?** The position is noted before each read starts. What was lost came after the previous read was done, so the position
  from before that one is early enough.
- **New directories are named themselves**, because there can have been another one with the same name. If one was moved there, everything below it is named as well, as
  there are no records for that.

## Results

[`windows-gap`](../../windows-gap) makes Notify's handler wait until Windows loses events, and follows what it says. After such an event, it only
reads the directories that are named.

| | Runs | Wrong | Events lost | The notice said where |
| --- | --- | --- | --- | --- |
| Administrator | 160 | 0 | 164 times | 164 times |
| Ordinary user | 40 | 0 | 40 times | 40 times |

Half of the administrator's runs used the way for many changes at once (`FEW`). Reading everything again in a tree with 90,000 entries took 370 to 570 ms. With
the journal:

| Lost | The notice came after | Directories named |
| --- | --- | --- |
| 2,000 new files in 10 directories | 4 ms | 10 |
| 20,000 in 100 | 159 ms | 100 |
| 45,000 in 100 | 187 ms | 100 |

So it pays off in big trees. While nothing is lost, there's one more call for each read, too little to measure. Notify's 111 tests on
Windows pass.

## To change

Paths on a rescan event mean "these and everything below them". The journal can say more: that only what's *directly* in a directory changed. A new
file right in the watched directory would make it "everything" again. So this needs to be told apart, but programs that don't know about it still have to
read enough. A hint in the event's `info` would do that, as FSEvents already has one there: `rescan: entries only`.

Then it's a question whether that's worth about 300 lines with more `unsafe`, or if it's better off in a crate of its own as well.

## Not done

- Only for recursive watches of directories, not for files or non-recursive ones.
- ReFS has longer IDs, so it's not supported and gets the plain notice. Network drives have no journal.
- **A file that stays open** probably gets one record for its first write and one when it's closed. So writes in between may not be found. I haven't tried that.
- The journal can be turned off, or start after the position. Reading fails then, and the plain notice is sent. Not tried either.
- `NOTIFY_NO_JOURNAL` is only for comparing.

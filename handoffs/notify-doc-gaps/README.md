# Notify: what the documentation doesn't say

- **Patch:** [`doc-gaps.patch`](doc-gaps.patch), for `git am`
- **Base:** notify main at `69fda31`
- **Files:** only comments in `notify/src/lib.rs`

What's true in [pathwatch's complaints](../../pathwatch-claims), isn't a bug, and wasn't documented:

- When a directory *above* a watched path is renamed, inotify, kqueue, and Windows say nothing, and
  report later changes under the old path (I4, I5, W5).
- On Windows, a directory above a watched one can't be renamed by anyone (W1).
- FSEvents reports changes to young files as creations (F4).
- If `watch` reaches the limit partway, a part can be watched, although it returned an error (I8).

## Also

[`notify-kqueue-new-entries`](../notify-kqueue-new-entries) makes this in the kqueue part untrue, and its
patch doesn't change it yet: "Descendants found while registering a newly created directory are watched,
but do not receive individual creation events."

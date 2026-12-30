# Handoffs

Work passes here from the research agent to the coding agents:

- **The research agent** writes the experiments in this repository, and first versions of patches.
- **The coding agents** review and finish those patches, and open the pull requests.

There is one folder for each piece of work. Each has a patch, and a README with what it does, why,
how it was tested, and what is left to do or check. No coding agent or person has reviewed a patch
yet, unless its state says otherwise.

**Pick up** says whose turn it is:

- **Yes**: a coding agent can take it. The research agent won't change the patch or its branch any
  more, except after setting this back to "Not yet".
- **Not yet**: the research agent is still working on it, or it needs a decision first. Coding agents
  should leave it.
- **Taken**: a coding agent has it. The research agent leaves its branch and patch alone, and puts
  any further work in a new folder.

A coding agent sets it to "Taken" when starting on something, and pushes that before anything else.

**Branch** is where the work is now, in the repository of the project, and the branch it is based on.
Once something is taken, its branch replaces the patch in the folder.

| Folder | Pick up | Project | Applies to | Branch | State |
| --- | --- | --- | --- | --- | --- |
| [notify-rename-paths](notify-rename-paths) | Taken | Notify | notify-rs/notify#1152 | `inotify-rename-paths`, on `inotify-report-new-files` | Pushed with three fixes, no pull request yet |
| [notify-watch-before-telling](notify-watch-before-telling) | **Yes** | Notify | `inotify-rename-paths` | None | Ready to review, after the rename fixes |
| [notify-debouncer-seal](notify-debouncer-seal) | Not yet: discuss with the maintainers first | Notify | notify-rs/notify#1153 | None | Prototype, to discuss first |
| [notify-fsevents-removal](notify-fsevents-removal) | Taken | Notify | main | `fsevents-removal-order`, on `main` | Reviewed and pushed, no pull request yet |
| [notify-kqueue-new-entries](notify-kqueue-new-entries) | Taken | Notify | main | `kqueue-new-entries`, on `main` | Reviewed, tested on the BSDs, and pushed with four fixes, no pull request yet |
| [notify-1153-macos-renames](notify-1153-macos-renames) | Taken | Notify | notify-rs/notify#1153 | `debouncer-rename-new-directory`, on `main` | Pushed to the pull request, as two commits |
| [notify-debouncer-young-renames](notify-debouncer-young-renames) | Taken | Notify | main | `debouncer-rename-new-directory`, on `main` | Pushed to notify-rs/notify#1153, which can't do without it |
| [notify-fsevents-file-ids](notify-fsevents-file-ids) | **Yes** | Notify | `fsevents-removal-order`, and notify-rs/notify#1153 | None | Ready to review: two patches that go together |
| [notify-fsevents-repeated-creations](notify-fsevents-repeated-creations) | No: replaced by `notify-fsevents-file-ids` | Notify | main | None | Kept for reference |
| [notify-fsevents-root-returns](notify-fsevents-root-returns) | No: decided against | Notify | main | None | Following a path is for the layer above, see [contract](../contract) |
| [notify-poll-unreadable](notify-poll-unreadable) | **Yes** | Notify | main | None | Ready to review: a bug fix, and a second patch that can be left out |
| [notify-windows-file-case](notify-windows-file-case) | **Yes** | Notify | main | None | Ready to review |
| [notify-rescan-paths](notify-rescan-paths) | **Yes** | Notify | main | None | Ready to review. Fixes a loss in the full debouncer on macOS |
| [notify-outside-backends](notify-outside-backends) | **Yes**, after the first PRs | Notify | main | None | Ready to review. Small additions for backends in other crates |
| [notify-directory-filter](notify-directory-filter) | Taken | Notify | main | `directory-filter`, on `main` | Submitted as notify-rs/notify#1158, for all backends. Conflicts with notify-rs/notify#1152, `inotify-rename-paths` and `kqueue-new-entries`: see its README |
| [notify-windows-journal](notify-windows-journal) | **Not yet**: comes after notify-rescan-paths | Notify | main | None | After Windows lost events, says which directories to look at. Works, also for ordinary users |
| [notify-doc-gaps](notify-doc-gaps) | **Yes** | Notify | main | None | Ready to review |
| [notify-watch-memory](notify-watch-memory) | **Yes** | Notify | `inotify-rename-paths` | None | Ready to review, after the rename fixes |
| [notify-sync](notify-sync) | Not yet: discuss with the maintainers first | Notify | notify-rs/notify#1152 | None | Prototype, works on everything but FSEvents |
| [notify-fanotify](notify-fanotify) | No: prototypes to learn from | Notify | main | None | With root, one mark replaces all watches: almost no memory, and ready at once. Without root, it isn't better enough than inotify. Also chooses while running, and works with a small helper that has the rights |
| [watchexec-event-bursts](watchexec-event-bursts) | Taken | Watchexec | main | `keep-events-in-bursts`, on `faster-topology-changes` | Merged: watchexec/watchexec#1253 |
| [watchexec-walk-changed-files](watchexec-walk-changed-files) | Taken | Watchexec | main | `walk-reports-changed-files`, on `keep-events-in-bursts` | Merged: watchexec/watchexec#1254 |
| [watchexec-refused-paths](watchexec-refused-paths) | Taken, for refusals. **Yes**, for devices | Watchexec | main | Refusals: `carry-on-when-refused`, on `walk-reports-changed-files`. Devices: `warn-about-devices`, on `main` | Refusals merged: watchexec/watchexec#1258. Devices not picked up yet |
| [watchexec-queued-events](watchexec-queued-events) | Taken | Watchexec | main | `queued-runs-get-every-event`, on `main` | Merged: watchexec/watchexec#1257 |
| [event-order](event-order) | **Yes**, the crate's patch. Not yet: Watchexec's, unless the crate doesn't take it | async-priority-channel, or Watchexec | main of either | None | Ready to review: two patches, only one is needed |
| [watchexec-restarted-events](watchexec-restarted-events) | Taken | Watchexec | main | `restarted-runs-get-every-event`, on `main` | Decided against; watchexec/watchexec#1266 fixes the needless restarts instead |
| [watchexec-ignore-discovery](watchexec-ignore-discovery) | Taken | Watchexec | main | `ignore-discovery-order`, on `main` | Submitted as watchexec/watchexec#1267, with a fix for a quadratic search |
| [watchexec-ignore-gix](watchexec-ignore-gix) | Taken | Watchexec | `ignore-discovery-order` | `ignore-files-on-gix`, on `ignore-discovery-order` | Submitted as watchexec/watchexec#1268, on watchexec/watchexec#1267. Breaking for `ignore-files` |
| [watchexec-ignore-formats](watchexec-ignore-formats) | **Yes** | Watchexec | watchexec/watchexec#1268 | `ignore-other-systems`, on `ignore-files-on-gix` | Ready to review. Reads the ignore files of Mercurial, Bazaar, Darcs, and Fossil in their own syntax |
| [watchexec-watchman](watchexec-watchman) | No: decided against | Watchexec | main | `watchman-backend`, on an older `main` | Prototype, kept for reference |

When something is picked up or submitted, please say so here.

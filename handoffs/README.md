# Handoffs

One folder for each piece of work to hand down. Each has a patch, and a README with what it does,
why, how it was tested, and what is left to do or check. The patches were written by Claude, and
nobody has reviewed them yet, unless the state says otherwise.

**Pick up** says whose turn it is:

- **Yes**: it's finished on this side. Claude won't change the patch or its branch any more, except
  after setting this back to "Not yet".
- **Not yet**: Claude is still working on it, or it needs a decision first. Please leave it.
- **Taken**: it was picked up. From then on, Claude leaves its branch and patch alone, and puts any
  further work in a new folder.

Please set it to "Taken" when starting on something, and push that before anything else.

**Branch** is where the work is now, in the repository of the project, and the branch it is based on.
Once something is taken, its branch replaces the patch in the folder.

| Folder | Pick up | Project | Applies to | Branch | State |
| --- | --- | --- | --- | --- | --- |
| [notify-rename-paths](notify-rename-paths) | Taken | Notify | notify-rs/notify#1152 | `inotify-rename-paths`, on `inotify-report-new-files` | Pushed with three fixes, no pull request yet |
| [notify-debouncer-seal](notify-debouncer-seal) | Not yet: discuss with the maintainers first | Notify | notify-rs/notify#1153 | None | Prototype, to discuss first |
| [notify-fsevents-removal](notify-fsevents-removal) | Taken | Notify | main | `fsevents-removal-order`, on `main` | Reviewed and pushed, no pull request yet |
| [watchexec-event-bursts](watchexec-event-bursts) | Taken | Watchexec | main | `keep-events-in-bursts`, on `faster-topology-changes` | Submitted: watchexec/watchexec#1253, on top of #1252 |
| [watchexec-walk-changed-files](watchexec-walk-changed-files) | Taken | Watchexec | main | `walk-reports-changed-files`, on `keep-events-in-bursts` | Submitted: watchexec/watchexec#1254, on top of #1253 |
| [watchexec-refused-paths](watchexec-refused-paths) | Taken, for refusals. **Yes**, for devices | Watchexec | main | Refusals: `carry-on-when-refused`, on `walk-reports-changed-files`. Devices: `refused-paths` | Refusals submitted: watchexec/watchexec#1258, on top of #1254. Devices not picked up yet |
| [watchexec-queued-events](watchexec-queued-events) | Taken | Watchexec | main | `queued-runs-get-every-event`, on `main` | Submitted: watchexec/watchexec#1257 |
| [event-order](event-order) | **Yes**, the crate's patch. Not yet: Watchexec's, unless the crate doesn't take it | async-priority-channel, or Watchexec | main of either | None | Ready to review: two patches, only one is needed |
| [watchexec-restarted-events](watchexec-restarted-events) | Not yet: moving it onto main | Watchexec | watchexec/watchexec#1257 | `restarted-runs-get-every-event`, on `queued-runs-get-every-event` | Ready to review |

When something is picked up or submitted, please say so here.

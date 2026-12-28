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

| Folder | Pick up | Project | Applies to | State |
| --- | --- | --- | --- | --- |
| [notify-rename-paths](notify-rename-paths) | Taken | Notify | notify-rs/notify#1152 | Picked up: branch `inotify-rename-paths` in notify-rs/notify, no pull request yet |
| [notify-debouncer-seal](notify-debouncer-seal) | Not yet: discuss with the maintainers first | Notify | notify-rs/notify#1153 | Prototype, to discuss first |
| [notify-fsevents-removal](notify-fsevents-removal) | **Yes** | Notify | main | Ready to review |
| [watchexec-event-bursts](watchexec-event-bursts) | Taken | Watchexec | main | Submitted: watchexec/watchexec#1253, on top of #1252 |
| [watchexec-walk-changed-files](watchexec-walk-changed-files) | Taken | Watchexec | main | Submitted: watchexec/watchexec#1254, on top of #1253 |
| [watchexec-refused-paths](watchexec-refused-paths) | Taken, for refusals. **Yes**, for devices | Watchexec | main | Refusals submitted: watchexec/watchexec#1258, on top of #1254. Devices not picked up yet: branch `refused-paths` |
| [watchexec-queued-events](watchexec-queued-events) | Taken | Watchexec | main | Submitted: watchexec/watchexec#1257 |
| [event-order](event-order) | **Yes**, the crate's patch. Not yet: Watchexec's, unless the crate doesn't take it | async-priority-channel, or Watchexec | main of either | Ready to review: two patches, only one is needed |
| watchexec-restarted-events | Not yet: Claude is working on it | Watchexec | watchexec/watchexec#1257 | Tells a restarted run what the stopped one was told |

When something is picked up or submitted, please say so here.

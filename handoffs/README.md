# Handoffs

One folder for each piece of work which is ready to be picked up. Each has a patch, and a README
with what it does, why, how it was tested, and what is left to do or check. The patches were
written by Claude, and nobody has reviewed them yet, unless the state says otherwise.

| Folder | Project | Applies to | State |
| --- | --- | --- | --- |
| [notify-rename-paths](notify-rename-paths) | Notify | notify-rs/notify#1152 | Picked up: branch `inotify-rename-paths` in notify-rs/notify, no pull request yet |
| [notify-debouncer-seal](notify-debouncer-seal) | Notify | notify-rs/notify#1153 | Prototype, to discuss first |
| [notify-fsevents-removal](notify-fsevents-removal) | Notify | main | Ready to review |
| [watchexec-event-bursts](watchexec-event-bursts) | Watchexec | main | Submitted: watchexec/watchexec#1253, on top of #1252 |
| [watchexec-walk-changed-files](watchexec-walk-changed-files) | Watchexec | main | Submitted: watchexec/watchexec#1254, on top of #1253 |
| [watchexec-refused-paths](watchexec-refused-paths) | Watchexec | main | Refusals submitted: watchexec/watchexec#1258, on top of #1254. Devices not picked up yet: branch `refused-paths` |
| [watchexec-queued-events](watchexec-queued-events) | Watchexec | main | Submitted: watchexec/watchexec#1257 |
| [event-order](event-order) | async-priority-channel, or Watchexec | main of either | Ready to review: two patches, only one is needed |

When something is picked up or submitted, please say so here.

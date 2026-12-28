# File watching research

Experiments on file watching, mainly for [Notify](https://github.com/notify-rs/notify) and
[Watchexec](https://github.com/watchexec/watchexec). Nothing here is a finished product, and
findings are leads until someone has checked them.

- [`notify-fuzz`](notify-fuzz): fuzzes Notify's watchers and full debouncer.
- [`debouncer-check`](debouncer-check): checks the full debouncer on every short sequence of
  operations.
- [`handoffs`](handoffs): patches which are ready to be picked up, with their context.

Written with AI assistance (Claude).

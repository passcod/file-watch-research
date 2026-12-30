#!/bin/sh
# Builds with the Notify of a checkout, as $TMPDIR/watch-cost-NAME:
#
#     run.sh NAME CHECKOUT [fanotify]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${TMPDIR:-/tmp}/watch-cost-src-$1
rm -rf "$work"; cp -r "$here" "$work"; cd "$work"
sed -i "s|/notify/notify|$2/notify|" Cargo.toml
cargo build --release ${3:+--features $3}
cp "${CARGO_TARGET_DIR:-target}/release/watch-cost" "$work-bin"; mv "$work-bin" "${TMPDIR:-/tmp}/watch-cost-$1"

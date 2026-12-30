#!/bin/sh
# Builds with the Notify of a checkout, as $TMPDIR/interleave-NAME:
#
#     run.sh NAME CHECKOUT [kqueue | fanotify | fanotify-whole | fanotify-handed]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
tmp=${TMPDIR:-/tmp}
work=$tmp/interleave-src-$1
rm -rf "$work"; mkdir -p "$work"
cp -r "$here" "$work/interleave"; cp -r "$here/../notify-fuzz" "$work/notify-fuzz"
notify=$2
options=
case "${3:-}" in fanotify*) options="--features $3" ;; esac
if [ "${3:-}" = kqueue ]; then
  options="--features kqueue"
  notify=$work/notify
  mkdir "$notify"; (cd "$2" && git ls-files -z | xargs -0 tar c) | tar x -C "$notify"
  # Pretend that Linux has kqueue.
  python3 - "$notify" "$work/interleave/fake-kqueue" <<'P'
import glob, re, sys
root, fake = sys.argv[1:]
for path in glob.glob(f'{root}/notify/src/**/*.rs', recursive=True):
    text = open(path).read()
    text = text.replace('all(target_os = "macos", feature = "macos_kqueue")', 'feature = "macos_kqueue"')
    text = text.replace('target_os = "linux",\n    target_os = "android",\n    all(',
                        'all(target_os = "linux", not(feature = "macos_kqueue")),\n    target_os = "android",\n    all(')
    open(path, 'w').write(text)
path = f'{root}/notify/Cargo.toml'
text = open(path).read()
text = text.replace('kqueue = { workspace = true, optional = true }\n', '', 1)
text = text.replace("[target.'cfg(windows)'.dependencies]",
                    "[target.'cfg(unix)'.dependencies.kqueue]\nworkspace = true\noptional = true\n\n[target.'cfg(windows)'.dependencies]")
open(path, 'w').write(text)
path = f'{root}/Cargo.toml'
text = open(path).read()
text = re.sub(r'\nkqueue = .*', f'\nkqueue = {{ path = "{fake}" }}', text)
open(path, 'w').write(text)
path = f'{sys.argv[2]}/../Cargo.toml'
text = open(path).read()
text = re.sub(r'\nnotify = \{ (.*) \}', r'\nnotify = { \1, default-features = false, features = ["macos_kqueue"] }', text)
open(path, 'w').write(text)
P
  sed -i 's/^notify = { \(.*\) }/notify = { \1, default-features = false }/' "$work/notify-fuzz/Cargo.toml"
fi
{
  echo; echo '[patch."https://github.com/notify-rs/notify"]'
  for crate in notify notify-types notify-debouncer-full file-id; do
    echo "$crate = { path = \"$notify/$crate\" }"
  done
} >> "$work/interleave/Cargo.toml"
cd "$work/interleave"
CARGO_TARGET_DIR=$tmp/interleave-target-$1 cargo build --release $options
rm -f "$tmp/interleave-$1"
cp "$tmp/interleave-target-$1/release/interleave" "$tmp/interleave-$1"

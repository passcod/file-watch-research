#!/bin/bash
# As root: run.sh WORK DIRECTORY, where WORK is the `watch-cost` program. Needs clang, and libbpf-dev.
cd "$(dirname "$0")"; work=$1; here=$2/bpf; out=$(mktemp -d); cp watch.bpf.c watch.c $out; cd $out
clang -g -O2 -target bpf -D__TARGET_ARCH_x86 -I/usr/include/x86_64-linux-gnu -c watch.bpf.c -o watch.bpf.o && gcc -O2 watch.c -o watch -lbpf || exit 1
rm -rf $here; mkdir -p $here/in $here/out; uname -r
echo "== what it says"
(sleep 2; cd $here; mkdir -p in/x/y; echo a>in/x/y/f; mv in/x in/z; echo b>>in/z/y/f; rm -r in/z; mkdir out/d; echo no>out/d/f; mv out/d in/d; echo c>in/d/f; sleep 0.5) | timeout 20 ./watch $here/in 2>&1 | grep -v '^[0-9]*: \|^;' | tail -30
median() { sort -n | sed -n 3p; }
for place in in out; do
  echo "== $place: nothing watches: $(for i in 1 2 3 4 5; do $work work write $here/$place; done | median) ms"
  mkfifo pipe; ./watch $here/in quiet <pipe 2>log & exec 3>pipe; sleep 2
  echo "== $place: with eBPF: $(for i in 1 2 3 4 5; do $work work write $here/$place; done | median) ms"
  exec 3>&-; wait; tail -1 log; rm pipe
done

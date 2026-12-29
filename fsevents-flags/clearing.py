"""When does FSEvents forget that a file was created? For each file on its own, or all at once?

Usage: clearing.py TOOL
"""

import os
import pathlib
import sys
import time

import flags
from flags import Watch, append, flags_of, folder


def all_at_once():
    """1. Create a file each second, and edit all the earlier ones each second."""
    root = folder("each-second")
    watch = Watch(root)
    began = time.time()
    born, last = {}, {}
    for second in range(130):
        time.sleep(max(0, began + second - time.time()))
        for path in born:
            append(path)
        path = root / str(second)
        path.write_text("first")
        born[path] = time.time() - began
        for _, _, _, names, each in watch.take(0.45):
            each = pathlib.Path(each)
            if each in born and "created" in names:
                last[each] = time.time() - began
    # Files which lost it at the same time.
    groups = {}
    for path, when in last.items():
        groups.setdefault(round(when), []).append(round(born[path]))
    for when, files in sorted(groups.items()):
        print(f"  last said at {when:>3} s: files made at {min(files)} to {max(files)} s ({len(files)})")
    watch.stop()


def with_a_crowd():
    """2. The same with 200 other new files each second."""
    root, crowd = folder("busy"), folder("busy-crowd")
    watch = Watch(root)
    began = time.time()
    born, last = {}, {}
    for second in range(60):
        time.sleep(max(0, began + second - time.time()))
        for index in range(200):
            (crowd / f"{second}-{index}").write_text("x")
        for path in born:
            append(path)
        path = root / str(second)
        path.write_text("first")
        born[path] = time.time() - began
        for _, _, _, names, each in watch.take(0.45):
            each = pathlib.Path(each)
            if each in born and "created" in names:
                last[each] = time.time() - began
    groups = {}
    for path, when in last.items():
        groups.setdefault(round(when), []).append(round(born[path]))
    for when, files in sorted(groups.items()):
        print(f"  last said at {when:>3} s: files made at {min(files)} to {max(files)} s ({len(files)})")
    watch.stop()


def late_edits():
    """3. Edit files after a quiet minute. When does the event come?"""
    root = folder("late")
    watch = Watch(root)
    for index in range(4):
        (root / str(index)).write_text("first")
    watch.take()
    for index, quiet in enumerate((20, 61, 61, 100)):
        time.sleep(quiet)
        path = root / str(index)
        append(path)
        edited = time.time()
        for _ in range(100):
            if any(line[4] == str(path) for line in watch.lines):
                break
            time.sleep(0.1)
        lines = watch.take(0)
        came = [f"{line[3]} after {line[0] - edited:.2f} s" for line in lines if line[4] == str(path)]
        print(f"  after {quiet} quiet seconds: {came or 'nothing in 10 s'}, all: {[(l[3], os.path.basename(l[4])) for l in lines]}")
    print("  still running:", watch.process.poll() is None)
    watch.stop()


for scene in (all_at_once, with_a_crowd, late_edits):
    flags.scene(scene)

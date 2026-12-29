"""Acts out cases with `flags`, to learn when FSEvents says "created" and "root changed"."""

import collections
import os
import pathlib
import platform
import shutil
import subprocess
import sys
import tempfile
import threading
import time

TOOL = pathlib.Path(sys.argv[1]).resolve()
LONG = "--long" in sys.argv
BASE = pathlib.Path(tempfile.mkdtemp()).resolve()


class Watch:
    def __init__(self, *paths, options=()):
        self.process = subprocess.Popen([TOOL, *options, *paths], stdout=subprocess.PIPE, text=True)
        assert self.process.stdout.readline() == "ready\n"
        self.lines = []
        threading.Thread(target=self.read, daemon=True).start()
        time.sleep(1)

    def read(self):
        for line in self.process.stdout:
            when, number, file, flags, path = line.rstrip("\n").split("\t")
            self.lines.append((float(when), int(number), int(file), flags, path))

    def take(self, wait=1.0):
        time.sleep(wait)
        lines, self.lines = self.lines, []
        return lines

    def stop(self):
        self.process.kill()


def folder(name):
    path = BASE / name
    path.mkdir()
    return path


def append(path):
    with open(path, "a") as file:
        file.write("more\n")


def show(title, lines, base=BASE):
    print(f"  {title}")
    for _, _, file, flags, path in lines:
        short = os.path.relpath(path, base)
        print(f"      {flags:<34} {short}  (file {file % 100000})")
    if not lines:
        print("      nothing")


def scene(function):
    print(f"\n{function.__doc__}")
    function()
    sys.stdout.flush()


def flags_of(lines, path):
    return [flags for _, _, _, flags, each in lines if each == str(path)]


def one_edit_later():
    """1. Create files, then edit each once, after a while."""
    root = folder("later")
    watch = Watch(root)
    waits = [1, 3, 10, 20, 31, 45, 61, 90, 121] + ([301, 601] if LONG else [])
    for wait in waits:
        (root / f"after-{wait}").write_text("first")
    began = time.time()
    watch.take()
    for wait in waits:
        time.sleep(max(0, began + wait - time.time()))
        append(root / f"after-{wait}")
        print(f"  after {wait:>3} s: {flags_of(watch.take(0.7), root / f'after-{wait}')}")
    watch.stop()


def many_edits():
    """2. Edit one file again and again, 2 seconds apart."""
    root = folder("many")
    watch = Watch(root)
    path = root / "file"
    path.write_text("first")
    for _ in range(25):
        append(path)
        print(f"  {flags_of(watch.take(2), path)}")
    watch.stop()


def older_than_the_watch():
    """3. Files made before the watch started. Does the first edit say "created"?"""
    root = folder("older")
    ages = [60, 35, 10, 2, 0]
    for index, age in enumerate(ages):
        (root / f"age-{age}").write_text("first")
        following = ages[index + 1] if index + 1 < len(ages) else 0
        time.sleep(age - following)
    watch = Watch(root)
    show("before any change", watch.take(), root)
    for age in ages:
        append(root / f"age-{age}")
    show("after an edit of each", watch.take(), root)
    os.sync()
    for age in ages:
        append(root / f"age-{age}")
    show("after sync, and another edit of each", watch.take(), root)
    watch.stop()


def very_old():
    """4. A file that was there before this machine started."""
    candidates = [pathlib.Path.home() / name for name in (".zshrc", ".bash_profile", ".bashrc", ".profile")]
    for path in candidates:
        if path.is_file() and not path.is_symlink():
            watch = Watch(path.parent)
            watch.take()
            for title in ("first edit", "second edit"):
                append(path)
                lines = [line for line in watch.take() if line[4] == str(path)]
                show(title, lines, path.parent)
            watch.stop()
            return
    print("  none found")


def among_others():
    """5. Edit a file after many others were created."""
    root = folder("others")
    watch = Watch(root)
    for count in (100, 1000, 5000, 20000):
        path = root / f"before-{count}"
        path.write_text("first")
        watch.take()
        crowd = root / f"crowd-{count}"
        crowd.mkdir()
        for index in range(count):
            (crowd / str(index)).write_text("x")
        watch.take(2)
        append(path)
        print(f"  after {count} others: {flags_of(watch.take(), path)}")
    watch.stop()


def what_clears_it():
    """6. Create a file, do something to it, and then edit it."""
    root = folder("clears")
    watch = Watch(root)
    path = root / "file"

    def renamed():
        os.rename(path, root / "other")
        os.rename(root / "other", path)

    def held_open():
        with open(path, "a") as file:
            for _ in range(2):
                file.write("x")
                file.flush()
                time.sleep(1)

    actions = {
        "nothing": lambda: None,
        "chmod": lambda: os.chmod(path, 0o600),
        "read it": path.read_text,
        "fsync": lambda: (lambda file: (os.fsync(file), os.close(file)))(os.open(path, os.O_RDWR)),
        "rename it there and back": renamed,
        "write while it stays open": held_open,
        "utimes": lambda: os.utime(path, (1_000_000_000, 1_000_000_000)),
        "link and unlink": lambda: (os.link(path, root / "link"), os.unlink(root / "link")),
    }
    for title, action in actions.items():
        path.write_text("first")
        watch.take()
        action()
        between = flags_of(watch.take(), path)
        append(path)
        after = flags_of(watch.take(), path)
        os.unlink(path)
        gone = flags_of(watch.take(), path)
        print(f"  {title}: {between}, edit {after}, delete {gone}")
    watch.stop()


def arrivals():
    """7. Ways for a file to appear."""
    root = folder("arrivals")
    outside = folder("arrivals-outside")
    watch = Watch(root)

    def replace():
        (root / "new").write_text("new")
        os.replace(root / "new", root / "target")

    (outside / "a").write_text("a")
    (outside / "b").write_text("b")
    cases = {
        "move in from outside, made just before": lambda: os.rename(outside / "a", root / "moved"),
        "edit that": lambda: append(root / "moved"),
        "copy (cp)": lambda: subprocess.run(["cp", outside / "b", root / "copy"], check=True),
        "clone (cp -c)": lambda: subprocess.run(["cp", "-c", outside / "b", root / "clone"], check=True),
        "copy with its times (cp -p)": lambda: subprocess.run(["cp", "-p", "/etc/hosts", root / "kept"], check=True),
        "hard link": lambda: os.link(root / "copy", root / "link"),
        "edit the hard link": lambda: append(root / "link"),
        "write target": lambda: (root / "target").write_text("old"),
        "replace target, as editors do": replace,
        "edit target": lambda: append(root / "target"),
        "truncate and write target": lambda: (root / "target").write_text("again"),
    }
    for title, action in cases.items():
        action()
        show(title, watch.take(), root)
    for name in ("copy", "kept"):
        info = os.stat(root / name)
        print(f"  {name}: born {info.st_birthtime:.0f}, modified {info.st_mtime:.0f}, now {time.time():.0f}")
    watch.stop()


def made_again():
    """8. Remove a file and make it again at once. Is it one notification or two?"""
    root = folder("again")
    for gap in (0, 0.001, 0.02, 0.2):
        watch = Watch(root)
        seen = collections.Counter()
        for index in range(100):
            path = root / f"{gap}-{index}"
            path.write_text("first")
            time.sleep(0.02)
            os.unlink(path)
            time.sleep(gap)
            path.write_text("second")
            time.sleep(0.02)
        lines = watch.take()
        files = collections.defaultdict(list)
        for _, _, file, flags, path in lines:
            files[path].append((file, flags))
        for notes in files.values():
            order = {}
            seen[" | ".join(f"{'ABCD'[order.setdefault(f, len(order))]}:{flags}" for f, flags in notes)] += 1
        print(f"  {gap} s in between:")
        for what, count in seen.most_common(4):
            print(f"      {count:>3} x {what}")
        watch.stop()


def second_stream():
    """9. A file made while one program watches. What does a second one hear, that starts later?"""
    root = folder("second")
    first = Watch(root)
    path = root / "file"
    path.write_text("first")
    first.take()
    second = Watch(root)
    append(path)
    lines = first.take(), second.take(0)
    print(f"  first: {flags_of(lines[0], path)}, second: {flags_of(lines[1], path)}")
    first.stop()
    second.stop()


def roots():
    """10. The watched folder goes away, or one above it."""
    for options in ((), ("--no-root",)):
        name = "with WatchRoot" if not options else "without WatchRoot"
        actions = {
            "remove it": lambda top: shutil.rmtree(top / "a/b"),
            "rename it": lambda top: os.rename(top / "a/b", top / "a/x"),
            "move it far away": lambda top: os.rename(top / "a/b", top / "x"),
            "replace it by another": lambda top: (
                os.rename(top / "a/b", top / "a/x"),
                (top / "a/b").mkdir(),
            ),
            "rename the one above": lambda top: os.rename(top / "a", top / "x"),
            "remove the one above": lambda top: shutil.rmtree(top / "a"),
        }
        for index, (title, action) in enumerate(actions.items()):
            top = folder(f"roots-{len(options)}-{index}")
            target = top / "a/b"
            target.mkdir(parents=True)
            (target / "file").write_text("first")
            time.sleep(1)
            watch = Watch(target, options=options)
            action(top)
            show(f"{name}, {title}", watch.take(1.5), top)
            for moved in (top / "a/x", top / "x", top / "x/b"):
                if (moved / "file").exists():
                    append(moved / "file")
                    show("then edit the file where it is now", watch.take(), top)
            if title == "rename the one above":
                os.rename(top / "x", top / "a")
                show("then rename it back", watch.take(1.5), top)
            elif not target.exists():
                target.mkdir(parents=True)
                show("then make a new folder there", watch.take(1.5), top)
            (target / "later").write_text("later")
            show("then write a file in it", watch.take(), top)
            watch.stop()


def root_files():
    """11. The same for a watched file."""
    for title, action in {
        "remove it": lambda path: path.unlink(),
        "rename it": lambda path: os.rename(path, path.with_name("x")),
        "replace it": lambda path: (path.with_name("new").write_text("new"), os.replace(path.with_name("new"), path)),
        "rename the folder above": lambda path: os.rename(path.parent, path.parent.with_name("x")),
    }.items():
        top = folder(f"file-{title.replace(' ', '-')}")
        path = top / "a/file"
        path.parent.mkdir()
        path.write_text("first")
        time.sleep(1)
        watch = Watch(path)
        action(path)
        show(title, watch.take(1.5), top)
        path.parent.mkdir(exist_ok=True)
        path.write_text("again")
        show("then write one there", watch.take(1.5), top)
        watch.stop()


if __name__ == "__main__":
    print("macOS", platform.mac_ver()[0], platform.machine())
    scenes = [
        many_edits, older_than_the_watch, very_old, what_clears_it, arrivals, made_again,
        second_stream, roots, root_files, one_edit_later, among_others,
    ]
    for each in scenes:
        try:
            scene(each)
        except Exception as error:
            print(f"  failed: {error!r}")
    shutil.rmtree(BASE, ignore_errors=True)

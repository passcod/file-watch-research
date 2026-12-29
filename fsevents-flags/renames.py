"""What the notices of a rename look like, on each kind of disk.

Usage: renames.py ./flags

Each case is watched twice: with file IDs, and with paths as C strings as Notify has them. For each
notice it says what is at that path now: `here` if it's the file of the notice, `gone` if there is nothing,
and `other` if it's another file.
"""

import ctypes
import os
import shutil
import subprocess
import sys
import threading
import time
from pathlib import Path

FLAGS = sys.argv[1]
libc = ctypes.CDLL(None, use_errno=True)


def swap(a, b):
    if libc.renamex_np(os.fsencode(a), os.fsencode(b), 2):
        raise OSError(ctypes.get_errno(), "swap")


class AttrList(ctypes.Structure):
    _fields_ = [("count", ctypes.c_ushort), ("reserved", ctypes.c_ushort)] + [
        (name, ctypes.c_uint32) for name in ("common", "volume", "directory", "file", "fork")
    ]


def look(path):
    """The name on the disk and the file ID, in one call. Notify could do the same."""
    buffer = ctypes.create_string_buffer(2048)
    wanted = AttrList(5, 0, 0x1 | 0x02000000, 0, 0, 0, 0)
    if libc.getattrlist(path, ctypes.byref(wanted), buffer, 2048, ctypes.c_ulong(1)):
        return None
    raw = buffer.raw
    offset = int.from_bytes(raw[4:8], sys.byteorder, signed=True)
    length = int.from_bytes(raw[8:12], sys.byteorder)
    return raw[4 + offset : 4 + offset + length - 1], int.from_bytes(raw[12:20], sys.byteorder)


class Watch:
    def __init__(self, root, *options):
        self.lines = []
        self.process = subprocess.Popen([FLAGS, *options, root], stdout=subprocess.PIPE)
        assert self.process.stdout.readline() == b"ready\n"
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            self.lines.append(line.rstrip(b"\n").split(b"\t", 4))

    def stop(self):
        self.process.kill()
        self.process.wait()


def case(base, name, setup, act):
    root = Path(base) / "case"
    out = Path(base) / "outside"
    for each in (root, out):
        shutil.rmtree(each, ignore_errors=True)
        each.mkdir(exist_ok=True)
    try:
        setup(root, out)
    except OSError as error:
        print(f"\n{name}: not possible here ({error})")
        return
    # So that the notices of the setup have been sent. Its flags can still be repeated.
    time.sleep(3)
    real = os.path.realpath(root)
    ids, plain = Watch(real), Watch(real, "--plain")
    time.sleep(1.5)
    ids.lines.clear(), plain.lines.clear()
    print(f"\n{name}:", flush=True)
    try:
        act(root, out)
    except OSError as error:
        print(f"  not possible here ({error})")
    time.sleep(2.5)
    ids.stop(), plain.stop()
    prefix = os.fsencode(real)
    for stamp, number, file, flags, path in ids.lines:
        now = look(path)
        try:
            stat = os.lstat(path).st_ino
        except OSError:
            stat = None
        if now is None:
            state = "gone"
        else:
            state = "here" if now[1] == int(file) else "other"
            if now[0] != os.path.basename(path):
                state += f", but its name is {now[0]!r}"
            if stat != now[1]:
                state += f", stat has {stat} and not {now[1]}"
        shown = path.removeprefix(prefix) or b"."
        print(f"  {stamp.decode()} {file.decode():>10} {shown!r:<28} {flags.decode():<34} {state}")
    with_ids = sorted({line[4] for line in ids.lines})
    without = sorted({line[4] for line in plain.lines})
    if with_ids != without:
        print(f"  PATHS DIFFER: with IDs {with_ids}\n                  plain {without}")


def write(path, text="x"):
    with open(path, "a") as file:
        file.write(text)


def nothing(root, out):
    pass


def a(root, out):
    write(root / "a")


def ab(root, out):
    write(root / "a")
    write(root / "b", "yy")


def tree(root, out):
    (root / "d/s").mkdir(parents=True)
    write(root / "d/s/f")


def steps(*all, pause=0.0):
    def act(root, out):
        for step in all:
            step(root)
            time.sleep(pause)

    return act


def mv(x, y):
    return lambda root: os.rename(root / x, root / y)


def wr(x):
    return lambda root: write(root / x)


def bytes_name(name):
    def setup(root, out):
        with open(os.path.join(os.fsencode(root), name), "wb") as file:
            file.write(b"x")

    return setup


def bytes_rename(x, y):
    def act(root, out):
        base = os.fsencode(root)
        os.rename(os.path.join(base, x), os.path.join(base, y))

    return act


def cases(base):
    def run(*args):
        case(base, *args)

    run("one rename", a, steps(mv("a", "b")))
    run("a new file, then renamed at once", nothing, steps(wr("a"), mv("a", "b")))
    run("renamed twice at once", a, steps(mv("a", "b"), mv("b", "c")))
    run("renamed twice, 1 s apart", a, steps(mv("a", "b"), mv("b", "c"), pause=1))
    run("there and back at once", a, steps(mv("a", "b"), mv("b", "a")))
    run("there and back, 1 s apart", a, steps(mv("a", "b"), mv("b", "a"), pause=1))
    run("renamed, then written 1 s later", a, steps(mv("a", "b"), wr("b"), pause=1))
    run("over another", ab, steps(mv("a", "b")))
    run("saved safely, three times", a, steps(*[wr("t"), mv("t", "a")] * 3, pause=0.3))
    run("renamed, and another made at the old path", a, steps(mv("a", "b"), wr("a")))
    run("two swapped through a third", ab, steps(mv("a", "t"), mv("b", "a"), mv("t", "b")))
    run("two swapped in one call", ab, lambda root, out: swap(root / "a", root / "b"))
    run("only its case", a, steps(mv("a", "A")))
    run("a directory's case", tree, steps(mv("d", "D")))
    run("a directory", tree, steps(mv("d", "e"), wr("e/s/f"), pause=1))
    run("a new directory and its content", nothing,
        lambda root, out: (tree(root, out), time.sleep(1), os.rename(root / "d", root / "e"), time.sleep(1),
                           write(root / "e/s/f")))
    run("moved out", a, lambda root, out: os.rename(root / "a", out / "a"))
    run("moved in", lambda root, out: write(out / "a"), lambda root, out: os.rename(out / "a", root / "a"))
    run("a second link", a, lambda root, out: os.link(root / "a", root / "b"))
    links = lambda root, out: (write(root / "a"), os.link(root / "a", root / "b"))
    run("one of two links renamed", links, steps(mv("a", "c")))
    run("one of two links removed", links, lambda root, out: os.unlink(root / "a"))
    run("one of two links removed, and linked again", links,
        lambda root, out: (os.unlink(root / "a"), os.link(root / "b", root / "a")))
    composed, split = "é".encode(), "e\u0301".encode()
    run("an accent in one piece", bytes_name(composed), bytes_rename(composed, b"y\xc3\xa9"))
    run("an accent in two pieces", bytes_name(split), bytes_rename(split, b"xe\xcc\x81"))
    run("an accent, from one piece to two", bytes_name(composed), bytes_rename(composed, split))
    print("", flush=True)
    run("not UTF-8", bytes_name(b"\xff\xfe"), bytes_rename(b"\xff\xfe", b"x\xff"))
    run("a symbolic link", lambda root, out: os.symlink("nowhere", root / "a"), steps(mv("a", "b")))


def busy(base, count=200):
    """Whether the source of a rename always has its notice before the destination."""
    root = Path(base) / "case"
    shutil.rmtree(root, ignore_errors=True)
    root.mkdir(exist_ok=True)
    for index in range(count):
        write(root / f"a{index}")
    time.sleep(3)
    watch = Watch(os.path.realpath(root))
    time.sleep(1.5)
    watch.lines.clear()
    for index in range(count):
        os.rename(root / f"a{index}", root / f"b{index}")
        if index % 3 == 0:
            write(root / f"b{index}")
        if index % 5 == 0:
            write(root / f"a{index}")
    time.sleep(3)
    watch.stop()
    first = {}
    order = {"source first": 0, "destination first": 0, "one missing": 0}
    for position, (_, _, file, flags, path) in enumerate(watch.lines):
        if b"renamed" in flags:
            first.setdefault((file, os.path.basename(path)[:1]), position)
    for file in {file for file, _ in first}:
        source, destination = first.get((file, b"a")), first.get((file, b"b"))
        if source is None or destination is None:
            order["one missing"] += 1
        else:
            order["source first" if source < destination else "destination first"] += 1
    print(f"\n{count} renames at once: {order}")


def main():
    disks = [("APFS", None), ("HFS+", "HFS+"), ("APFS, case matters", "Case-sensitive APFS"), ("exFAT", "ExFAT")]
    for name, kind in disks:
        print(f"\n\n=== {name} ===")
        base = Path("/tmp/renames")
        shutil.rmtree(base, ignore_errors=True)
        base.mkdir()
        if kind:
            image = "/tmp/renames.dmg"
            subprocess.run(["hdiutil", "create", "-quiet", "-ov", "-size", "100m", "-fs", kind, "-volname", "renames",
                            image], check=True)
            subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-mountpoint", str(base), image], check=True)
            time.sleep(2)
        try:
            cases(base)
            busy(base)
        except Exception as error:
            print(f"stopped: {error!r}")
        if kind:
            subprocess.run(["hdiutil", "detach", "-quiet", "-force", str(base)])


main()

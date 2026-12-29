"""What an ordinary user can do with fanotify, next to inotify. Usage: unprivileged.py DIRECTORY..."""
import ctypes, os, select, struct, subprocess, sys, time

c = ctypes.CDLL(None, use_errno=True)
c.fanotify_mark.argtypes = [ctypes.c_int, ctypes.c_uint, ctypes.c_uint64, ctypes.c_int, ctypes.c_char_p]
c.name_to_handle_at.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_int]
c.open_by_handle_at.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int]
ONDIR, CHILD = 0x40000000, 0x08000000
NAMES = [(0x100, "create"), (0x200, "delete"), (0x10000000, "rename"), (2, "modify"), (4, "attrib"), (0x4000, "OVERFLOW"), (ONDIR, "dir")]
MASK = 0x100 | 0x200 | 0x10000000 | 2 | 4 | ONDIR


def why():
    return os.strerror(ctypes.get_errno())


def handle(path):
    """The handle of a directory, which doesn't need privileges to ask for."""
    buffer = ctypes.create_string_buffer(struct.pack("<Ii", 128, 0) + bytes(128))
    if c.name_to_handle_at(-100, os.fsencode(path), buffer, ctypes.byref(ctypes.c_int()), 0x200):  # AT_HANDLE_FID
        return None
    size, kind = struct.unpack_from("<Ii", buffer.raw)
    return struct.pack("<i", kind) + buffer.raw[8 : 8 + size]


class Fan:
    def __init__(self):
        # CLOEXEC, NONBLOCK, and all of REPORT_FID, DIR_FID, NAME, TARGET_FID
        self.fd = c.fanotify_init(0x3 | 0x200 | 0x400 | 0x800 | 0x1000, 0)
        self.error = why() if self.fd < 0 else None
        self.paths = {}

    def mark(self, path, how=0, child=CHILD):
        if c.fanotify_mark(self.fd, 1 | how, MASK | child, -100, os.fsencode(path)):
            return why()
        self.paths[handle(path)] = path

    def read(self, wait=0.3):
        found = []
        while select.select([self.fd], [], [], wait)[0]:
            data, at = os.read(self.fd, 1 << 18), 0
            while at < len(data):
                length, _, _, header, mask, _, _ = struct.unpack_from("<IBBHQii", data, at)
                parts, info = [], at + header
                while info < at + length:
                    kind, _, size = struct.unpack_from("<BBH", data, info)
                    count, type_ = struct.unpack_from("<Ii", data, info + 12)
                    key = struct.pack("<i", type_) + data[info + 20 : info + 20 + count]
                    name = data[info + 20 + count : info + size].split(b"\0")[0].decode()
                    label = {1: "item", 2: "in", 3: "in", 10: "from", 12: "to"}[kind]
                    parts.append(f"{label} {self.paths.get(key, 'unknown')} {name}".strip())
                    info += size
                found.append(("+".join(n for bit, n in NAMES if mask & bit), parts))
                at += length
        return found


class Ino:
    def __init__(self):
        self.fd = c.inotify_init1(0x80800)

    def mark(self, path):
        return why() if c.inotify_add_watch(self.fd, os.fsencode(path), 0x3C6) < 0 else None

    def read(self, wait=0.3):
        names = [(0x40, "from"), (0x80, "to"), (0x100, "create"), (0x200, "delete"), (2, "modify"), (4, "attrib")]
        found = []
        while select.select([self.fd], [], [], wait)[0]:
            data, at = os.read(self.fd, 1 << 18), 0
            while at < len(data):
                watch, mask, _, size = struct.unpack_from("<iIII", data, at)
                name = data[at + 16 : at + 16 + size].split(b"\0")[0].decode()
                found.append(("+".join(n for bit, n in names if mask & bit), [f"watch {watch} {name}"]))
                at += 16 + size
        return found


def slab():
    return int(next(line for line in open("/proc/meminfo") if line.startswith("Slab")).split()[1])


def write(path):
    return lambda: open(path, "w").write("x")


def move(x, y):
    return lambda: os.rename(x, y)


print("user", os.getuid(), "| kernel", os.uname().release)
for number, base in enumerate(sys.argv[1:]):
    kind = subprocess.run(["stat", "-f", "-c", "%T", base], capture_output=True, text=True).stdout.strip()
    fan = Fan()
    print(f"\n{base} ({kind}): init: {fan.error or 'ok'}, a directory: {fan.mark(base) or 'ok'}, "
          f"the filesystem: {fan.mark(base, 0x100, 0) or 'ok'}", flush=True)
    if number or fan.error:
        continue
    back = os.getcwd()
    os.chdir(base)
    os.mkdir("a"), os.mkdir("b")
    fan, ino = Fan(), Ino()
    for watch in (fan, ino):
        for each in (".", "a", "b"):
            watch.mark(each)

    def both(label, *steps):
        fan.read(0.05), ino.read(0.05)
        for step in steps:
            step()
        print(f" {label}")
        for name, watch in (("fanotify", fan), ("inotify", ino)):
            print(f"  {name}: " + ("; ".join(f"{kind}: {', '.join(parts)}" for kind, parts in watch.read()) or "nothing"), flush=True)

    both("a file made and written", write("a/f"))
    both("a file moved between directories", move("a/f", "b/g"))
    os.mkdir("a/sub"), fan.mark("a/sub"), ino.mark("a/sub")
    both("a watched directory moved", move("a/sub", "b/sub"))
    write("a/x")(), write("a/y")()
    both("two files moved to the same name at once", move("a/x", "b/n"), move("a/y", "b/n"))
    both("made and removed at once, three times", *[write("a/t"), lambda: os.unlink("a/t")] * 3)
    raw = ctypes.create_string_buffer(struct.pack("<Ii", 128, 0) + bytes(128))
    c.name_to_handle_at(-100, b"a", raw, ctypes.byref(ctypes.c_int()), 0)
    got = c.open_by_handle_at(os.open("a", os.O_RDONLY), raw, os.O_PATH)
    print(" turning a handle into a path:", "ok" if got >= 0 else why())
    os.mkdir("many")
    count = 20000
    for index in range(count):
        os.mkdir(f"many/{index}")
    for name, make in [("fanotify", Fan), ("inotify", Ino)] * 2:
        watch = make()
        before, start, failed = slab(), time.monotonic(), ""
        for index in range(count):
            path = os.fsencode(f"many/{index}")
            bad = c.fanotify_mark(watch.fd, 1, MASK | CHILD, -100, path) if name == "fanotify" else c.inotify_add_watch(watch.fd, path, 0x3C6) < 0
            if bad:
                failed = f"stopped at {index}: {why()}"
                break
        took = time.monotonic() - start
        time.sleep(0.5)
        print(f" {count} directories with {name}: {(slab() - before) * 1024 / count:.0f} bytes each, {took * 1e6 / count:.1f} us each {failed}", flush=True)
        os.close(watch.fd)
        time.sleep(1.5)
    os.chdir(back)

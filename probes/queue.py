"""How much kernel memory a full queue takes, when nobody reads it. As root: queue.py DIRECTORY"""
import ctypes, os, sys, time
c = ctypes.CDLL(None, use_errno=True)
c.fanotify_mark.argtypes = [ctypes.c_int, ctypes.c_uint, ctypes.c_uint64, ctypes.c_int, ctypes.c_char_p]
base = os.path.realpath(sys.argv[1]) + "/queue"
os.makedirs(base, exist_ok=True)


def slab():
    for _ in range(3):
        os.sync(); open("/proc/sys/vm/drop_caches", "w").write("3"); time.sleep(0.3)
    return next(int(line.split()[1]) for line in open("/proc/meminfo") if line.startswith("Slab:"))


def fill():
    for i in range(9000):
        name = f"{base}/a-file-with-a-name-{i}"
        os.close(os.open(name, os.O_CREAT | os.O_WRONLY)); os.unlink(name)


for kind in ("inotify", "fanotify"):
    if kind == "inotify":
        fd = c.inotify_init1(0x80800); c.inotify_add_watch(fd, base.encode(), 0x300)
    else:
        fd = c.fanotify_init(0x3 | 0x200 | 0x400 | 0x800 | 0x1000, 0)
        c.fanotify_mark(fd, 1 | 0x100, 0x300, -100, base.encode())
    fill(); before = slab(); os.close(fd); after = slab()
    print(f"{kind}: {before - after} KB in a queue of 16,384 at most")

"""What a process without privileges can do with a fanotify descriptor that root opened, and what a helper
needs to keep. Run as root: split.py DIRECTORY"""
import ctypes, os, struct, sys, time

c = ctypes.CDLL(None, use_errno=True)
c.fanotify_mark.argtypes = [ctypes.c_int, ctypes.c_uint, ctypes.c_uint64, ctypes.c_int, ctypes.c_char_p]
c.name_to_handle_at.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_char_p, ctypes.c_void_p, ctypes.c_int]
c.open_by_handle_at.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int]
c.capset.argtypes = [ctypes.c_char_p, ctypes.c_char_p]
SYS_ADMIN, DAC_READ_SEARCH = 1 << 21, 1 << 2
MASK = 0x100 | 0x200 | 0x10000000 | 2 | 0x40000000
base = os.path.realpath(sys.argv[1])


def result(value):
    return "works" if value >= 0 else os.strerror(ctypes.get_errno())


def names(fan):
    data, at, found = os.read(fan, 1 << 16), 0, []
    while at < len(data):
        length, _, _, _, mask, _, pid = struct.unpack_from("<IBBHQii", data, at)
        size = struct.unpack_from("<I", data, at + 24 + 12)[0]
        found.append((data[at + 24 + 20 + size : at + length].split(b"\0")[0].decode(), f"pid {pid}"))
        at += length
    return found


def as_user(keep):
    c.prctl(8, 1, 0, 0, 0)  # keep capabilities
    os.setgroups([])
    os.setresgid(65534, 65534, 65534)
    os.setresuid(65534, 65534, 65534)
    if c.capset(struct.pack("<Ii", 0x20080522, 0), struct.pack("<6I", keep, keep, 0, 0, 0, 0)):
        print("capset:", result(-1))


def attempt(title, keep, stay_root=False):
    fan = c.fanotify_init(0x3 | 0x200 | 0x400 | 0x800, 0)
    print(f"\n{title}\n  root marks the filesystem:", result(c.fanotify_mark(fan, 1 | 0x100, MASK, -100, base.encode())))
    handle = ctypes.create_string_buffer(struct.pack("<Ii", 128, 0) + bytes(128))
    c.name_to_handle_at(-100, (base + "/secret").encode(), handle, ctypes.byref(ctypes.c_int()), 0)
    mount = os.open(base, os.O_RDONLY)
    sys.stdout.flush()
    if (child := os.fork()) == 0:
        as_user(keep)
        time.sleep(0.3)
        try:
            print("  reads events:", names(fan))
        except OSError as error:
            print("  reads events:", error)
        try:
            os.listdir(base + "/secret")
            print("  lists the other user's directory: works")
        except OSError as error:
            print("  lists the other user's directory:", error.strerror)
        print("  opens it by handle:", result(c.open_by_handle_at(mount, handle, os.O_RDONLY | os.O_DIRECTORY)))
        print("  marks a directory:", result(c.fanotify_mark(fan, 1, MASK, -100, b"/tmp")))
        print("  marks a filesystem:", result(c.fanotify_mark(fan, 1 | 0x100, MASK, -100, b"/dev/shm")))
        print("  removes the mark:", result(c.fanotify_mark(fan, 2 | 0x100, MASK, -100, base.encode())))
        sys.stdout.flush()
        os._exit(0)
    time.sleep(0.1)
    open(base + "/secret/private-name", "w").close()
    os.unlink(base + "/secret/private-name")
    os.waitpid(child, 0)
    os.close(fan)


os.makedirs(base + "/secret", exist_ok=True)
os.chmod(base + "/secret", 0o700)
print("kernel", os.uname().release)
attempt("Without any capability", 0)
attempt("With CAP_DAC_READ_SEARCH", DAC_READ_SEARCH)
attempt("With CAP_SYS_ADMIN", SYS_ADMIN)

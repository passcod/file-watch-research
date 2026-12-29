"""Reads the NTFS change journal, to see what works without administrator rights.

Usage: usn.py DIRECTORY    (writes to standard output)
"""
import ctypes, os, struct, sys, time
from ctypes import wintypes as w

k = ctypes.WinDLL("kernel32", use_last_error=True)
k.CreateFileW.restype = w.HANDLE
k.CreateFileW.argtypes = [w.LPCWSTR, w.DWORD, w.DWORD, w.LPVOID, w.DWORD, w.DWORD, w.HANDLE]
k.DeviceIoControl.argtypes = [w.HANDLE, w.DWORD, w.LPVOID, w.DWORD, w.LPVOID, w.DWORD, ctypes.POINTER(w.DWORD), w.LPVOID]
k.OpenFileById.restype = w.HANDLE
k.OpenFileById.argtypes = [w.HANDLE, w.LPVOID, w.DWORD, w.DWORD, w.LPVOID, w.DWORD]
k.GetFinalPathNameByHandleW.argtypes = [w.HANDLE, w.LPWSTR, w.DWORD, w.DWORD]
BAD = w.HANDLE(-1).value
QUERY, READ, UNPRIVILEGED = 0x900F4, 0x900BB, 0x903AB


def error():
    code = ctypes.get_last_error()
    return f"{code} {ctypes.FormatError(code).strip()}"


def open_(path, access):
    handle = k.CreateFileW(path, access, 7, None, 3, 0x02000000, None)
    return None if handle == BAD else handle


def control(handle, code, data=b"", size=1 << 20):
    out = ctypes.create_string_buffer(size)
    got = w.DWORD()
    if not k.DeviceIoControl(handle, code, data, len(data), out, size, ctypes.byref(got), None):
        return None
    return out.raw[: got.value]


def path_of(volume, file):
    data = struct.pack("<IIQQ", 24, 0, file, 0)
    handle = k.OpenFileById(volume, data, 0, 7, None, 0x02000000)
    if handle == BAD:
        return f"?{ctypes.get_last_error()}"
    text = ctypes.create_unicode_buffer(1024)
    k.GetFinalPathNameByHandleW(handle, text, 1024, 0)
    k.CloseHandle(handle)
    return text.value


def records(volume, code, start, journal):
    """Everything since `start`. Returns the records, and where to go on."""
    found = []
    while True:
        # StartUsn, ReasonMask, ReturnOnlyOnClose, Timeout, BytesToWaitFor, UsnJournalID
        data = control(volume, code, struct.pack("<qIIQQQ", start, 0xFFFFFFFF, 0, 0, 0, journal))
        if data is None:
            return error(), start
        start = struct.unpack_from("<q", data)[0]
        at = 8
        if len(data) <= 8:
            return found, start
        while at < len(data):
            length, major, _, file, parent, usn, _, reason, _, _, _, size, offset = struct.unpack_from("<IHHQQqqIIIIHH", data, at)
            found.append((reason, file, parent, data[at + offset : at + offset + size].decode("utf-16-le", "replace")))
            at += length


def main():
    directory = os.path.abspath(sys.argv[1])
    drive = os.path.splitdrive(directory)[0]
    print("user:", os.environ.get("USERNAME"), "| administrator:", bool(ctypes.windll.shell32.IsUserAnAdmin()))
    working = None
    for name in (rf"\\.\{drive}", rf"\\?\{drive}" + "\\"):
        for access, label in [(0x80000000, "GENERIC_READ"), (0x20 | 0x100000, "FILE_TRAVERSE"), (0x80, "FILE_READ_ATTRIBUTES"), (0, "nothing")]:
            volume = open_(name, access)
            if not volume:
                print(f"{name} with {label}: open: {error()}")
                continue
            query = control(volume, QUERY)
            line = f"{name} with {label}: open: ok; query: " + ("ok" if query else error())
            if query:
                journal, first, following = struct.unpack_from("<Qqq", query)
                for code, what in [(READ, "read"), (UNPRIVILEGED, "unprivileged read")]:
                    result, _ = records(volume, code, following, journal)
                    line += f"; {what}: " + (result if isinstance(result, str) else "ok")
                    if not isinstance(result, str) and (working is None or code == UNPRIVILEGED):
                        working = (volume, code, what, journal, following, first, label)
            print(line)
    if not working:
        print("no way in")
        return
    volume, code, what, journal, start, first, label = working
    print(f"\nusing: {what}, {label}. The journal goes back {(start - first) / 1e6:.0f} MB")

    # What happens while nobody watches.
    _, start = records(volume, code, start, journal)
    os.makedirs(directory + r"\d\e", exist_ok=True)
    for index in range(200):
        with open(rf"{directory}\d\e\f{index}", "w") as file:
            file.write("x")
    for index in range(0, 200, 2):
        os.rename(rf"{directory}\d\e\f{index}", rf"{directory}\d\e\g{index}")
    for index in range(1, 200, 4):
        os.remove(rf"{directory}\d\e\f{index}")
    os.rename(directory + r"\d", directory + r"\moved")
    before = time.perf_counter()
    found, _ = records(volume, code, start, journal)
    if isinstance(found, str):
        print("reading:", found)
        return
    took = 1000 * (time.perf_counter() - before)
    print("records without a name:", sum(not name for *_, name in found))
    ids = {file for _, file, _, _ in found}
    here = {(os.stat(os.path.join(top, name)).st_ino, os.path.join(top, name))
            for top, dirs, files in os.walk(directory) for name in dirs + files}
    print(f"by ID: {sum(file in ids for file, _ in here)} of {len(here)} that are there now have a record")
    before = time.perf_counter()
    paths = {file: path_of(volume, file) for file in ids}
    took = 1000 * (time.perf_counter() - before)
    inside = sum(path.lower().endswith(tuple(name.lower()[2:] for _, name in here)) for path in paths.values())
    gone = sum(path.startswith("?") for path in paths.values())
    print(f"looking up {len(ids)} IDs: {took:.0f} ms, {inside} are in the directory, {gone} can't be opened",
          sorted({path for path in paths.values() if path.startswith("?")}))
    flags = 0
    for reason, *_ in found:
        flags |= reason
    print(f"all reasons together: {flags:#x} (0x100 created, 0x200 removed, 0x1000 and 0x2000 renamed)")
    created = {name for reason, _, _, name in found if reason & 0x100}
    new = {name for reason, _, _, name in found if reason & 0x2000}
    removed = {name for reason, _, _, name in found if reason & 0x200}
    print(f"{len(found)} records in {took:.1f} ms")
    print(f"created: {sum(f'f{i}' in created for i in range(200))} of 200, "
          f"renamed: {sum(f'g{i}' in new for i in range(0, 200, 2))} of 100, "
          f"removed: {sum(f'f{i}' in removed for i in range(1, 200, 4))} of 50, directory: {'moved' in new}")
    parents = {parent for reason, _, parent, name in found if name.startswith("g")}
    print("directory of the renamed files, by ID:", [path_of(volume, parent) for parent in parents])
    print("names from elsewhere:", len({name for *_, name in found} - created - new - removed - {"moved", "d", "e"}))


main()

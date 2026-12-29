"""Hearing about changes that are made on the server of a network disk. Usage: relay.py SERVER_DIR MOUNT nfs|smb"""
import fcntl, os, struct, sys, threading, time
from pathlib import Path

server, mount, kind = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3]


def journal(name, reopen):
    """The server's side appends to one file, and this side polls it."""
    log = server / f"journal-{kind}-{reopen}"
    log.write_text("")
    there = mount / log.name
    limit = time.monotonic() + 90
    while not there.exists() and time.monotonic() < limit:
        time.sleep(0.1)
    sent, got, stop = {}, {}, threading.Event()

    def follow():
        file, at, rest = open(there, "rb", buffering=0), 0, b""
        while not stop.is_set():
            if reopen:
                file.close()
                file = open(there, "rb", buffering=0)
            file.seek(at)
            data = file.read(1 << 16)
            at += len(data)
            *lines, rest = (rest + data).split(b"\n")
            for line in lines:
                got[line.decode()] = time.monotonic()
            time.sleep(0.02)

    thread = threading.Thread(target=follow)
    thread.start()
    with open(log, "a", buffering=1) as out:
        for index in range(100):
            sent[str(index)] = time.monotonic()
            out.write(f"{index}\n")
            time.sleep(0.05)
        time.sleep(8)
    stop.set(), thread.join()
    late = sorted(got[key] - sent[key] for key in sent if key in got)
    print(f"{kind}, {name}: {len(late)} of 100 lines came"
          + (f", median {late[len(late) // 2] * 1e3:.0f} ms, worst {late[-1] * 1e3:.0f} ms" if late else "")
          + f", in order: {list(got) == [key for key in sent if key in got]}")


def smb_notify():
    """Asks the server through the SMB client of Linux. Each call waits for the next change."""
    root = server / "notify"
    (root / "deep/er").mkdir(parents=True, exist_ok=True)
    fd = os.open(mount / "notify", os.O_RDONLY | os.O_DIRECTORY)
    found, errors = [], []

    def listen():
        while True:
            # smb3_notify_info, packed: completion_filter, watch_tree, data_len, data
            buffer = bytearray(struct.pack("<I?I", 0xFFF, True, 4096) + bytes(4096))
            try:
                fcntl.ioctl(fd, 0xC009CF0B, buffer)
            except OSError as error:
                errors.append(str(error))
                return
            size, at, now = struct.unpack_from("<I", buffer, 5)[0], 9, time.monotonic()
            if not size:
                found.append((now, 0, ""))
            while size:
                step, action, length = struct.unpack_from("<III", buffer, at)
                found.append((now, action, buffer[at + 12 : at + 12 + length].decode("utf-16-le")))
                if not step:
                    break
                at += step

    threading.Thread(target=listen, daemon=True).start()
    time.sleep(1)
    names = ["?", "added", "removed", "modified", "renamed from", "renamed to"]
    for label, act in [("write deep/er/file", lambda: (root / "deep/er/file").write_text("x")),
                       ("rename it", lambda: os.rename(root / "deep/er/file", root / "deep/moved")),
                       ("remove it", lambda: (root / "deep/moved").unlink())]:
        found.clear()
        start = time.monotonic()
        act()
        time.sleep(1.5)
        print(f"  {label}: " + ("; ".join(f"{names[action] if action < 6 else action} {path} ({(at - start) * 1e3:.0f} ms)" for at, action, path in found) or "nothing"))

    def heard(name, pause):
        found.clear()
        for index in range(100):
            (root / f"{name}{index}").write_text("x")
            time.sleep(pause)
        time.sleep(2)
        return sum(any(path == f"{name}{index}" for *_, path in found) for index in range(100))

    print(f"  files heard of: {heard('slow', 0.05)} of 100 made 50 ms apart, {heard('fast', 0)} of 100 made at once. Errors: {errors[:1]}")


journal("one file, kept open", False)
journal("one file, opened for each look", True)
if kind == "smb":
    print("smb, asking the server:")
    smb_notify()

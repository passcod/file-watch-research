"""Probes for whole-filesystem fanotify, and for mounts that don't pass events on. Needs root.

Usage: linux.py ./fan ./ino
"""
import os, shutil, subprocess, sys, time
from pathlib import Path

FAN, INO = map(os.path.abspath, sys.argv[1:3])
os.chdir("/tmp")
WORK = Path("/tmp/probes")


def sh(command, check=True):
    done = subprocess.run(command, shell=True, capture_output=True, text=True)
    if check and done.returncode:
        raise RuntimeError(f"{command}: {(done.stderr or done.stdout).strip()[-300:]}")
    return done.stdout.strip()


def section(name):
    print(f"\n=== {name} ===", flush=True)


class Watch:
    def __init__(self, *command):
        self.process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
        self.first = self.process.stdout.readline().strip()

    def end(self, directory):
        """What came until the file `end` was made in `directory`."""
        (directory / "end").unlink(missing_ok=True)
        (directory / "end").write_text("")
        try:
            out, _ = self.process.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            out, _ = self.process.communicate()
        return [line.split("\t") for line in out.splitlines()]


def fan_on(name, directory, kind="filesystem"):
    """Creates nested directories and files at once, and counts what fanotify has."""
    watch = Watch(FAN, str(directory), kind)
    if watch.first != "ready":
        print(f"{name}: {watch.first}")
        return
    rounds = 500
    for index in range(rounds):
        deep = directory / f"d{index}" / "e"
        deep.mkdir(parents=True)
        (deep / f"file{index}").write_text("x")
    events = watch.end(directory)
    created = {event[-1] for event in events if event[0].startswith("create")}
    files = sum(f"file{index}" in created for index in range(rounds))
    paths = [event[1] for event in events if len(event) > 1]
    lost = sorted({path for path in paths if path.startswith("?")})
    right = sum(event[1].startswith(str(directory)) for event in events if len(event) > 1)
    print(f"{name}: {files} of {rounds} files in new directories, path right for {right} of {len(paths)} events"
          + (f", errors {lost}" if lost else ""))


def fanotify():
    section("whole-filesystem fanotify")
    print(os.uname().release, "|", sh("nproc"), "cores")
    for kind, make in [("ext4", "mkfs.ext4 -q -N 200000"), ("btrfs", "mkfs.btrfs -q"), ("xfs", "mkfs.xfs -q")]:
        image, mount = f"/tmp/{kind}.img", WORK / kind
        try:
            mount.mkdir()
            sh(f"truncate -s 1200M {image} && {make} {image} && mount -o loop {image} {mount}")
            fan_on(kind, mount)
            if kind == "btrfs":
                sh(f"btrfs subvolume create {mount}/sub")
                fan_on("btrfs, marking a subvolume", mount / "sub")
        except RuntimeError as error:
            print(f"{kind}: {error}")
    tmpfs = WORK / "tmpfs"
    tmpfs.mkdir()
    sh(f"mount -t tmpfs none {tmpfs}")
    fan_on("tmpfs", tmpfs)
    base = WORK / "ext4"
    for name, options in [("overlayfs", ""), ("overlayfs with nfs_export", ",index=on,nfs_export=on")]:
        over = WORK / name.replace(" ", "-")
        for each in ("lower", "upper", "work"):
            (base / f"{over.name}-{each}").mkdir()
        over.mkdir()
        try:
            b = base / over.name
            sh(f"mount -t overlay overlay -o lowerdir={b}-lower,upperdir={b}-upper,workdir={b}-work{options} {over}")
            fan_on(name, over)
        except RuntimeError as error:
            print(f"{name}: {error}")

    section("what a rename looks like")
    watch = Watch(FAN, str(base))
    (base / "x").mkdir()
    (base / "x/file").write_text("")
    os.rename(base / "x", base / "y")
    (base / "y/file").write_text("changed")
    time.sleep(0.2)
    for event in watch.end(base):
        print("  ", " | ".join(event))

    section("time to begin, 50,000 directories")
    big = base / "big"
    for index in range(50_000):
        os.makedirs(big / str(index // 250) / str(index), exist_ok=True)
    for name, command in [("fanotify", [FAN, str(big)]), ("inotify", [INO, str(big)])]:
        start = time.monotonic()
        watch = Watch(*command)
        print(f"{name}: {watch.first}, {1000 * (time.monotonic() - start):.0f} ms")
        watch.process.kill()

    section("noise: changes elsewhere on the filesystem")
    (base / "watched").mkdir()
    (base / "other").mkdir()
    watch = Watch(FAN, str(base / "watched"))
    for index in range(20_000):
        (base / "other" / str(index)).write_text("x")
    (base / "watched/one").write_text("x")
    events = watch.end(base / "watched")
    outside = sum("/other" in event[1] for event in events if len(event) > 1)
    print(f"{len(events)} events for one file, {outside} from elsewhere, "
          f"{sum(event[0] == 'OVERFLOW' for event in events)} overflows")

    section("fanotify without privileges, in a user namespace")
    script = f"mkdir -p /tmp/ns && mount -t tmpfs none /tmp/ns && (sleep 1; touch /tmp/ns/end) & {FAN} /tmp/ns"
    print(sh(f"su nobody -s /bin/bash -c \"unshare -Urm bash -c 'mount -t tmpfs none /mnt && (sleep 1; touch /mnt/end) & "
             f"sleep 0.3; {FAN} /mnt' 2>&1\"", check=False))


def mounts():
    section("mounts: are changes from the other side reported?")
    here = WORK / "source"
    here.mkdir()
    cases = []

    def add(name, setup, inside, outside):
        try:
            Path(inside).mkdir(exist_ok=True)
            sh(setup)
            cases.append((name, Path(inside), Path(outside)))
        except (RuntimeError, OSError) as error:
            print(f"{name}: {error}")

    add("bind mount", f"mount --bind {here} {WORK}/bind", WORK / "bind", here)
    add("FUSE (bindfs)", f"bindfs {here} {WORK}/fuse", WORK / "fuse", here)
    add("NFS", f"exportfs -o rw,no_root_squash,insecure,fsid=7 127.0.0.1:{here} && "
        f"mount -t nfs -o vers=4 127.0.0.1:{here} {WORK}/nfs", WORK / "nfs", here)
    add("SMB", f"mount -t cifs //127.0.0.1/probe {WORK}/smb -o user=root,pass=x,vers=3.1.1", WORK / "smb", here)
    add("9p", f"(diod -f -n -e {here} -l 127.0.0.1:5640 >/dev/null 2>&1 &) ; sleep 1; "
        f"mount -t 9p -o trans=tcp,port=5640,aname={here},version=9p2000.L 127.0.0.1 {WORK}/9p", WORK / "9p", here)
    lower, upper = WORK / "low", WORK / "up"
    for each in (lower, upper, WORK / "wk"):
        each.mkdir()
    add("overlayfs, lower layer", f"mount -t overlay overlay -o lowerdir={lower},upperdir={upper},workdir={WORK}/wk "
        f"{WORK}/over", WORK / "over", lower)
    for name, inside, outside in cases:
        kind = sh(f"stat -f -c '%T (0x%t)' {inside}")
        results = []
        for side, directory in [("from inside", inside), ("from the other side", outside)]:
            sub = f"dir-{side.split()[-1]}-{name.split()[0].strip(',()')}"
            (outside / sub).mkdir()
            time.sleep(3.5 if name in ("NFS", "SMB") else 0.1)
            (inside / sub).stat()
            watch = Watch(INO, str(inside / sub))
            (directory / sub / "new").write_text("x")
            time.sleep(0.5)
            watch.process.kill()
            out, _ = watch.process.communicate()
            results.append(f"{side}: {'yes' if 'new' in out else 'NO'}")
        print(f"{name}: {', '.join(results)}. statfs: {kind}")


sh(f"umount -R {WORK}/* 2>/dev/null; rm -rf {WORK}", check=False)
WORK.mkdir()
for part in (fanotify, mounts):
    try:
        part()
    except Exception as error:
        print(f"stopped: {error!r}")

"""Whether FSEvents can tell later what happened while nobody watched. Usage: history.py ../fsevents-flags/flags"""
import os, random, shutil, subprocess, sys, time
from pathlib import Path

FLAGS = sys.argv[1]
ROOT = Path(os.path.realpath("/tmp")) / "history"


def tree():
    return {str(Path(top, name).relative_to(ROOT)) for top, dirs, files in os.walk(ROOT) for name in dirs + files}


def act(random_, count):
    """Random operations. Returns the paths that were written to."""
    for index in range(count):
        paths = sorted(tree())
        directories = [ROOT] + [ROOT / path for path in paths if (ROOT / path).is_dir()]
        new = random_.choice(directories) / f"n{random_.randrange(40)}"
        kind = random_.choice(["mkdir", "write", "write", "write", "rename", "remove"])
        try:
            if kind == "mkdir":
                new.mkdir()
            elif kind == "write":
                new.write_text(str(index))
            else:
                old = ROOT / random_.choice(paths)
                if kind == "rename":
                    os.rename(old, new)
                else:
                    shutil.rmtree(old) if old.is_dir() else old.unlink()
        except (OSError, IndexError):
            pass


def since(number):
    process = subprocess.Popen([FLAGS, "--since", str(number), str(ROOT)], stdout=subprocess.PIPE)
    assert process.stdout.readline() == b"ready\n"
    start = time.monotonic()
    lines = []
    while line := process.stdout.readline():
        parts = line.decode().rstrip("\n").split("\t", 4)
        if "history-done" in parts[3]:
            break
        lines.append(parts)
    took = time.monotonic() - start
    process.kill()
    return lines, took


def now():
    return int(subprocess.run([FLAGS, "--now"], capture_output=True, text=True).stdout)


bad = scans = 0
total = 0
for seed in range(40):
    random_ = random.Random(seed)
    shutil.rmtree(ROOT, ignore_errors=True)
    ROOT.mkdir()
    act(random_, 30)
    known = tree()
    stamps = {path: (ROOT / path).stat().st_mtime_ns for path in known if (ROOT / path).is_file()}
    time.sleep(0.5)
    token = now()
    act(random_, 30)
    time.sleep(0.5)
    lines, took = since(token)
    # Look at each path that has a notice, and read directories that appear.
    follow = set(known)
    touched = set()
    for *_, flags, path in lines:
        scans += "SCAN" in flags
        path = os.path.relpath(path, ROOT)
        if path == ".":
            continue
        touched.add(path)
        follow = {each for each in follow if each != path and not each.startswith(path + "/")}
        if (ROOT / path).exists():
            follow.add(path)
            for top, dirs, files in os.walk(ROOT / path):
                follow |= {str(Path(top, name).relative_to(ROOT)) for name in dirs + files}
    real = tree()
    wrong = follow != real
    unsaid = [path for path in real & known if path in stamps and (ROOT / path).is_file()
              and (ROOT / path).stat().st_mtime_ns != stamps[path]
              and not any(path == each or path.startswith(each + "/") for each in touched)]
    bad += wrong or bool(unsaid)
    total += len(lines)
    if (wrong or unsaid) and bad <= 3:
        print(f"seed {seed}: missing {sorted(real - follow)[:5]}, left over {sorted(follow - real)[:5]}, writes not told {unsaid[:5]}")
print(f"40 runs: {bad} wrong, {total} notices, {scans} scan notices, the last took {1000 * took:.0f} ms")

shutil.rmtree(ROOT, ignore_errors=True)
ROOT.mkdir()
token = now()
for index in range(20_000):
    (ROOT / f"{index % 100}").mkdir(exist_ok=True)
    (ROOT / f"{index % 100}" / str(index)).write_text("x")
time.sleep(2)
lines, took = since(token)
files = {line[4] for line in lines}
print(f"20,000 new files: {sum(str(ROOT / str(i % 100) / str(i)) in files for i in range(20_000))} told, "
      f"{sum('SCAN' in line[3] for line in lines)} scan notices, {1000 * took:.0f} ms")
lines, took = since(1)
print(f"since event 1: {len(lines)} notices for this directory, flags of the first: {lines[0][3] if lines else '-'}, {1000 * took:.0f} ms")

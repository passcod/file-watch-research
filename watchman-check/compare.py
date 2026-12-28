"""Compares Watchexec's own watching with its Watchman backend, on a large tree.

usage: compare.py path/to/watchexec   (built with --features watchman)
"""

import os, random, select, shutil, signal, statistics, subprocess, sys, time

W = os.path.abspath(sys.argv[1])
R = os.path.join(os.environ.get("TMPDIR", "/tmp"), "watchman-compare")
OUT, IGNORED, FILES = 2000, 18000, 5


def tree():
    shutil.rmtree(R, ignore_errors=True)
    for name, count in ("src", OUT), ("target", IGNORED):
        for i in range(count):
            d = f"{R}/{name}/{i // 100}/{i}"
            os.makedirs(d)
            for f in range(FILES):
                open(f"{d}/f{f}", "w").close()


def memory(pid):
    for line in open(f"/proc/{pid}/status"):
        if line.startswith("VmRSS"):
            return int(line.split()[1]) // 1024


def server():
    out = subprocess.run(["watchman", "--no-spawn", "get-pid"], capture_output=True, text=True).stdout
    import json
    return json.loads(out).get("pid") if out.strip().startswith("{") else None


class Run:
    def __init__(self, *args):
        self.start = time.monotonic()
        self.process = subprocess.Popen(
            [W, *args, "--only-emit-events", "--emit-events-to=stdio", "--no-discover-ignore", "--debounce=1ms",
             "--project-origin", R, "-w", R],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
        os.set_blocking(self.process.stdout.fileno(), False)
        self.seen = b""

    def wait(self, name, limit):
        end = time.monotonic() + limit
        while time.monotonic() < end:
            if name.encode() in self.seen:
                return True
            if select.select([self.process.stdout], [], [], max(0, end - time.monotonic()))[0]:
                self.seen += self.process.stdout.read() or b""
        return name.encode() in self.seen

    def ready(self):
        """How long until a change is noticed."""
        n = 0
        while True:
            n += 1
            open(f"{R}/src/19/1999/probe{n}", "w").close()
            if self.wait("/probe", 0.08):  # Watchman waits for 20 ms of quiet
                return time.monotonic() - self.start

    def latency(self, count=100):
        times = []
        for n in range(count):
            name = f"late{random.randrange(10**9)}"
            t = time.monotonic()
            open(f"{R}/src/{n % 20}/{(n % 20) * 100 + n % 100}/{name}", "w").close()
            assert self.wait(name, 10)
            times.append((time.monotonic() - t) * 1000)
            time.sleep(0.03)
        return statistics.median(times), sorted(times)[int(count * 0.95)]

    def end(self):
        self.process.send_signal(signal.SIGINT)
        self.process.wait()


def measure(name, *args, cold=False):
    ready = []
    for _ in range(3):
        if cold:
            subprocess.run(["watchman", "shutdown-server"], capture_output=True)
            time.sleep(0.5)
        run = Run(*args)
        ready.append(run.ready())
        time.sleep(1)
        if len(ready) == 3:
            median, high = run.latency()
            own = memory(run.process.pid)
            pid = server() if "--watchman" in args else None
            print(f"{name:<34} {statistics.median(ready) * 1000:7.0f} ms  {median:5.1f} / {high:5.1f} ms  "
                  f"{own:4} MB  {memory(pid) if pid else 0:4} MB", flush=True)
        run.end()


tree()
subprocess.run(["watchman", "watch-del-all"], capture_output=True)
print(f"{'':<34} {'ready':>10}  {'latency 50/95%':>16}  {'memory':>7}  {'server':>7}")
measure("own")
measure("own, most of it ignored", "--ignore", "target/**", "--ignore", "target")
measure("Watchman, server not running", "--watchman", cold=True)
measure("Watchman, already watching", "--watchman")
subprocess.run(["watchman", "watch-del-all"], capture_output=True)
with open(f"{R}/.watchmanconfig", "w") as f:
    f.write('{"ignore_dirs": ["target"]}')
measure("the same, configured to ignore", "--watchman", cold=True)
measure("Watchman, ignoring and watching", "--watchman")
subprocess.run(["watchman", "watch-del-all"], capture_output=True)
shutil.rmtree(R)

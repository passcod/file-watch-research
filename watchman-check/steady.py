"""Writes to a file over and over, and checks when Watchexec first says something.

usage: steady.py path/to/watchexec   (built with --features watchman)
"""

import os, select, shutil, signal, subprocess, sys, time

W = os.path.abspath(sys.argv[1])
R = os.path.join(os.environ.get("TMPDIR", "/tmp"), "steady")

for gap in (5, 10, 15, 30):
    for backend in ([], ["--watchman"]):
        shutil.rmtree(R, ignore_errors=True)
        os.makedirs(R)
        p = subprocess.Popen(
            [W, *backend, "--only-emit-events", "--emit-events-to=stdio", "--no-discover-ignore",
             "--project-origin", R, "-w", R],
            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
        time.sleep(1.5)
        os.set_blocking(p.stdout.fileno(), False)
        p.stdout.read()

        def seen(wait):
            return select.select([p.stdout], [], [], wait)[0] and b"log" in (p.stdout.read() or b"")

        start = time.monotonic()
        first = None
        while time.monotonic() - start < 8 and first is None:
            with open(f"{R}/log", "a") as f:
                f.write("x")
            time.sleep(gap / 1000)
            if seen(0):
                first = time.monotonic() - start
        said = f"first event after {first * 1000:.0f} ms" if first else "nothing during 8 s"
        print(f"a write every {gap} ms, {'Watchman' if backend else 'own'}: {said}")
        p.send_signal(signal.SIGINT)
        p.wait()
        subprocess.run(["watchman", "watch-del", R], capture_output=True)
shutil.rmtree(R)

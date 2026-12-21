"""Start Telepad's window, measure it and take a picture.

    python scripts/try-window.py <telepad program> <folder for the results>

Needs `pip install psutil pillow`. The two hosts are made up. Ends with an
error when the window does not draw or does not end by itself afterwards.
"""

import pathlib
import subprocess
import sys
import time

import psutil
from PIL import ImageGrab

program, out = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2]).resolve()
out.mkdir(parents=True, exist_ok=True)
config = out / "config"
config.write_text("Host web-01\n  HostName 192.0.2.1\nHost db-01\n  HostName 192.0.2.2\n")
files = ["--config", str(config)]
for flag in ("db", "prefs", "history", "update-db"):
    files += [f"--{flag}", str(out / f"{flag}.db")]


def run(name, args, wait_for, idle):
    log = out / f"{name}.log"
    with log.open("wb") as f:
        p = psutil.Popen([str(program), *files, *args], stdout=f, stderr=subprocess.STDOUT)
    try:
        end = time.time() + 60
        while wait_for not in log.read_text(errors="replace"):
            if p.poll() is not None or time.time() > end:
                print(log.read_text(errors="replace"))
                sys.exit(f"{name}: no '{wait_for}' (exit code {p.poll()})")
            time.sleep(0.2)
        said = next(l for l in log.read_text(errors="replace").splitlines() if wait_for in l)
        line = f"{name}: {said}; {p.memory_info().rss >> 20} MB"
        if idle:
            time.sleep(3)
            a = p.cpu_times()
            time.sleep(10)
            b = p.cpu_times()
            used = b.user + b.system - a.user - a.system
            line += f"; idle {used:.2f} s CPU in 10 s"
        print(line)
        try:
            picture = ImageGrab.grab().convert("RGB")
        except Exception as e:  # no permission on some systems: the numbers still count
            print(f"no picture: {e}")
        else:
            picture.save(out / f"{name}.png")
            # Inside the window: its frame alone has colours too (a black
            # window under a title bar once passed).
            w, h = picture.size
            inside = picture.crop((w // 8, h // 8, w * 7 // 8, h * 7 // 8))
            if inside.getcolors(500) is not None:
                sys.exit(f"{name}: the window is blank")
        if p.poll() is not None:
            sys.exit(f"{name}: ended early with {p.returncode}")
    finally:
        if p.poll() is None:
            p.kill()
        p.wait()


run("hosts", [], "first frame after", True)

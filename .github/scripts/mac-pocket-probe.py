#!/usr/bin/env python3
"""Watches one macOS window for a long time and logs when its title bar effects change (diagnostic, not a gate).

Usage: mac-pocket-probe.py <window id> <output directory> <seconds> <job start epoch> <launch epoch> <boot epoch>
Every second it captures the window, reads the sidebar strip pixel (100, 20) and the sum of the red channel over the
subtitle region (x 246-272, y 27-41), and appends one CSV row. A frame is saved when either value changes, or when
any pixel of the window changes (capped). Every 10 s it appends the window server's log of the last 10 s.
"""
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

window, out, seconds, job_start, launch = sys.argv[1], Path(sys.argv[2]), int(sys.argv[3]), float(sys.argv[4]), float(sys.argv[5])
boot = float(sys.argv[6])
frames = out / "frames"
frames.mkdir(parents=True, exist_ok=True)
current = out / "current.png"
csv = (out / "samples.csv").open("w", buffering=1)
events = (out / "system-events.log").open("a", buffering=1)
csv.write("t_job,t_launch,t_boot,strip_r,strip_g,strip_b,subtitle_sum,changed_bbox,note\n")

predicate = 'process == "WindowServer" OR process == "Dock" OR process == "WallpaperAgent" OR subsystem CONTAINS "WindowServer"'
started = time.time()
previous = None
last_key = None
saved = 0
next_log = started


def save(frame, label):
    global saved
    if saved < 60:
        frame.save(frames / f"{int(time.time() - job_start):05d}-{label}.png")
        saved += 1


while time.time() - started < seconds:
    tick = time.time()
    if tick >= next_log:
        next_log = tick + 10
        events.write(f"=== t_job={int(tick - job_start)} t_launch={int(tick - launch)}\n")
        subprocess.run(["log", "show", "--last", "10s", "--predicate", predicate, "--style", "compact"], stdout=events, stderr=subprocess.STDOUT, timeout=30, check=False)
        events.write("--- assertions\n")
        subprocess.run(["pmset", "-g", "assertions"], stdout=events, stderr=subprocess.STDOUT, timeout=10, check=False)
    note = ""
    try:
        subprocess.run(["screencapture", "-x", "-o", "-l", window, str(current)], check=True, timeout=10)
        with Image.open(current) as image:
            frame = image.convert("RGB")
    except Exception as error:  # a failed capture is data too
        csv.write(f"{int(tick - job_start)},{int(tick - launch)},{int(tick - boot)},,,,,,capture-failed {type(error).__name__}\n")
        time.sleep(1)
        continue
    strip = frame.getpixel((100, 20))
    region = frame.crop((246, 27, 273, 42))
    subtitle = sum(pixel[0] for pixel in region.getdata())
    bbox = None
    if previous is not None and previous.size == frame.size:
        bbox = ImageChops.difference(frame, previous).getbbox()
    key = (strip, subtitle)
    if last_key is None:
        note = "first"
        save(frame, "first")
    elif key != last_key:
        note = "state-change"
        save(frame, f"state-{strip[0]}-{subtitle}")
    elif bbox is not None:
        note = "pixels-changed"
        save(frame, "pixels")
    last_key = key
    previous = frame
    csv.write(f"{int(tick - job_start)},{int(tick - launch)},{int(tick - boot)},{strip[0]},{strip[1]},{strip[2]},{subtitle},{bbox if bbox else ''},{note}\n")
    time.sleep(max(0, 1 - (time.time() - tick)))

save(previous, "last")
current.unlink(missing_ok=True)

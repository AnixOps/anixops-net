#!/usr/bin/env python3
"""Capture a macOS window only after three consecutive decoded frames agree."""
import shutil
import subprocess
import sys
import time
from datetime import datetime
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

output = Path(sys.argv[1])
args = sys.argv[2:]
diagnostics = output.parent / "capture-diagnostics" / output.stem
diagnostics.mkdir(parents=True, exist_ok=True)
previous_path = diagnostics / "previous.png"
current_path = diagnostics / "current.png"
changed_pairs = 0


def stamp(moment):
    return datetime.fromtimestamp(moment).strftime("%H:%M:%S.%f")[:-3]


def report_change(older, newer, bounds, attempt):
    """Diagnostics only: what changed between two frames. Saves both frames, 4x crops of the changed bounds and an
    amplified difference, and logs the size of the change. It never decides whether the capture passes."""
    shutil.copyfile(current_path, diagnostics / f"frame-{attempt:02d}.png")
    shutil.copyfile(previous_path, diagnostics / f"frame-{attempt - 1:02d}.png")
    left, top, right, bottom = bounds
    margin = 8
    box = (max(0, left - margin), max(0, top - margin), min(newer.width, right + margin), min(newer.height, bottom + margin))
    diff = ImageChops.difference(newer, older)
    inside = diff.crop(bounds).convert("RGB")
    extrema = inside.getextrema()
    mean = ImageStat.Stat(inside).mean
    red, green, blue = inside.split()
    histogram = ImageChops.lighter(ImageChops.lighter(red, green), blue).histogram()
    print(f"    delta inside {bounds}: per-channel max={[high for _, high in extrema]} "
          f"alpha max={diff.crop(bounds).getchannel(3).getextrema()[1]} mean={[round(value, 3) for value in mean]} "
          f"changed pixels={sum(histogram[1:])}/{inside.width * inside.height} "
          f"max-delta histogram(1,2-4,5-16,17+)={histogram[1]},{sum(histogram[2:5])},{sum(histogram[5:17])},{sum(histogram[17:])}", flush=True)
    scale = 4
    older_crop = older.crop(box).convert("RGB")
    newer_crop = newer.crop(box).convert("RGB")
    amplified = diff.crop(box).convert("RGB").point(lambda value: min(255, value * 24))
    sheet = Image.new("RGB", (older_crop.width * scale * 3 + 40, older_crop.height * scale), (255, 0, 255))
    for index, part in enumerate((older_crop, newer_crop, amplified)):
        sheet.paste(part.resize((part.width * scale, part.height * scale), Image.NEAREST), (index * (older_crop.width * scale + 20), 0))
    sheet.save(diagnostics / f"change-{attempt - 1:02d}-to-{attempt:02d}.png")


print(f"{output.name}: capture command: screencapture {' '.join(args)} <png> (window server composite by window number)", flush=True)
previous = None
same = 0
for attempt in range(1, 7):
    started = time.time()
    try:
        subprocess.run(["screencapture", *args, str(current_path)], check=True, timeout=10)
    except (subprocess.TimeoutExpired, subprocess.CalledProcessError) as error:
        print(f"{output.name}: capture {attempt} failed: {error}; frames: {diagnostics}", file=sys.stderr)
        sys.exit(1)
    finished = time.time()
    with Image.open(current_path) as image:
        frame = image.convert("RGBA")
    print(f"{output.name}: frame {attempt} captured {stamp(started)}..{stamp(finished)} size={frame.size}", flush=True)
    if previous is not None and frame.size == previous.size:
        diff = ImageChops.difference(frame, previous)
        bounds = diff.getbbox(alpha_only=False)
        print(f"{output.name}: frame {attempt}, changed bounds={bounds}", flush=True)
        if bounds is not None:
            changed_pairs += 1
            try:
                report_change(previous, frame, bounds, attempt)
            except Exception as error:  # noqa: BLE001 - diagnostics must not change the result
                print(f"    change report failed: {error}", flush=True)
        same = same + 1 if bounds is None else 0
        if same == 2:
            current_path.replace(output)
            previous_path.unlink(missing_ok=True)
            if changed_pairs == 0:
                diagnostics.rmdir()
            break
    elif previous is not None:
        print(f"{output.name}: frame {attempt}, size changed {previous.size} -> {frame.size}", flush=True)
        same = 0
    previous = frame
    if attempt < 6:
        current_path.replace(previous_path)
        time.sleep(0.5)
else:
    print(f"{output.name}: no three consecutive equal frames in six captures; last frames: {previous_path}, {current_path}", file=sys.stderr)
    sys.exit(1)

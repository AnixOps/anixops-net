#!/usr/bin/env python3
"""Capture a macOS window only after three consecutive decoded frames agree."""
import subprocess
import sys
import time
from pathlib import Path

from PIL import Image, ImageChops

output = Path(sys.argv[1])
args = sys.argv[2:]
diagnostics = output.parent / "capture-diagnostics" / output.stem
diagnostics.mkdir(parents=True, exist_ok=True)
previous_path = diagnostics / "previous.png"
current_path = diagnostics / "current.png"
previous = None
same = 0
for attempt in range(1, 7):
    try:
        subprocess.run(["screencapture", *args, str(current_path)], check=True, timeout=10)
    except (subprocess.TimeoutExpired, subprocess.CalledProcessError) as error:
        print(f"{output.name}: capture {attempt} failed: {error}; frames: {diagnostics}", file=sys.stderr)
        sys.exit(1)
    with Image.open(current_path) as image:
        frame = image.convert("RGBA")
    if previous is not None and frame.size == previous.size:
        diff = ImageChops.difference(frame, previous)
        bounds = diff.getbbox(alpha_only=False)
        print(f"{output.name}: frame {attempt}, changed bounds={bounds}", flush=True)
        same = same + 1 if bounds is None else 0
        if same == 2:
            current_path.replace(output)
            previous_path.unlink(missing_ok=True)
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

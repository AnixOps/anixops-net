#!/usr/bin/env python3
"""Capture a macOS window only after three consecutive decoded frames agree."""
import json
import os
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
state_path = os.environ.get("MAC_SCREENSHOT_STATE")
ready_token = os.environ.get("MAC_SCREENSHOT_READY_TOKEN")
capture_window = next((value for flag, value in zip(args, args[1:]) if flag == "-l"), None)


def log_capture_state(attempt, phase):
    # Best-effort app state, timestamped independently from the full screenshot.
    # A missing or stale sample cannot change the capture result.
    if not state_path or not ready_token:
        return
    try:
        state = json.loads(Path(state_path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        state = None
    if not isinstance(state, dict) or state.get("readyToken") != ready_token:
        state = "no sample for this launch"
    print(f"{output.name}: capture {attempt} {phase} at {time.time():.3f}, "
          f"captureWindow={capture_window}, appState={json.dumps(state)}", flush=True)


for attempt in range(1, 7):
    log_capture_state(attempt, "before")
    try:
        subprocess.run(["screencapture", *args, str(current_path)], check=True, timeout=10)
    except (subprocess.TimeoutExpired, subprocess.CalledProcessError) as error:
        print(f"{output.name}: capture {attempt} failed: {error}; frames: {diagnostics}", file=sys.stderr)
        sys.exit(1)
    log_capture_state(attempt, "after")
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

"""Stop the layout probe and wait for its actual process exit before XCTest."""

import os
import re
import select
import signal
import subprocess
import sys
import time
from contextlib import closing
from pathlib import Path


def stop_probe(device, bundle, data_container, executable, launch_receipt):
    pids = re.findall(rf"^{re.escape(bundle)}: ([1-9][0-9]*)\s*$", launch_receipt, re.M)
    if len(pids) != 1:
        raise ValueError("simctl did not report exactly one layout probe PID")
    pid = int(pids[0])
    started = time.monotonic()
    deadline = started + 20

    def phase(label):
        # The outer watchdog can stop this process mid-operation. Keep the
        # last entered phase visible without treating helper launch as delivery.
        print(f"layout probe PID {pid} +{time.monotonic() - started:.3f}s: {label}",
              file=sys.stderr, flush=True)

    phase("register exit watcher")
    with closing(select.kqueue()) as queue:
        queue.control(
            [select.kevent(pid, filter=select.KQ_FILTER_PROC,
                           flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                           fflags=select.KQ_NOTE_EXIT)],
            0, 0,
        )
        phase("watcher registered; verify executable with ps")
        # The fresh simulator has exactly one launch of this app at this point.
        # Check that the watcher was registered against the expected executable.
        process_path = subprocess.check_output(
            ["/bin/ps", "-ww", "-p", str(pid), "-o", "comm="],
            text=True, timeout=min(3, deadline - time.monotonic()),
        ).strip()
        data_path = Path(data_container).resolve()
        bundle_containers = data_path.parents[2] / "Bundle" / "Application"
        running = Path(process_path)
        expected = Path(executable)
        if not running.is_absolute() or not running.resolve().is_relative_to(bundle_containers):
            raise ValueError(f"layout probe PID {pid} is not the expected simulator app")
        installed = running.resolve().relative_to(bundle_containers)
        if installed.parts[1:] != (expected.parent.name, expected.name):
            raise ValueError(f"layout probe PID {pid} is not the expected installed executable")
        phase("identity verified; check for pre-existing exit")
        if queue.control(None, 1, 0):
            raise RuntimeError(f"layout probe PID {pid} exited before termination was requested")

        # A stalled helper does not establish that the app stopped. Retry the
        # same simulator request once within the original total time budget.
        for attempt in (1, 2):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                break
            phase(f"attempt {attempt}: start simctl helper")
            helper = subprocess.Popen(
                ["xcrun", "simctl", "terminate", device, bundle],
                start_new_session=True,
            )
            try:
                phase(f"attempt {attempt}: helper PID {helper.pid} started; wait for app exit")
                events = queue.control(None, 1, min(9, remaining) if attempt == 1 else remaining)
                if any(event.ident == pid and event.fflags & select.KQ_NOTE_EXIT for event in events):
                    print(f"launch readiness: layout probe PID {pid} exited (terminate attempt {attempt})")
                    return
                print(f"layout probe PID {pid} has not exited after terminate attempt {attempt}", file=sys.stderr)
            finally:
                phase(f"attempt {attempt}: clean up simctl helper")
                if helper.poll() is None:
                    try:
                        os.killpg(helper.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                helper.wait(timeout=1)
                phase(f"attempt {attempt}: helper reaped")
        raise TimeoutError(f"layout probe PID {pid} did not exit within the 20 s teardown budget")


if __name__ == "__main__":
    try:
        stop_probe(*sys.argv[1:])
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(str(error))

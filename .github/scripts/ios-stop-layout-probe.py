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

TERMINATE_BUDGET = 120
KILL_WAIT = 10


def stop_probe(device, bundle, data_container, executable, launch_receipt):
    pids = re.findall(rf"^{re.escape(bundle)}: ([1-9][0-9]*)\s*$", launch_receipt, re.M)
    if len(pids) != 1:
        raise ValueError("simctl did not report exactly one layout probe PID")
    pid = int(pids[0])
    # One simulator terminate can take 26 s on a loaded runner (load ~690); the budget follows the rule of the
    # other simctl limits in ios-ui-tests.sh: max(3 x the slowest seen, 120 s).
    deadline = time.monotonic() + TERMINATE_BUDGET
    with closing(select.kqueue()) as queue:
        queue.control(
            [select.kevent(pid, filter=select.KQ_FILTER_PROC,
                           flags=select.KQ_EV_ADD | select.KQ_EV_ONESHOT,
                           fflags=select.KQ_NOTE_EXIT)],
            0, 0,
        )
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
        if queue.control(None, 1, 0):
            raise RuntimeError(f"layout probe PID {pid} exited before termination was requested")

        # One terminate request gets the whole budget: killing a slow helper and asking again (as before) cut a
        # terminate that was still in progress under load. A helper that ends while the app still runs is asked
        # again; if the app has not exited when the budget is spent, it is killed directly (it is a host process)
        # so XCTest never starts next to it, and the exit is still awaited and reported.
        attempt = 0
        while time.monotonic() < deadline:
            attempt += 1
            helper = subprocess.Popen(
                ["xcrun", "simctl", "terminate", device, bundle],
                start_new_session=True,
            )
            try:
                while helper.poll() is None and time.monotonic() < deadline:
                    events = queue.control(None, 1, min(1, max(0, deadline - time.monotonic())))
                    if any(event.ident == pid and event.fflags & select.KQ_NOTE_EXIT for event in events):
                        print(f"launch readiness: layout probe PID {pid} exited (terminate attempt {attempt}, "
                              f"{TERMINATE_BUDGET - (deadline - time.monotonic()):.0f} s)")
                        return
                events = queue.control(None, 1, min(2, max(0, deadline - time.monotonic())))
                if any(event.ident == pid and event.fflags & select.KQ_NOTE_EXIT for event in events):
                    print(f"launch readiness: layout probe PID {pid} exited (terminate attempt {attempt}, "
                          f"{TERMINATE_BUDGET - (deadline - time.monotonic()):.0f} s)")
                    return
                print(f"layout probe PID {pid} has not exited after terminate attempt {attempt} "
                      f"(helper exit {helper.poll()})", file=sys.stderr)
            finally:
                if helper.poll() is None:
                    try:
                        os.killpg(helper.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                helper.wait(timeout=5)
        print(f"layout probe PID {pid} still running after the {TERMINATE_BUDGET} s terminate budget; sending SIGKILL",
              file=sys.stderr)
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            print(f"launch readiness: layout probe PID {pid} exited (gone before SIGKILL)")
            return
        events = queue.control(None, 1, KILL_WAIT)
        if any(event.ident == pid and event.fflags & select.KQ_NOTE_EXIT for event in events):
            print(f"launch readiness: layout probe PID {pid} exited (SIGKILL after the terminate budget)")
            return
        raise TimeoutError(f"layout probe PID {pid} did not exit within the {TERMINATE_BUDGET} s terminate budget and {KILL_WAIT} s after SIGKILL")


if __name__ == "__main__":
    try:
        stop_probe(*sys.argv[1:])
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(str(error))

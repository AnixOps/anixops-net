"""Contract tests for the simulator layout-probe exit witness; no simulator needed."""

import importlib.util
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import ExitStack
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

SCRIPT = Path(__file__).with_name("ios-stop-layout-probe.py")
spec = importlib.util.spec_from_file_location("layout_probe", SCRIPT)
probe = importlib.util.module_from_spec(spec)
spec.loader.exec_module(probe)
BUNDLE = "example.ci.probe"
DEVICE = "fixture-device"
PID = 101
DATA = Path("/fixture/Containers/Data/Application/data-id")
EXE = Path("Probe.app/Probe")
INSTALLED = Path("/fixture/Containers/Bundle/Application/bundle-id") / EXE
EXIT = 0x80000000


class TimedQueue:
    """A deterministic exit stream. Only events due within each wait are delivered."""

    def __init__(self, events):
        self.now = 0.0
        self.events = list(events)
        self.waits = []
        self.registration = []

    def control(self, changes, count, timeout):
        if changes is not None:
            self.registration.extend(changes)
            return []
        if timeout:
            self.waits.append(timeout)
        end = self.now + timeout
        if self.events and self.events[0][0] <= end:
            self.now, ident, flags = self.events.pop(0)
            return [SimpleNamespace(ident=ident, fflags=flags)]
        self.now = end
        return []

    def close(self):
        pass


class StopContract(unittest.TestCase):
    def run_case(self, events, helper_running, fail):
        queue = TimedQueue(events)
        # No real os.killpg or subprocess creation in these synthetic cases.
        signals = Mock()
        log = StringIO()
        processes = []
        select_api = SimpleNamespace(
            kqueue=lambda: queue, kevent=lambda ident, **kw: (ident, kw),
            KQ_FILTER_PROC=1, KQ_EV_ADD=2, KQ_EV_ONESHOT=4, KQ_NOTE_EXIT=EXIT,
        )

        def launch(args, *, start_new_session):
            self.assertEqual(args, ["xcrun", "simctl", "terminate", DEVICE, BUNDLE])
            self.assertTrue(start_new_session)
            child = Mock(pid=1000 + len(processes))
            child.poll.return_value = None if helper_running else 0
            processes.append(child)
            return child

        proc_api = SimpleNamespace(check_output=Mock(return_value=str(INSTALLED)), Popen=launch)
        with ExitStack() as stack:
            stack.enter_context(patch.object(probe, "sys", SimpleNamespace(stderr=log)))
            stack.enter_context(patch.object(probe, "select", select_api))
            stack.enter_context(patch.object(probe, "time", SimpleNamespace(monotonic=lambda: queue.now)))
            stack.enter_context(patch.object(probe, "subprocess", proc_api))
            stack.enter_context(patch.object(probe, "os", SimpleNamespace(killpg=signals)))
            if fail:
                stack.enter_context(self.assertRaisesRegex(TimeoutError, "20 s"))
            probe.stop_probe(DEVICE, BUNDLE, DATA, EXE, f"{BUNDLE}: {PID}")
        self.assertEqual(queue.registration[0][0], PID)
        self.assertEqual(queue.registration[0][1]["fflags"], EXIT)
        self.assertEqual(len(processes), 2)
        for helper in processes:
            helper.wait.assert_called_once_with(timeout=1)
        self.assertEqual([c.args[0] for c in signals.call_args_list],
                         [h.pid for h in processes] if helper_running else [])
        return queue, log.getvalue()

    def test_stalled_helper_does_not_hide_real_exit_in_second_window(self):
        q, _ = self.run_case([(12, PID, EXIT)], helper_running=True, fail=False)
        self.assertEqual(q.waits, [9, 11])
        self.assertEqual(q.now, 12)

    def test_wrong_pid_or_wrong_event_is_not_proof(self):
        for ident, flags in ((PID + 1, EXIT), (PID, 0)):
            with self.subTest(ident=ident, flags=flags):
                self.run_case([(9, ident, flags), (20, ident, flags)], helper_running=False, fail=True)

    def test_termination_delivered_after_budget_cannot_retroactively_pass(self):
        # Attempt 2's system log recorded a later exit after the outer watchdog.
        # This reproduces the time ordering only, not its CoreSimulator cause.
        late = (53, PID, EXIT)
        q, log = self.run_case([late], helper_running=False, fail=True)
        self.assertEqual(q.waits, [9, 11])
        self.assertEqual((q.now, q.events), (20, [late]))
        self.assertIn("+0.000s: attempt 1: helper PID 1000 started; wait for app exit", log)
        self.assertIn("+9.000s: attempt 2: helper PID 1001 started; wait for app exit", log)
        self.assertIn("+20.000s: attempt 2: helper reaped", log)


@unittest.skipUnless(sys.platform == "darwin", "real kqueue requires macOS")
class RealProcessWitness(unittest.TestCase):
    def test_darwin_observes_controlled_child_note_exit(self):
        # Real process identity, /bin/ps and kqueue. The only fake boundary
        # is simctl: close the stdin of our own cat process to let it exit.
        with tempfile.TemporaryDirectory() as tmp:
            containers = Path(tmp) / "Containers"
            data = containers / "Data/Application/data-id"
            data.mkdir(parents=True)
            image = containers / "Bundle/Application/bundle-id" / EXE
            image.parent.mkdir(parents=True)
            # The child needs executable bytes, not the system binary's BSD flags.
            shutil.copyfile("/bin/cat", image)
            image.chmod(0o700)
            with subprocess.Popen([str(image)], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as child:
                try:
                    def terminate(args, *, start_new_session):
                        self.assertEqual(args, ["xcrun", "simctl", "terminate", DEVICE, BUNDLE])
                        self.assertTrue(start_new_session)
                        child.stdin.close()
                        done = Mock(pid="fixture")
                        done.poll.return_value = 0
                        return done

                    api = SimpleNamespace(check_output=subprocess.check_output, Popen=terminate)
                    with patch.object(probe, "subprocess", api):
                        probe.stop_probe(DEVICE, BUNDLE, data, EXE, f"{BUNDLE}: {child.pid}")
                    self.assertEqual(child.wait(timeout=5), 0)
                finally:
                    if not child.stdin.closed:
                        child.stdin.close()


if __name__ == "__main__":
    unittest.main(verbosity=2)

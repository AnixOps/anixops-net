"""Moved out of linux-native-a11y.py unchanged, see the module docstring there."""

from __future__ import annotations

import json
import socket
import struct
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, Gio, GLib  # noqa: E402


LANGUAGES = ("zh", "zh-Hant", "en")
# (id, title wording id, the wording id of a sentence only that page shows), in sidebar order. Settings is not a
# page: it is a window of its own (check_settings).
PAGES = (
    ("overview", "nav.overview", "overview.node"),
    ("proxies", "nav.proxies", "proxies.import.link"),
    ("rules", "nav.rules", "rules.unavailable"),
    ("extensions", "nav.extensions", "page.extensions.summary"),
    ("activity", "nav.activity", "activity.capture_section"),
    ("requests", "nav.requests", "requests.select"),
)
WAIT = 20.0
# The place of the mesh row in the sidebar's first list: right after the proxies. It is visible only while the core has
# a mesh, so it is not one of PAGES here; the selection interface still counts it.
MESH_AT = 2


def fail(message: str) -> None:
    sys.exit(f"linux-native-a11y: {message}")


def role(node: Atspi.Accessible) -> str:
    """The node's role; "" for a node that went away while the tree was being read (a page that redraws removes
    widgets between two reads: such a node is simply not the one asked for)."""
    try:
        return node.get_role_name() or ""
    except GLib.Error:
        return ""


def children(node: Atspi.Accessible) -> list[Atspi.Accessible]:
    found = []
    try:
        for index in range(node.get_child_count()):
            child = node.get_child_at_index(index)
            if child is not None:
                found.append(child)
    except GLib.Error:
        pass  # the node went away while its children were read: it has none now
    return found


def walk(node: Atspi.Accessible, depth: int = 0):
    yield node, depth
    if depth > 60:
        return
    for child in children(node):
        yield from walk(child, depth + 1)


def operate_by_keyboard(node, label: str) -> None:
    """Operate a control that exposes no accessibility action the way a keyboard user does.

    GTK 4 gives a GtkCheckButton no AT-SPI action (it is not a GtkButton) and does not implement
    Component.GrabFocus. So: put the pointer (a move, no click) over the window, because under xvfb without a
    window manager the X focus is PointerRoot and keys go to the window under the pointer; press Tab until the
    control reports FOCUSED; then press the space bar. The caller proves the effect by waiting for CHECKED."""
    x, y = 40, 40
    try:
        top = node
        while True:
            parent = top.get_parent()
            if parent is None or parent.get_role() == Atspi.Role.APPLICATION:
                break
            top = parent
        component = top.get_component_iface()
        if component is not None:
            for coord in (Atspi.CoordType.SCREEN, Atspi.CoordType.WINDOW):
                box = component.get_extents(coord)
                if box.width > 2 and box.height > 2:
                    x, y = box.x + box.width // 2, box.y + box.height // 2
                    break
    except GLib.GError:
        pass
    x, y = max(x, 1), max(y, 1)
    try:
        if not Atspi.generate_mouse_event(x, y, "abs"):
            fail(f"the pointer could not be moved over the window to operate {label!r} by keyboard")
    except GLib.GError as error:
        fail(f"the pointer could not be moved over the window to operate {label!r} by keyboard: {error.message}")

    def focused() -> bool:
        try:
            return node.get_state_set().contains(Atspi.StateType.FOCUSED)
        except GLib.GError:
            return False

    seen: list[str] = []
    for _ in range(12):
        if focused():
            break
        try:
            if not Atspi.generate_keyboard_event(0xFF09, None, Atspi.KeySynthType.SYM):  # Tab: moves focus only
                fail(f"the Tab key could not be sent while looking for the control {label!r}")
        except GLib.GError as error:
            fail(f"the Tab key could not be sent while looking for the control {label!r}: {error.message}")
        deadline = time.monotonic() + 1.0
        while time.monotonic() < deadline and not focused():
            time.sleep(0.05)
        if not focused():
            try:
                now = next((f"{role(n)}:{n.get_name()!r}" for n, _ in walk(application_of(node))
                            if n.get_state_set().contains(Atspi.StateType.FOCUSED)), None)
            except Exception:  # noqa: BLE001 - diagnostics only
                now = None
            seen.append(now or "nothing")
    if not focused():
        fail(f"the control {label!r} never got the keyboard focus after 12 Tab presses; "
             f"focus went through: {', '.join(seen) or 'unknown'}")
    try:
        ok = Atspi.generate_keyboard_event(0x20, None, Atspi.KeySynthType.SYM)  # the space bar
    except GLib.GError as error:
        fail(f"the space key could not be sent to the control {label!r}: {error.message}")
    if not ok:
        fail(f"the space key could not be sent to the control {label!r}")


def application_of(node) -> Atspi.Accessible:
    top = node
    while top.get_parent() is not None:
        top = top.get_parent()
    return top


def until(what: str, probe):
    """Calls probe until it returns something, for at most WAIT seconds."""
    deadline = time.monotonic() + WAIT
    last = None
    while time.monotonic() < deadline:
        try:
            found = probe()
            if found:
                return found
        except GLib.Error as error:  # the tree changes under us while the window builds itself
            last = error
        time.sleep(0.1)
    fail(f"timed out waiting for {what}" + (f" ({last.message})" if last else ""))


def settled(what: str, probe, attempts: int = 20):
    """Calls probe until it completes without an accessibility error and returns its result, which may be None.

    Unlike `until`, a None result is a valid answer (used where absence is meaningful). A node that vanishes while
    a form is rebuilt makes the walk raise; that is retried with a fresh walk, and only a tree that keeps changing
    through every attempt fails."""
    last = None
    for _ in range(attempts):
        try:
            return probe()
        except GLib.Error as error:
            last = error
            time.sleep(0.1)
    fail(f"the accessibility tree kept changing while looking for {what} ({last.message})")


def application(pid: int) -> Atspi.Accessible | None:
    desktop = Atspi.get_desktop(0)
    for app in children(desktop):
        if app.get_process_id() == pid:
            return app
    return None


def dump(app: Atspi.Accessible) -> None:
    for node, depth in walk(app):
        print(f"{'  ' * depth}{role(node)}: {node.get_name()!r}")


def enable_accessibility() -> None:
    """Says on the accessibility bus that an assistive technology is listening. Toolkits that only build
    their accessible tree on demand look at this; it does no harm to the ones that always build it."""
    try:
        bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
        bus.call_sync(
            "org.a11y.Bus",
            "/org/a11y/bus",
            "org.freedesktop.DBus.Properties",
            "Set",
            GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", GLib.Variant("b", True))),
            None,
            Gio.DBusCallFlags.NONE,
            5000,
            None,
        )
    except GLib.Error as error:
        print(f"note: could not set org.a11y.Status.IsEnabled: {error.message}")



def stop(process: subprocess.Popen | None) -> None:
    if process is None or process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()


def core_ask(endpoint: str, command: str, args: dict):
    """Sends one command to the daemon as another program of this user would, and returns its answer."""

    def send(channel: socket.socket, message: dict) -> None:
        payload = json.dumps(message).encode()
        channel.sendall(struct.pack(">I", len(payload)) + payload)

    def receive(channel: socket.socket) -> dict:
        def exactly(count: int) -> bytes:
            data = b""
            while len(data) < count:
                more = channel.recv(count - len(data))
                if not more:
                    fail(f"the daemon closed the channel while {command} waited for its answer")
                data += more
            return data

        (length,) = struct.unpack(">I", exactly(4))
        return json.loads(exactly(length))

    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as channel:
        channel.settimeout(60)
        channel.connect(endpoint)
        send(channel, {"type": "hello", "protocol": 1, "role": "window", "version": "0.0.0"})
        if receive(channel).get("type") != "hello":
            fail("the daemon did not introduce itself")
        send(channel, {"type": "request", "id": 1, "command": command, "args": args})
        while True:
            # The daemon's own questions to this program (what session it runs in) go unanswered: it is
            # not a window.
            message = receive(channel)
            if message.get("type") == "response" and message.get("id") == 1:
                if "error" in message:
                    fail(f"the daemon refused {command}: {message['error']}")
                return message.get("ok")



def core_try(endpoint: str, command: str, args: dict):
    """As [`core_ask`], but a refusal is returned as (None, the refusal) instead of failing the run."""
    try:
        return core_ask_raw(endpoint, command, args)
    except RuntimeError as refusal:
        return None, str(refusal)


def core_ask_raw(endpoint: str, command: str, args: dict):
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as channel:
        channel.settimeout(120)
        channel.connect(endpoint)

        def send(message: dict) -> None:
            payload = json.dumps(message).encode()
            channel.sendall(struct.pack(">I", len(payload)) + payload)

        def receive() -> dict:
            def exactly(count: int) -> bytes:
                data = b""
                while len(data) < count:
                    more = channel.recv(count - len(data))
                    if not more:
                        raise RuntimeError(f"the daemon closed the channel while {command} waited for its answer")
                    data += more
                return data

            (length,) = struct.unpack(">I", exactly(4))
            return json.loads(exactly(length))

        send({"type": "hello", "protocol": 1, "role": "window", "version": "0.0.0"})
        if receive().get("type") != "hello":
            raise RuntimeError("the daemon did not introduce itself")
        send({"type": "request", "id": 1, "command": command, "args": args})
        while True:
            message = receive()
            if message.get("type") == "response" and message.get("id") == 1:
                if "error" in message:
                    raise RuntimeError(str(message["error"]))
                return message.get("ok"), None

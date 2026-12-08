#!/usr/bin/env python3
"""Drives the native Linux window through AT-SPI, the way a screen reader sees it.

    xvfb-run -a dbus-run-session -- python3 linux-native-a11y.py <anixops-net> <catalogue.json> \
        [<anixops-netd> [<screenshot directory>]]

For every language the window is started for real and checked from the outside:

- the window is named after the app;
- the sidebar offers the six pages, in order, by their names in that language;
- choosing each page through the accessibility interface shows that page;
- the sidebar's foot has one connection switch, named for what it controls;
- every control that can be operated has a name.

With the daemon's program given, the window is also run against a real daemon on a socket of its own: it
says that the core service is not running, finds the daemon when it starts, connects and disconnects with
the overview's button, and the switch at the foot of the sidebar follows (the daemon is first told to send traffic out directly, since it has no subscription),
shows the engine's counters while connected, chooses the routing mode and turns TUN mode on and off and sees what the daemon
says change, lists, searches and closes connections held open through the
engine, imports share links on the proxies page, searches the node
list, chooses another node, tests the nodes' delay, opens the list of subscriptions and updates, renames and
removes one that a server of this script's own hands out, notices when the daemon stops, and finds it again.
With a directory given too, the connected window, the proxies page and the list of subscriptions are drawn
into it.

The mesh page is then checked in demo mode against a daemon of its own: its segments of the subnets and the
paths, the names of the columns that sort, the details of a member, opened and closed, the segment of this
device with its two switches, and the forms the page opens (network settings, 添加网络, 移除网络).

Needs at-spi2-core, gir1.2-atspi-2.0 and python3-gi.
"""

from __future__ import annotations

import json
import os
import re
import socket
import struct
import subprocess
import sys
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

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
    return node.get_role_name() or ""


def children(node: Atspi.Accessible) -> list[Atspi.Accessible]:
    found = []
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child is not None:
            found.append(child)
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


def check(binary: str, wording: dict, language: str) -> None:
    text = lambda key: wording[key][language]  # noqa: E731
    process = subprocess.Popen([binary, "--language", language, "--theme", "light"])
    try:
        app = until("the window on the accessibility bus", lambda: application(process.pid))

        frame = until(
            "the window",
            lambda: next((node for node, _ in walk(app) if role(node) in ("frame", "window")), None),
        )
        if frame.get_name() != text("app.name"):
            dump(app)
            fail(f"[{language}] the window is named {frame.get_name()!r}, not {text('app.name')!r}")

        def lists():
            # The pages have lists of their own; the sidebar's two are the ones named for navigation.
            found = [node for node, _ in walk(app) if role(node) == "list" and node.get_name() == text("nav.label")]
            return found if len(found) == 1 else None

        (pages,) = until(f"the list of the sidebar, named {text('nav.label')!r}", lists)

        def names(sidebar):
            return [item.get_name() for item in children(sidebar) if role(item) == "list item"]

        expected = [text(title) for _, title, _ in PAGES]
        found = names(pages)
        if found != expected:
            dump(app)
            fail(f"[{language}] the sidebar offers {found}, expected {expected}")

        def shown(summary: str):
            # On screen, not only in the tree: the pages that are not chosen stay built.
            return next(
                (
                    node
                    for node, _ in walk(frame)
                    if role(node) == "label"
                    and (node.get_name() or "").startswith(summary)
                    and node.get_state_set().contains(Atspi.StateType.SHOWING)
                ),
                None,
            )

        # The window opens on the first page.
        until(f"[{language}] the first page", lambda: shown(text(PAGES[0][2])))

        # Backwards, so that the first step already leaves the page the window opened on.
        for index in reversed(range(len(PAGES))):
            _, title, summary = PAGES[index]
            # Choosing a page can rebuild the sidebar: take the two lists again, after the wait, for every step.
            (pages,) = until(f"the list of the sidebar, named {text('nav.label')!r}", lists)
            sidebar, at = pages, index
            if at >= MESH_AT:
                # The mesh row sits in the list at MESH_AT but is hidden (the core has no mesh), so the tree does
                # not list it while the selection interface counts every row of the list.
                at += 1
            selection = sidebar.get_selection_iface()
            if selection is None:
                fail(f"[{language}] the sidebar cannot be operated through the accessibility interface")
            if not selection.select_child(at):
                fail(f"[{language}] choosing {text(title)!r} was refused")
            until(f"[{language}] the page {text(title)!r}", lambda: shown(text(summary)))
            # Exactly one row of the two lists is the chosen one, read from the lists as they are now.
            (pages,) = until(f"the list of the sidebar, named {text('nav.label')!r}", lists)
            chosen = [
                item.get_name()
                for item in children(pages)
                if item.get_state_set().contains(Atspi.StateType.SELECTED)
            ]
            if chosen != [text(title)]:
                fail(f"[{language}] after choosing {text(title)!r} the chosen rows are {chosen}")

        # The foot of the sidebar has the connection switch, one of it on every page, named for what it controls.
        switches = [
            node for node, _ in walk(frame)
            if role(node) in ("switch", "toggle button") and node.get_name() == text("connection.switch")
            and node.get_state_set().contains(Atspi.StateType.SHOWING)
        ]
        if len(switches) != 1:
            dump(app)
            fail(f"[{language}] expected one connection switch named {text('connection.switch')!r} at the foot of the "
                 f"sidebar, found {len(switches)}")

        # Every control that can be operated says what it is.
        operable = ("push button", "button", "toggle button", "check box", "radio button", "list item", "entry",
                    "combo box", "menu item", "link", "slider", "spin button", "switch", "page tab")
        unnamed = []
        controls = 0
        for node, _ in walk(frame):
            if role(node) not in operable or not node.get_state_set().contains(Atspi.StateType.SHOWING):
                continue
            controls += 1
            if not (node.get_name() or "").strip() and not (node.get_description() or "").strip():
                unnamed.append(role(node))
        if unnamed:
            dump(app)
            fail(f"[{language}] controls without a name: {unnamed}")
        print(f"[{language}] window, sidebar and {len(PAGES)} pages reached; {controls} controls, all named")
    finally:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()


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


def check_network(app, binary: str, endpoint: str, text, button, press, sentence, shots: str | None) -> str:
    """The routing mode and the TUN switch on the overview against the real daemon: choosing a mode and turning
    TUN mode on and off changes what the daemon says, a change the daemon makes shows on the page, and the
    switch stays operable while connected (the daemon reconnects, or refuses and the connection runs on)."""
    controls = ("toggle button", "radio button", "check box", "switch", "push button", "button")

    def named(wording_id: str):
        wanted = text(wording_id)
        return next((n for n, _ in walk(app) if role(n) in controls and n.get_name() == wanted), None)

    def operable(wording_id: str):
        return until(f"the control {text(wording_id)!r}", lambda: named(wording_id))

    def on(node) -> bool:
        states = node.get_state_set()
        return states.contains(Atspi.StateType.CHECKED) or states.contains(Atspi.StateType.PRESSED)

    def enabled(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SENSITIVE)

    def operate(wording_id: str) -> None:
        node = until(f"the control {text(wording_id)!r} to be ready",
                     lambda: (lambda found: found if found is not None and enabled(found) else None)(named(wording_id)))
        action = node.get_action_iface()
        if action is None or not action.do_action(0):
            fail(f"the control {text(wording_id)!r} could not be operated through the accessibility interface")

    def snapshot() -> dict:
        return core_ask(endpoint, "runtime_snapshot", {})

    def core_says(routing: str, tun: bool) -> None:
        until(f"the daemon to say routing {routing} and TUN {tun}",
              lambda: (lambda now: now["routingMode"] == routing and bool(now["tunModeEnabled"]) == tun)(snapshot()))

    def window_shows(wording_id: str, wanted: bool) -> None:
        until(f"the control {text(wording_id)!r} to be {'on' if wanted else 'off'}",
              lambda: (lambda found: found is not None and on(found) == wanted)(named(wording_id)))

    # A new daemon: the rules, and TUN mode off. The footnote says what TUN mode does.
    core_says("rule", False)
    sentence("network.tun.note")
    operable("network.routing.rule")
    window_shows("network.routing.rule", True)
    window_shows("network.tun", False)

    # The window changes the daemon.
    operate("network.routing.global")
    core_says("global", False)
    operate("network.routing.direct")
    core_says("direct", False)
    operate("network.routing.rule")
    core_says("rule", False)
    operate("network.tun")
    core_says("rule", True)
    window_shows("network.tun", True)
    if shots:
        picture = os.path.join(shots, "overview-tun-zh-light.png")
        subprocess.run(
            [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--screenshot", picture],
            check=True,
            timeout=60,
        )
        if not os.path.getsize(picture):
            fail(f"{picture} is empty")
    operate("network.tun")
    core_says("rule", False)
    window_shows("network.tun", False)

    # The daemon changes: the window follows at its next look.
    core_ask(endpoint, "set_routing_mode", {"mode": "global"})
    window_shows("network.routing.global", True)
    core_ask(endpoint, "set_tun_mode", {"enabled": True})
    window_shows("network.tun", True)
    core_ask(endpoint, "set_tun_mode", {"enabled": False})
    window_shows("network.tun", False)
    core_ask(endpoint, "set_routing_mode", {"mode": "rule"})
    window_shows("network.routing.rule", True)

    # Connected, the TUN switch stays operable: the daemon reconnects for a change. This machine has no
    # administrator password to give the helper, so the device usually cannot be made: the change goes back, the
    # connection runs on, and the window shows the daemon's refusal.
    press("overview.connect")
    sentence("overview.state.connected")
    until("the TUN switch to be on offer while connected", lambda: (lambda found: found is not None and enabled(found))(named("network.tun")))
    operate("network.tun")
    sentence("overview.state.connected")
    # Whether the helper could make the device here or not, the connection is still up; back to off for the rest.
    core_ask(endpoint, "set_tun_mode", {"enabled": False})
    core_says("rule", False)
    sentence("overview.state.connected")
    operate("network.routing.global")
    core_says("global", False)
    sentence("overview.state.connected")
    press("overview.disconnect")
    sentence("overview.state.disconnected")
    operate("network.routing.rule")
    core_says("rule", False)
    until("the TUN switch to be ready again", lambda: (lambda found: found is not None and enabled(found))(named("network.tun")))
    return "routing mode and TUN switch"


# Two nodes nobody answers at (addresses reserved for documentation): importing, listing and choosing them
# needs no server, and a delay test of them ends without an answer.
FIRST_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#Test"
SECOND_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.10:11111#Second"


def check_proxies(app, binary: str, endpoint: str, text, button, press, sentence, shots: str | None) -> str:
    """The proxies page against the real daemon: import, list, search, choose a node, test the delays."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def label(wanted: str):
        return next(
            (node for node, _ in walk(app) if role(node) == "label" and node.get_name() == wanted and showing(node)),
            None,
        )

    def editable(name: str):
        """The text box under that name, as something text can be put into."""

        def probe():
            for node, _ in walk(app):
                if node.get_name() != name or not showing(node):
                    continue
                for candidate, _ in walk(node):
                    try:
                        iface = candidate.get_editable_text_iface()
                    except GLib.Error:
                        iface = None
                    if iface is not None:
                        return iface
            return None

        return until(f"the text box {name!r}", probe)

    def write(name: str, value: str) -> None:
        if not editable(name).set_text_contents(value):
            fail(f"the text box {name!r} did not take {value!r} through the accessibility interface")

    def node_list():
        return next(
            (node for node, _ in walk(app) if node.get_name() == text("proxies.list") and showing(node)),
            None,
        )

    def items() -> list:
        found = node_list()
        if found is None:
            return []
        return [node for node, _ in walk(found) if role(node) == "list item" and showing(node)]

    def item(name: str):
        return next((node for node in items() if node.get_name() == name), None)

    def count(total: int, shown: int | None = None) -> str:
        if shown is None or shown == total:
            return text("proxies.count.one") if total == 1 else text("proxies.count").replace("{0}", str(total))
        return text("proxies.count.shown").replace("{0}", str(shown)).replace("{1}", str(total))

    # The second row of the sidebar's first list.
    sidebar = until(
        "the sidebar",
        lambda: next((node for node, _ in walk(app) if role(node) == "list" and node.get_name() == text("nav.label")),
                     None),
    )
    if not sidebar.get_selection_iface().select_child(1):
        fail("choosing the proxies page was refused")
    # A daemon that was never given a subscription has no node.
    until("the proxies page to say that there are no nodes", lambda: label(text("proxies.empty")))

    # Import one share link the way the user does: write it into the box and press the button.
    write(text("proxies.import.link"), FIRST_NODE)
    press("proxies.import")
    until("the imported node in the list", lambda: item("Test"))
    until(f"the page to say {count(1)!r}", lambda: label(count(1)))
    button("proxies.import")

    # A second node, given to the daemon by another program: the window shows it without being told.
    core_ask(endpoint, "import_subscription", {"location": FIRST_NODE + "\n" + SECOND_NODE})
    until("the second node in the list", lambda: item("Second"))
    total = core_ask(endpoint, "proxies", {})["total"]
    until(f"the page to say {count(total)!r}", lambda: label(count(total)))

    # Searching leaves the nodes the daemon says it leaves.
    left = core_ask(endpoint, "proxies", {"query": "second"})["shown"]
    if not 0 < left < total:
        fail(f"searching 'second' leaves {left} of {total} nodes at the daemon")
    write(text("proxies.search"), "second")
    until(f"the page to say {count(total, left)!r}", lambda: label(count(total, left)))
    until("the search to leave only the second node", lambda: item("Test") is None and item("Second") is not None)
    write(text("proxies.search"), "")
    until(f"the page to say {count(total)!r} again", lambda: label(count(total)))
    until("the first node to be back", lambda: item("Test"))

    # Choosing a node that is not in use makes the daemon use it.
    def in_use() -> list[str]:
        answer = core_ask(endpoint, "proxies", {})
        return [node["label"] for section in answer["sections"] for node in section["nodes"] if node["selected"]]

    before = in_use()
    names = [node.get_name() for node in items()]
    target = next((name for name in names if name not in before), None)
    if target is None:
        fail(f"every listed node ({names}) is already in use ({before})")
    # The list can be rebuilt after the daemon's answers: wait for the one that is on the screen now.
    try:
        members = until("the list of the nodes", node_list)
    except SystemExit:
        dump(app)
        raise
    selection = members.get_selection_iface()
    if selection is None:
        dump(app)
        fail("the node list cannot be operated through the accessibility interface")
    if not selection.select_child(names.index(target)):
        fail(f"choosing the node {target!r} was refused")
    until(f"the daemon to use the node {target!r} (it used {before})", lambda: in_use() == [target])
    until(
        f"the row of {target!r} to be the selected one",
        lambda: [node.get_name() for node in items() if node.get_state_set().contains(Atspi.StateType.SELECTED)]
        == [target],
    )

    # Nobody answers at these nodes: the test ends and every node says so.
    press("proxies.test")

    def unanswered():
        found = [
            node
            for node, _ in walk(app)
            if role(node) == "label" and node.get_name() == text("proxies.delay.failed") and showing(node)
        ]
        return found if len(found) == len(items()) else None

    until("every node to say that its delay test got no answer", unanswered)
    button("proxies.test")
    if shots:
        # The macOS-like table with its nodes, in both themes (the pictures of the pages without a daemon show the
        # empty page).
        for theme in ("light", "dark"):
            picture = os.path.join(shots, f"core-proxies-zh-{theme}.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", theme, "--socket", endpoint, "--page", "proxies",
                 "--screenshot", picture],
                check=True,
                timeout=60,
            )
            if not os.path.getsize(picture):
                fail(f"{picture} is empty")
    return f"imported, {total} nodes, searched ({left}), chose {target!r}, tested"


def check_overview_panels(app, endpoint: str, text) -> str:
    """The panels of the overview while connected, against the real daemon: the connect button names its shortcut,
    every panel is on the page under the catalogue's name, the speed is sampled into the peak, and what needs a
    subscription or a node waits for one."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def named(wording_id: str, roles: tuple[str, ...] = ()):
        wanted = text(wording_id)
        return next(
            (n for n, _ in walk(app) if n.get_name() == wanted and showing(n) and (not roles or role(n) in roles)),
            None,
        )

    def labelled(pattern: str):
        return next(
            (n for n, _ in walk(app) if role(n) == "label" and showing(n) and re.fullmatch(pattern, n.get_name() or "")),
            None,
        )

    buttons = ("push button", "button")
    shortcut = "Ctrl+Shift+C"
    connect = until(
        "the overview's button",
        lambda: next(
            (n for n, _ in walk(app)
             if role(n) in buttons and showing(n) and n.get_name() in (text("overview.connect"), text("overview.disconnect"))),
            None,
        ),
    )
    if shortcut not in (connect.get_description() or ""):
        fail(f"the overview's button does not name its shortcut {shortcut!r}: {connect.get_description()!r}")

    for wording_id, roles in (
        ("overview.traffic_peak", ()),
        ("overview.traffic_chart", ()),
        ("overview.subscription", ()),
        ("overview.delay", ("list",)),
        ("overview.egress_ip", ()),
        ("overview.direct_probe", ()),
        ("overview.top_traffic", ("list",)),
        ("overview.top_apps", ("list",)),
        ("overview.egress_split", ("list",)),
        ("overview.recent", ("list",)),
    ):
        until(f"the panel {text(wording_id)!r}", lambda wording_id=wording_id, roles=roles: named(wording_id, roles))

    # The speed is sampled once a second: the peak reads as the two highest rates.
    peak = until("the peak speed", lambda: labelled(r"[^ ]+ \d+(\.\d)? [KMGT]?B/s [^ ]+ \d+(\.\d)? [KMGT]?B/s"))

    # A new daemon has no subscription and, with traffic sent out directly, no node: nothing to update or to time.
    until("the sentence that says there is no subscription", lambda: labelled(re.escape(text("overview.subscription.none"))))
    for wording_id in ("overview.subscription_update", "overview.delay_retest"):
        found = until(
            f"the button {text(wording_id)!r}",
            lambda wording_id=wording_id: next(
                (n for n, _ in walk(app) if role(n) in buttons and showing(n) and n.get_name() == text(wording_id)),
                None,
            ),
        )
        if found.get_state_set().contains(Atspi.StateType.SENSITIVE):
            fail(f"the button {text(wording_id)!r} is on offer with no subscription and no node")

    # Without a node the delay list says what it waits for.
    until("the list of site delays", lambda: labelled(re.escape(text("overview.delay.idle"))))
    return f"panels, peak ({peak.get_name()})"


def check_node(app, binary: str, endpoint: str, text, shots: str | None) -> str:
    """One node's dialog against the real daemon: what it shows, a change that is refused, a change that is
    saved, and the removal of the node."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def nodes() -> dict[str, str]:
        answer = core_ask(endpoint, "proxies", {})
        return {node["label"]: node["id"] for section in answer["sections"] for node in section["nodes"]}

    def item(name: str):
        found = next(
            (node for node, _ in walk(app) if node.get_name() == text("proxies.list") and showing(node)),
            None,
        )
        if found is None:
            return None
        return next(
            (node for node, _ in walk(found)
             if role(node) == "list item" and node.get_name() == name and showing(node)),
            None,
        )

    def named_button(name: str, inside=None):
        return next(
            (node for node, _ in walk(inside or app)
             if role(node) in ("push button", "button") and node.get_name() == name and showing(node)
             and node.get_state_set().contains(Atspi.StateType.SENSITIVE)),
            None,
        )

    def push(node, what: str) -> None:
        action = node.get_action_iface()
        if action is None or not action.do_action(0):
            fail(f"{what} could not be pressed through the accessibility interface")

    def box(wording_id: str):
        """The text box under that name, as (what reads it, what writes it)."""
        for node, _ in walk(app):
            if node.get_name() != text(wording_id) or not showing(node):
                continue
            for candidate, _ in walk(node):
                try:
                    writer = candidate.get_editable_text_iface()
                except GLib.Error:
                    writer = None
                if writer is not None:
                    return candidate, writer
        return None

    def written(wording_id: str) -> str | None:
        found = box(wording_id)
        if found is None:
            return None
        reader = found[0].get_text_iface()
        if reader is None:
            return None
        return Atspi.Text.get_text(reader, 0, Atspi.Text.get_character_count(reader))

    def write(wording_id: str, value: str) -> None:
        _, writer = until(f"the text box {text(wording_id)!r}", lambda: box(wording_id))
        if not writer.set_text_contents(value):
            fail(f"the text box {text(wording_id)!r} did not take {value!r}")

    def said(sentence: str):
        return next(
            (node for node, _ in walk(app)
             if role(node) == "label" and node.get_name() == sentence and showing(node)),
            None,
        )

    def question(heading: str, answer: str):
        """The button of that name in the question under that heading, not one of the same name elsewhere."""

        def probe():
            asked = said(heading)
            while asked is not None:
                buttons = [
                    node for node, _ in walk(asked)
                    if role(node) in ("push button", "button") and showing(node)
                ]
                if any(node.get_name() == text("action.cancel") for node in buttons):
                    return next((node for node in buttons if node.get_name() == answer), None)
                asked = asked.get_parent()
            return None

        return until(f"the answer {answer!r} to {heading!r}", probe)

    before = nodes()
    if "Test" not in before or len(before) < 2:
        fail(f"the daemon lists {sorted(before)}, expected the node 'Test' among at least two")
    identity = before["Test"]
    details = core_ask(endpoint, "node_details", {"nodeId": identity})
    expected = {"name": "Test", "server": "203.0.113.9", "port": 11111, "editable": True, "keep": None}
    wrong = {name: details.get(name) for name, value in expected.items() if details.get(name) != value}
    if wrong or not (details.get("link") or "").startswith("ss://") or not details.get("qr"):
        fail(f"the daemon describes the node 'Test' as {details}, expected {expected} with a link and a QR code")

    # The row's button opens the node's dialog: its name, server and port, its share link and the QR code.
    row = until("the row of the node 'Test'", lambda: item("Test"))
    opener = until("the details button of the node 'Test'", lambda: named_button(text("node.details"), row))
    push(opener, "the details button")
    try:
        until("the dialog to show the node's name, server and port",
              lambda: (written("node.name"), written("node.server"), written("node.port"))
              == ("Test", "203.0.113.9", "11111"))
    except SystemExit:
        dump(app)
        raise
    until("the dialog to show the node's share link", lambda: said(details["link"]))
    until("the QR code to be there under its name",
          lambda: next((node for node, _ in walk(app) if node.get_name() == text("node.qr") and showing(node)), None))
    until("the dialog to say how long a change lasts", lambda: said(text("node.edit.note")))

    # A port that is none is refused in the window's language, and nothing changes at the daemon.
    write("node.port", "0")
    push(until("the save button", lambda: named_button(text("action.save"))), "the save button")
    until(f"the dialog to say {text('node.problem.port')!r}", lambda: said(text("node.problem.port")))
    if core_ask(endpoint, "node_details", {"nodeId": identity})["port"] != 11111:
        fail("a port of 0 was saved")

    # Another name, server and port are saved: the daemon has them, and the list shows the new name.
    write("node.name", "Renamed")
    write("node.server", "example.org")
    write("node.port", "8443")
    push(until("the save button", lambda: named_button(text("action.save"))), "the save button")

    def saved() -> bool:
        now = core_ask(endpoint, "node_details", {"nodeId": identity})
        return (now["name"], now["server"], now["port"]) == ("Renamed", "example.org", 8443)

    until("the daemon to have the node's new name, server and port", saved)
    until("the list to show the node as 'Renamed'", lambda: item("Renamed") is not None and item("Test") is None)
    until("the refusal to be gone", lambda: said(text("node.problem.port")) is None)
    link = core_ask(endpoint, "node_details", {"nodeId": identity})["link"]
    if link == details["link"]:
        fail("the share link is the same after the node's server changed")
    until("the dialog to show the new share link", lambda: said(link))

    if shots:
        picture = os.path.join(shots, "core-node-zh-light.png")
        subprocess.run(
            [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--page", "proxies",
             "--show", "node", "--screenshot", picture],
            check=True,
            timeout=60,
        )
        if not os.path.getsize(picture):
            fail(f"{picture} is empty")

    # Remove: asked first, and "cancel" leaves the node where it is.
    heading = text("node.remove.confirm").replace("{0}", "Renamed")
    push(until("the remove button", lambda: named_button(text("node.remove"))), "the remove button")
    push(question(heading, text("action.cancel")), "the cancel button")
    until("the question to be gone", lambda: said(heading) is None)
    if "Renamed" not in nodes():
        fail("cancelling the removal removed the node")
    push(until("the remove button", lambda: named_button(text("node.remove"))), "the remove button")
    push(question(heading, text("subscriptions.remove")), "the remove answer")
    until("the daemon to have removed the node", lambda: "Renamed" not in nodes())
    until("the node's row and its dialog to be gone",
          lambda: item("Renamed") is None and box("node.name") is None)
    return f"node 'Test': shown, port 0 refused, saved as 'Renamed', removed ({len(nodes())} left)"


# What the script's own subscription server hands out: one node at first, two from the second download on.
THIRD_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.20:11111#Alpha"
FOURTH_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.21:11111#Beta"
# 1000 bytes of 5000 used, and the last second of 2033-05-17 UTC as the end: the day it expires is the 18th.
USERINFO = "upload=100; download=900; total=5000; expire=1999999999"


def subscription_server():
    """A subscription on this machine. Returns the server, its link and the list its downloads are counted in."""
    hits: list[str] = []

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):  # noqa: N802
            hits.append(self.path)
            body = (THIRD_NODE if len(hits) == 1 else THIRD_NODE + "\n" + FOURTH_NODE).encode()
            self.send_response(200)
            self.send_header("content-type", "text/plain; charset=utf-8")
            self.send_header("content-length", str(len(body)))
            self.send_header("subscription-userinfo", USERINFO)
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}/nodes", hits


def check_subscriptions(app, binary: str, endpoint: str, text, press, shots: str | None) -> str:
    """The list of subscriptions against the real daemon: what a row says, update, rename, remove."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def listed() -> list[dict]:
        return core_ask(endpoint, "subscriptions", {})["subscriptions"]

    def one(identity: str) -> dict | None:
        return next((row for row in listed() if row["id"] == identity), None)

    def rows() -> list:
        found = next(
            (
                node
                for node, _ in walk(app)
                if role(node) == "list" and node.get_name() == text("proxies.subscriptions") and showing(node)
            ),
            None,
        )
        if found is None:
            return []
        return [node for node, _ in walk(found) if role(node) == "list item" and showing(node)]

    def says(row) -> list[str]:
        return [node.get_name() or "" for node, _ in walk(row) if role(node) == "label" and showing(node)]

    def row(title: str):
        return next((found for found in rows() if title in says(found)), None)

    def row_button(title: str, wording_id: str):
        """The button of that name in the row of that title, once it can be pressed."""

        def probe():
            found = row(title)
            if found is None:
                return None
            for node, _ in walk(found):
                if role(node) in ("push button", "button") and node.get_name() == text(wording_id) \
                        and showing(node) and node.get_state_set().contains(Atspi.StateType.SENSITIVE):
                    return node
            return None

        return until(f"the button {text(wording_id)!r} of the subscription {title!r}", probe)

    def push(node, what: str) -> None:
        action = node.get_action_iface()
        if action is None or not action.do_action(0):
            fail(f"{what} could not be pressed through the accessibility interface")

    def question(heading: str, answer: str):
        """The button of that name in the question under that heading, not one of the same name elsewhere."""

        def probe():
            asked = next(
                (node for node, _ in walk(app) if role(node) == "label" and node.get_name() == heading
                 and showing(node)),
                None,
            )
            # Upwards from the heading to the first thing that also holds the question's "cancel".
            while asked is not None:
                buttons = [
                    node for node, _ in walk(asked)
                    if role(node) in ("push button", "button") and showing(node)
                ]
                if any(node.get_name() == text("action.cancel") for node in buttons):
                    return next((node for node in buttons if node.get_name() == answer), None)
                asked = asked.get_parent()
            return None

        return until(f"the answer {answer!r} to {heading!r}", probe)

    server, link, hits = subscription_server()
    try:
        before = {row["id"] for row in listed()}
        nodes_before = core_ask(endpoint, "proxies", {})["total"]
        core_ask(endpoint, "import_subscription", {"location": link})
        added = [row for row in listed() if row["id"] not in before]
        if len(added) != 1:
            fail(f"importing {link} added {len(added)} subscriptions at the daemon")
        mine = added[0]
        identity, title = mine["id"], mine["name"]
        expected = {"pasted": False, "refreshable": True, "nodes": 1, "used": 1000, "total": 5000,
                    "expireDate": "2033-05-18", "expired": False, "error": None}
        wrong = {name: mine.get(name) for name, value in expected.items() if mine.get(name) != value}
        if wrong:
            fail(f"the daemon describes the subscription from {link} with {wrong}, expected {expected}")

        press("proxies.subscriptions")
        until(f"the row of the subscription {title!r}", lambda: row(title))

        def details(*parts: str):
            return lambda: (lambda found: found is not None
                            and any(all(part in line for part in parts) for line in says(found)))(row(title))

        nodes = lambda count: (  # noqa: E731
            text("proxies.count.one") if count == 1 else text("proxies.count").replace("{0}", str(count))
        )
        used = text("subscriptions.usage").replace("{0}", "1000 B").replace("{1}", "4.9 KB")
        expires = text("subscriptions.expire").replace("{0}", "2033-05-18")
        until(f"the row to say {nodes(1)!r}, {used!r} and {expires!r} in one line", details(nodes(1), used, expires))

        # Pasted links have a row too, named in the window's language, and nothing to download again.
        pasted = until("the row of the pasted links", lambda: row(text("proxies.group.pasted")))
        if any(role(node) in ("push button", "button") and node.get_name() == text("subscriptions.update")
               and showing(node) for node, _ in walk(pasted)):
            fail("the pasted links offer to be updated")

        # Update: the server is asked again and now hands out two nodes.
        push(row_button(title, "subscriptions.update"), "the update button")
        until("the subscription to be downloaded again", lambda: len(hits) >= 2)
        until("the daemon to hold the subscription's two nodes", lambda: (one(identity) or {}).get("nodes") == 2)
        until(f"the row to say {nodes(2)!r}", details(nodes(2)))
        row_button(title, "subscriptions.update")

        # Rename: the question starts with the name as it is and takes another.
        renamed = "My nodes"
        push(row_button(title, "subscriptions.rename"), "the rename button")

        def name_box():
            for node, _ in walk(app):
                if node.get_name() != text("subscriptions.name") or not showing(node):
                    continue
                for candidate, _ in walk(node):
                    try:
                        iface = candidate.get_editable_text_iface()
                    except GLib.Error:
                        iface = None
                    if iface is not None:
                        return candidate, iface
            return None

        box, editable = until(f"the text box {text('subscriptions.name')!r}", name_box)
        text_iface = box.get_text_iface()
        if text_iface is not None:
            written = Atspi.Text.get_text(text_iface, 0, Atspi.Text.get_character_count(text_iface))
            if written != title:
                fail(f"the box for the new name starts with {written!r}, not {title!r}")
        if not editable.set_text_contents(renamed):
            fail("the box for the new name did not take a name through the accessibility interface")
        push(question(text("subscriptions.rename"), text("subscriptions.save")), "the save button")
        until(f"the daemon to call the subscription {renamed!r}", lambda: (one(identity) or {}).get("name") == renamed)
        until(f"the row of {renamed!r}", lambda: row(renamed) is not None and row(title) is None)

        if shots:
            picture = os.path.join(shots, "core-subscriptions-zh-light.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--page", "proxies",
                 "--show", "subscriptions", "--screenshot", picture],
                check=True,
                timeout=60,
            )
            if not os.path.getsize(picture):
                fail(f"{picture} is empty")

        # Remove: asked first, and "cancel" leaves everything as it is.
        heading = text("subscriptions.remove.confirm").replace("{0}", renamed)
        push(row_button(renamed, "subscriptions.remove"), "the remove button")
        push(question(heading, text("action.cancel")), "the cancel button")
        until("the question to be gone", lambda: not any(
            role(node) == "label" and node.get_name() == heading and showing(node) for node, _ in walk(app)))
        if one(identity) is None or row(renamed) is None:
            fail("cancelling the removal removed the subscription")
        push(row_button(renamed, "subscriptions.remove"), "the remove button")
        push(question(heading, text("subscriptions.remove")), "the remove answer")
        until("the daemon to have removed the subscription", lambda: one(identity) is None)
        until("the row to be gone", lambda: rows() and row(renamed) is None)
        until("the subscription's nodes to be gone",
              lambda: core_ask(endpoint, "proxies", {})["total"] == nodes_before)
        return f"subscription {title!r}: listed, updated ({len(hits)} downloads), renamed, removed"
    finally:
        server.shutdown()


# A subscription with rules and policy groups, as the script's own server hands it out.
ROUTED = """\
proxies:
  - name: HK
    type: ss
    server: 203.0.113.30
    port: 11111
    cipher: aes-256-gcm
    password: f43c0eee-13b9-4f07-bec9-d4b744141503
  - name: JP
    type: ss
    server: 203.0.113.31
    port: 11112
    cipher: aes-256-gcm
    password: f43c0eee-13b9-4f07-bec9-d4b744141504
proxy-groups:
  - name: Proxy
    type: select
    proxies:
      - Auto
      - HK
      - DIRECT
  - name: Auto
    type: url-test
    proxies:
      - JP
      - HK
    url: http://www.gstatic.com/generate_204
    interval: 300
rules:
  - DOMAIN-SUFFIX,example.org,DIRECT
  - MATCH,Proxy
"""


def routed_server():
    """A subscription with policy groups on this machine. Returns the server and its link."""

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):  # noqa: N802
            body = ROUTED.encode()
            self.send_response(200)
            self.send_header("content-type", "text/yaml; charset=utf-8")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}/routed"


def check_groups(app, binary: str, endpoint: str, text, press, shots: str | None) -> str:
    """The policy groups against the real daemon: what a row says, and choosing a member of a group."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def group(tag: str) -> dict | None:
        return next((row for row in core_ask(endpoint, "groups", {})["groups"] if row["tag"] == tag), None)

    def listing(name: str):
        """The list under that name that is on the screen now."""
        return next(
            (node for node, _ in walk(app) if role(node) == "list" and node.get_name() == name and showing(node)),
            None,
        )

    def rows(name: str) -> list:
        found = listing(name)
        if found is None:
            return []
        return [node for node, _ in walk(found) if role(node) == "list item" and showing(node)]

    def says(row) -> list[str]:
        return [node.get_name() or "" for node, _ in walk(row) if role(node) == "label" and showing(node)]

    def row(tag: str):
        return next((found for found in rows(text("proxies.groups")) if tag in says(found)), None)

    def chooser(tag: str):
        """The button that opens the members of that group. It is called by the group's name: the row names
        the widget that pressing it activates after its title."""
        found = row(tag)
        if found is None:
            return None
        return next(
            (node for node, _ in walk(found)
             if role(node) in ("push button", "button") and node.get_name() == tag and showing(node)),
            None,
        )

    def buttons(tag: str) -> list:
        found = row(tag)
        return [] if found is None else [
            node for node, _ in walk(found) if role(node) in ("push button", "button") and showing(node)
        ]

    def opener():
        """The page's button that opens the groups, if it is on the screen."""
        return next(
            (node for node, _ in walk(app)
             if role(node) in ("push button", "button") and node.get_name() == text("proxies.groups")
             and showing(node)),
            None,
        )

    if opener() is not None:
        fail("the page offers policy groups before a subscription with groups is in use")
    server, link = routed_server()
    try:
        before = {row["id"] for row in core_ask(endpoint, "subscriptions", {})["subscriptions"]}
        core_ask(endpoint, "import_subscription", {"location": link})
        added = [row["id"] for row in core_ask(endpoint, "subscriptions", {})["subscriptions"]
                 if row["id"] not in before]
        if len(added) != 1:
            fail(f"importing {link} added {len(added)} subscriptions at the daemon")
        proxy = group("Proxy")
        if proxy is None or not proxy["choosable"] or proxy["selectedLabel"] != "Auto":
            fail(f"the daemon describes the group Proxy of {link} as {proxy}")
        automatic = group("Auto")
        if automatic is None or automatic["choosable"] or automatic["kind"] != "auto":
            fail(f"the daemon describes the group Auto of {link} as {automatic}")

        until("the page to offer the policy groups", opener)
        press("proxies.groups")
        using = text("groups.kind.select") + " · " + text("groups.using").replace("{0}", "Auto")
        until(f"the row of Proxy to say {using!r}", lambda: (lambda found: found is not None
                                                             and using in says(found))(row("Proxy")))
        until("the row of Auto to say that the group chooses the fastest",
              lambda: (lambda found: found is not None
                       and any(line.startswith(text("groups.kind.auto")) for line in says(found)))(row("Auto")))
        # Only a group the user chooses in opens its members.
        if buttons("Auto"):
            fail("the group Auto, which chooses by itself, offers to choose a member")

        button = until("the button that opens the members of Proxy", lambda: chooser("Proxy"))
        action = button.get_action_iface()
        if action is None or not action.do_action(0):
            fail("the members of Proxy could not be opened through the accessibility interface")
        wanted = [member["label"] for member in proxy["members"]]
        try:
            until(f"the members {wanted} of Proxy", lambda: [node.get_name() for node in rows("Proxy")] == wanted)
        except SystemExit:
            # What the window shows instead, for whoever reads the log.
            dump(app)
            raise

        def chosen() -> list[str]:
            return [node.get_name() for node in rows("Proxy")
                    if node.get_state_set().contains(Atspi.StateType.SELECTED)]

        until("the member Auto to be the selected one", lambda: chosen() == ["Auto"])
        # Choosing a member changes the selection state, and the list may be rebuilt: wait for the one that is
        # on the screen now instead of assuming the node found a moment ago is still there.
        try:
            members = until("the list of the members of Proxy", lambda: listing("Proxy"))
        except SystemExit:
            dump(app)
            raise
        selection = members.get_selection_iface()
        if selection is None:
            dump(app)
            fail("the members of a group cannot be chosen through the accessibility interface")
        if not selection.select_child(wanted.index("HK")):
            fail("choosing the member HK was refused")
        until("the daemon to use HK in the group Proxy",
              lambda: (group("Proxy") or {}).get("selectedLabel") == "HK")
        until("the member HK to be the selected one", lambda: chosen() == ["HK"])

        if shots:
            picture = os.path.join(shots, "core-groups-zh-light.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--page", "proxies",
                 "--show", "groups", "--screenshot", picture],
                check=True,
                timeout=60,
            )
            if not os.path.getsize(picture):
                fail(f"{picture} is empty")

        # Without the subscription there are no groups: the dialog goes, and the page's button with it.
        core_ask(endpoint, "remove_subscription", {"id": added[0]})
        until("the daemon to have no policy groups", lambda: not core_ask(endpoint, "groups", {})["groups"])
        until("the members and the groups to be gone",
              lambda: listing("Proxy") is None and listing(text("proxies.groups")) is None)
        until("the page to offer no policy groups", lambda: opener() is None)
        return f"groups {[row['tag'] for row in (proxy, automatic)]}: listed, chose 'HK' in 'Proxy', gone"
    finally:
        server.shutdown()


def held_server():
    """A TCP server on this machine that keeps open whatever connects to it. Returns the listener."""
    listener = socket.create_server(("127.0.0.1", 0))
    held = []

    def accept():
        while True:
            try:
                channel, _ = listener.accept()
            except OSError:
                return
            held.append(channel)

    Thread(target=accept, daemon=True).start()
    return listener


def through_proxy(proxy: int, host: str, port: int) -> socket.socket:
    """A connection to host:port through the engine's local proxy, left open."""
    channel = socket.create_connection(("127.0.0.1", proxy), timeout=WAIT)
    channel.sendall(f"CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n".encode())
    head = b""
    while b"\r\n\r\n" not in head:
        chunk = channel.recv(4096)
        if not chunk:
            fail(f"the engine's proxy closed the connection to {host}:{port} before it answered: {head!r}")
        head += chunk
    status = head.split(b"\r\n", 1)[0].split()
    if len(status) < 2 or status[1] != b"200":
        fail(f"the engine's proxy answered the connection to {host}:{port} with {head!r}")
    return channel


def ended(channel: socket.socket) -> bool:
    """Whether the other side has closed that connection."""
    channel.settimeout(0.2)
    try:
        return channel.recv(4096) == b""
    except TimeoutError:
        return False
    except OSError:
        return True


def check_settings(binary: str, endpoint: str, wording: dict, shots: str | None) -> str:
    """The settings window against the real daemon: opened as the main menu opens it (here by `--page settings`),
    each tab has its controls, a switch changes what the daemon holds, and what the daemon holds shows on the switch."""
    language = "zh"
    text = lambda key: wording[key][language]  # noqa: E731
    controls = ("toggle button", "radio button", "check box", "switch", "push button", "button", "combo box", "link")

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def run_tab(tab: str, body) -> None:
        window = subprocess.Popen(
            [binary, "--language", language, "--theme", "light", "--page", "settings", "--settings-tab", tab,
             "--socket", endpoint]
        )
        try:
            app = until("the window on the accessibility bus", lambda: application(window.pid))

            def named(wording_id: str, roles=controls, formatted: str | None = None):
                wanted = formatted if formatted is not None else text(wording_id)
                return next(
                    (n for n, _ in walk(app) if (roles is None or role(n) in roles) and n.get_name() == wanted and showing(n)), None
                )

            def ready(wording_id: str, roles=controls, formatted: str | None = None):
                try:
                    return until(
                        f"the control {wording_id!r} on the tab {tab!r} to be ready",
                        lambda: (lambda found: found if found is not None and found.get_state_set().contains(Atspi.StateType.SENSITIVE) else None)(
                            named(wording_id, roles, formatted)
                        ),
                    )
                except SystemExit:
                    # What the tree holds under that name, to say why it was not found.
                    wanted = formatted if formatted is not None else text(wording_id)
                    for node, _ in walk(app):
                        if wanted in (node.get_name() or ""):
                            print(f"  in the tree: {role(node)!r} {node.get_name()!r} showing={showing(node)}", file=sys.stderr)
                    raise

            def operate(wording_id: str, **more) -> None:
                node = ready(wording_id, **more)
                try:
                    action = node.get_action_iface()
                    count = action.get_n_actions() if action is not None else 0
                except GLib.GError:
                    count = 0
                if count == 0:
                    # GTK 4 gives a check box no action: operate it by keyboard and prove the new state.
                    if role(node) != "check box":
                        fail(f"the control {wording_id!r} has no action to operate it with")
                    was = node.get_state_set().contains(Atspi.StateType.CHECKED)
                    operate_by_keyboard(node, wording_id)
                    until(f"the check box {wording_id!r} to be {'unchecked' if was else 'checked'} after the space key",
                          lambda: node.get_state_set().contains(Atspi.StateType.CHECKED) != was)
                    return
                if not action.do_action(0):
                    fail(f"the control {wording_id!r} could not be operated through the accessibility interface")

            def flips(wording_id: str, read) -> None:
                """Switching it changes what the daemon holds, and switching it back puts that back."""
                before = until(f"the daemon to answer for {wording_id!r}", lambda: (lambda value: (value,))(read()))[0]
                operate(wording_id)
                until(f"the daemon to take {wording_id!r}", lambda: read() != before)
                until(f"the switch {wording_id!r} to show it",
                      lambda: (lambda n: n is not None and n.get_state_set().contains(Atspi.StateType.CHECKED) == (not before))(named(wording_id)))
                operate(wording_id)
                until(f"the daemon to put {wording_id!r} back", lambda: read() == before)

            def label(wanted: str):
                return next(
                    (n for n, _ in walk(app) if role(n) == "label" and (n.get_name() or "") == wanted and showing(n)), None
                )

            strip_names = {text(f"settings.tab.{t}") for t in ("general", "network", "appearance", "notifications", "privacy", "advanced")}
            # The tab the window opened on is the checked one of the strip, and no other tab is.
            until(
                f"the tab {tab!r} to be the checked one of the strip",
                lambda: (lambda tabs: tabs if tabs == [text(f"settings.tab.{tab}")] else None)(
                    sorted(
                        {
                            n.get_name()
                            for n, _ in walk(app)
                            if role(n) == "toggle button"
                            and n.get_name() in strip_names
                            and showing(n)
                            # GTK 4 reports a toggle button that is on as pressed (GTK_ACCESSIBLE_STATE_PRESSED).
                            and (n.get_state_set().contains(Atspi.StateType.PRESSED)
                                 or n.get_state_set().contains(Atspi.StateType.CHECKED))
                        }
                    )
                ),
            )
            body(app, text, named, ready, operate, flips, label)
            if shots:
                picture = os.path.join(shots, f"settings-{tab}-zh-light.png")
                subprocess.run(
                    [binary, "--language", language, "--theme", "light", "--page", "settings", "--settings-tab", tab,
                     "--socket", endpoint, "--screenshot", picture],
                    check=True,
                    timeout=60,
                )
                if not os.path.getsize(picture):
                    fail(f"{picture} is empty")
        finally:
            stop(window)

    def snapshot() -> dict:
        return core_ask(endpoint, "runtime_snapshot", {})

    def health() -> dict:
        return core_ask(endpoint, "health_status", {})

    def general(app, text, named, ready, operate, flips, label):
        flips("settings.start_after_login", lambda: bool(snapshot()["startAfterLogin"]))
        flips("settings.auto_connect", lambda: bool(snapshot()["autoConnect"]))
        # What the core keeps for the three switches and for TUN mode (disconnected, TUN mode is only saved).
        flips("settings.auto_update_subscriptions", lambda: bool(snapshot()["autoSubscriptionRefresh"]))
        flips("settings.auto_recover", lambda: bool(snapshot()["autoRecoverCore"]))
        flips("settings.auto_fastest", lambda: bool(snapshot()["autoSelectFastestNode"]))
        flips("settings.tun", lambda: bool(snapshot()["tunModeEnabled"]))
        ready("settings.mode", roles=("combo box",))
        ready("settings.terms")
        ready("settings.privacy_policy")
        until("the version of the core", lambda: label(text("settings.version")))
        # The check for a newer version (docs/network-behavior.md): the button answers with one of the three results
        # whether or not the machine reaches the download page, and nothing is shown before it is pressed.
        if label(text("settings.update.checking")) is not None:
            fail("the window says it is checking before the button is pressed")
        operate("settings.update_check")
        results = [text(f"settings.update.{key}").split("{0}")[0] for key in ("current", "available", "failed")]

        def update_result():
            return next(
                (n for n, _ in walk(app)
                 if role(n) == "label" and showing(n) and any((n.get_name() or "").startswith(r) for r in results)),
                None,
            )

        until("the result of the check for a newer version", update_result)
        # The start of the line, not any part of it: "已是最新版本 1.0" holds "新版本 " inside it.
        if (update_result().get_name() or "").startswith(text("settings.update.available").split("{0}")[0]):
            ready("settings.update.open")

    def network(app, text, named, ready, operate, flips, label):
        flips("settings.block_quic", lambda: bool(snapshot()["blockQuic"]))
        flips("settings.on_demand.enabled", lambda: bool(core_ask(endpoint, "on_demand_settings", {})["enabled"]))
        # A rule the daemon holds is listed, with the button that deletes it; deleting it changes the daemon.
        core_ask(endpoint, "on_demand_settings", {"update": {
            "enabled": False, "wifi": [{"ssid": "Home", "action": "connect"}],
            "otherWifi": "connect", "cellular": "connect", "other": "connect"}})
        operate("settings.on_demand.remove", formatted=wording["settings.on_demand.remove"][language].replace("{0}", "Home"))
        until("the rule to be gone from the daemon",
              lambda: core_ask(endpoint, "on_demand_settings", {})["wifi"] == [])
        until("the line that says there are no rules", lambda: label(text("settings.on_demand.empty")))
        ready("settings.on_demand_add")
        ready("settings.on_demand", roles=("list",))
        # Gateway mode: a native switch that waits while nothing is connected, says why, and the core refuses it with a
        # coded error; the explanation of what it does is on the page.
        gateway = until("the gateway switch", lambda: named("settings.gateway", roles=("switch", "toggle button", "check box")))
        if gateway.get_state_set().contains(Atspi.StateType.SENSITIVE):
            fail("the gateway switch can be used while nothing is connected")
        if gateway.get_action_iface() is None:
            fail("the gateway switch offers no action")
        until("the reason the gateway cannot be turned on", lambda: label(text("gateway.reason.not_connected")))
        until("the gateway's explanation", lambda: label(text("gateway.note")))
        status = core_ask(endpoint, "gateway_status", {})
        if status.get("on") or status.get("available") or status.get("reason") != "not_connected" or status.get("dns") != "198.18.0.2":
            fail(f"the daemon's gateway status is not 'off, not connected': {status}")
        _, refusal = core_try(endpoint, "set_gateway", {"enabled": True})
        if refusal is None or not refusal.startswith("error.gateway_not_connected: "):
            fail(f"turning the gateway on while disconnected was not refused with its code: {refusal!r}")
        operate("settings.restore_network")
        until("the window to say the network settings were restored", lambda: label(text("settings.restore.done")))

    def appearance(app, text, named, ready, operate, flips, label):
        ready("settings.appearance", roles=("combo box",))
        ready("settings.language", roles=("combo box",))

    def notifications(app, text, named, ready, operate, flips, label):
        def any_on() -> bool:
            now = core_ask(endpoint, "notification_settings", {"language": language})
            return any(now.get(key, True) for key in ("scripts", "connection", "subscriptions"))

        flips("settings.notifications", any_on)

    def privacy(app, text, named, ready, operate, flips, label):
        flips("settings.crash_reports", lambda: bool(health()["crashReports"]))
        until("the install check", lambda: label(text("settings.integrity")))
        until("the startup time", lambda: label(text("settings.cold_start")))

    def agent_access() -> dict:
        return core_ask(endpoint, "agent_access", {})

    def mcp_tool():
        """The program AI tools run, next to the window's own (built here when the job did not build it yet)."""
        program = os.path.join(os.path.dirname(os.path.abspath(binary)), "anixops-mcp")
        if not os.path.exists(program):
            subprocess.run(["cargo", "build", "--locked", "-p", "client-mcp", "--bin", "anixops-mcp", "--release"],
                           check=True, timeout=1800)
        if not os.path.exists(program):
            fail(f"{program} does not exist")
        return program

    def mcp_payload(name: str, arguments: dict) -> str:
        lines = [
            {"jsonrpc": "2.0", "id": 0, "method": "initialize",
             "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "ci", "version": "1"}}},
            {"jsonrpc": "2.0", "method": "notifications/initialized"},
            {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": arguments}},
        ]
        return "".join(json.dumps(line) + "\n" for line in lines)

    def mcp_spawn(name: str, arguments: dict):
        """An AI tool's call that may wait for the user: started, to be finished with `mcp_result`."""
        process = subprocess.Popen([mcp_tool(), "--socket", endpoint], stdin=subprocess.PIPE,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        process.stdin.write(mcp_payload(name, arguments))
        process.stdin.close()
        return process

    def mcp_result(process, name: str) -> dict:
        try:
            out, err = process.communicate(timeout=120)
        except subprocess.TimeoutExpired:
            process.kill()
            fail(f"anixops-mcp did not answer {name}")
        if process.returncode != 0:
            fail(f"anixops-mcp ended with {process.returncode}: {err}")
        for line in out.splitlines():
            message = json.loads(line)
            if message.get("id") == 1:
                return message["result"]
        fail(f"anixops-mcp gave no result for {name}: {out}")

    def mcp_call(name: str, arguments: dict) -> dict:
        return mcp_result(mcp_spawn(name, arguments), name)

    def mcp_get_status() -> dict:
        """What an AI tool gets from `get_status` while the daemon is the one the window talks to."""
        return mcp_call("get_status", {})

    def advanced(app, text, named, ready, operate, flips, label):
        until("the core's state", lambda: label(text("settings.core_status")))
        until("the system proxy's state", lambda: label(text("settings.system_proxy_status")))
        flips("settings.metrics", lambda: bool(health()["metricsEnabled"]))
        ready("settings.validate")
        ready("settings.restart_core")
        # The command-line tool (docs/desktop-cli.md): its place is shown, and the copy button says it copied.
        until("the tool's place", lambda: label(text("settings.cli_location")))
        operate("settings.cli_copy")
        until("the copy button to say it copied", lambda: label(text("settings.cli_copied")))

        def dropdown(wording_id: str):
            """The combo box named with the title of its row (not with the value it shows)."""
            wanted = text(wording_id)
            return next((n for n, _ in walk(app) if role(n) == "combo box" and n.get_name() == wanted
                         and n.get_state_set().contains(Atspi.StateType.SHOWING)), None)

        # External tool access: off at first, and the content level waits for reading to be on.
        until("the access switch", lambda: ready("settings.agent_access"))
        if agent_access() != {"read": False, "act": False, "content": "summary"}:
            fail(f"AI tool access is not off by default: {agent_access()}")
        try:
            content = until("the content level", lambda: dropdown("settings.agent_content"))
        except SystemExit:
            # Say what the tree holds, so that the next run shows the role and name the drop-down really has.
            wanted = text("settings.agent_content")
            print(f"  nodes named like {wanted!r}:", file=sys.stderr)
            for node, depth in walk(app):
                if wanted in (node.get_name() or ""):
                    states = node.get_state_set()
                    print(f"    {'  ' * 0}{role(node)!r} {node.get_name()!r} depth={depth} "
                          f"showing={states.contains(Atspi.StateType.SHOWING)} "
                          f"sensitive={states.contains(Atspi.StateType.SENSITIVE)} "
                          f"children={[(role(c), c.get_name()) for c in children(node)]}", file=sys.stderr)
            print("  the tree of the window, showing nodes only:", file=sys.stderr)
            for node, depth in walk(app):
                if node.get_state_set().contains(Atspi.StateType.SHOWING):
                    print(f"    {'  ' * depth}{role(node)}: {node.get_name()!r}", file=sys.stderr)
            raise
        if content.get_state_set().contains(Atspi.StateType.SENSITIVE):
            fail("the content level is offered while reading is off")
        core_ask(endpoint, "clear_agent_access_log", {})
        denied = mcp_get_status()
        if denied.get("isError") is not True or "has not allowed access by AI tools" not in denied["content"][0]["text"]:
            fail(f"an AI tool was answered while the switch was off: {denied}")
        try:
            until("the log to list the refused request", lambda: label(text("settings.agent_log.outcome.refused")))
        except SystemExit:
            # Say what the log holds and what the daemon has recorded, so that the next run shows which side lacks it.
            print(f"  the daemon's log: {core_ask(endpoint, 'agent_access_log', {})}", file=sys.stderr)
            wanted = text("settings.agent_log.outcome.refused")
            heading = text("settings.agent_log")
            print(f"  looked for a label named {wanted!r}; nodes named like it or like {heading!r}, and the list rows:", file=sys.stderr)
            for node, depth in walk(app):
                name = node.get_name() or ""
                if wanted in name or heading in name or role(node) == "list item":
                    states = node.get_state_set()
                    print(f"    {'  ' * 0}{role(node)!r} {name!r} depth={depth} "
                          f"showing={states.contains(Atspi.StateType.SHOWING)} "
                          f"children={[(role(c), c.get_name()) for c in children(node)]}", file=sys.stderr)
            raise
        # The window's switch is what lets AI tools in: on, the tool reads the state; off, it is refused again.
        operate("settings.agent_access")
        until("the daemon to allow AI tools to read", lambda: agent_access()["read"] is True)
        until("the content level to be offered", lambda: (lambda n: n is not None and n.get_state_set().contains(Atspi.StateType.SENSITIVE))(
            dropdown("settings.agent_content")))
        if agent_access()["act"] is not False:
            fail("turning reading on allowed actions")
        allowed = mcp_get_status()
        if allowed.get("isError") is not False or '"connection"' not in allowed["content"][0]["text"]:
            fail(f"an AI tool was not answered after the window's switch was turned on: {allowed}")
        until("the log to list the answered request", lambda: label(text("settings.agent_log.outcome.allowed")))

        # Actions: off until the switch of the window turns them on; then each one waits for the user in a dialog
        # of the window. Allowing with the 15-minute box lets the next of its kind through; turning the switch
        # off ends that; refusing leaves everything as it was.
        def mode() -> str:
            return json.loads(mcp_get_status()["content"][0]["text"])["mode"]

        refused = mcp_call("set_mode", {"mode": "direct"})
        if refused.get("isError") is not True or "has not allowed actions by AI tools" not in refused["content"][0]["text"]:
            fail(f"an action was not refused while the action switch was off: {refused}")
        operate("settings.agent_act")
        until("the daemon to allow AI tools to ask for actions", lambda: agent_access()["act"] is True)
        asked = mcp_spawn("set_mode", {"mode": "direct"})
        until("the dialog that asks about the action", lambda: ready("agent_confirm.allow"))
        until("the action in words", lambda: label(wording["agent_confirm.action.set_mode"][language].replace(
            "{0}", wording["network.routing.direct"][language])))
        until("the 15-minute box", lambda: ready("agent_confirm.grant", roles=("check box",)))
        operate("agent_confirm.grant", roles=("check box",))
        operate("agent_confirm.allow")
        allowed_action = mcp_result(asked, "set_mode")
        if allowed_action.get("isError") is not False or mode() != "direct":
            fail(f"an allowed action was not taken: {allowed_action}")
        # Under the 15-minute allowance the next action of its kind asks nobody.
        under_grant = mcp_call("set_mode", {"mode": "global"})
        if under_grant.get("isError") is not False or mode() != "global":
            fail(f"an action under the 15-minute allowance was not taken: {under_grant}")
        until("the log to list the action under the allowance", lambda: label(text("settings.agent_log.outcome.granted")))
        # Turning the action switch off ends the allowance.
        operate("settings.agent_act")
        until("the daemon to refuse actions again", lambda: agent_access()["act"] is False)
        operate("settings.agent_act")
        until("the daemon to allow actions again", lambda: agent_access()["act"] is True)
        declined = mcp_spawn("set_mode", {"mode": "rule"})
        until("the dialog that asks about the next action", lambda: ready("agent_confirm.deny"))
        operate("agent_confirm.deny")
        declined = mcp_result(declined, "set_mode")
        if declined.get("isError") is not True or mode() != "global":
            fail(f"a refused action was taken or was not refused: {declined}")
        until("the log to list the refused action", lambda: label(text("settings.agent_log.outcome.denied")))
        operate("settings.agent_act")
        until("the daemon to turn actions off", lambda: agent_access()["act"] is False)
        core_ask(endpoint, "set_routing_mode", {"mode": "rule"})

        operate("settings.agent_access")
        until("the daemon to refuse AI tools again", lambda: agent_access()["read"] is False)
        again = mcp_get_status()
        if again.get("isError") is not True:
            fail(f"an AI tool was answered after the window's switch was turned off: {again}")
        # The configuration is copied; the log is cleared from the window.
        operate("settings.agent_config")
        until("the copy button to say it copied", lambda: label(text("settings.agent_config.copied")))
        # The window rebuilds the log's list (and so the clear button) when the daemon's log changed since its last
        # poll, and a GtkButton fires `clicked` 250 ms after an accessibility "click" action: a button that is
        # replaced inside that gap never clicks. The refused request just above is such a change, so the press is
        # repeated on a freshly found button until the daemon's log is empty, a bounded number of times.
        cleared = []
        for attempt in range(1, 6):
            operate("settings.agent_log.clear")
            deadline = time.monotonic() + 4.0
            while time.monotonic() < deadline:
                cleared = core_ask(endpoint, "agent_access_log", {})
                if cleared == []:
                    break
                time.sleep(0.1)
            if cleared == []:
                break
        if cleared != []:
            fail(f"the daemon's log was not empty after 5 presses of {text('settings.agent_log.clear')!r}; "
                 f"agent_access_log returned {cleared!r}")
        until("the line that says nothing was asked", lambda: label(text("settings.agent_log.empty")))

    for tab, body in (("general", general), ("network", network), ("appearance", appearance),
                      ("notifications", notifications), ("privacy", privacy), ("advanced", advanced)):
        run_tab(tab, body)
    return "settings window (6 tabs)"


def check_connections(app, binary: str, endpoint: str, text, press, shots: str | None) -> str:
    """The list of open connections against the real daemon, while it is connected: two connections held
    open through the engine are listed, searched, closed one by one and all at once."""

    def showing(node) -> bool:
        return node.get_state_set().contains(Atspi.StateType.SHOWING)

    def open_now(query: str = "") -> dict:
        return core_ask(endpoint, "connections", {"query": query})

    def listing():
        return next(
            (node for node, _ in walk(app)
             if role(node) == "list" and node.get_name() == text("overview.connections") and showing(node)),
            None,
        )

    def rows() -> list:
        found = listing()
        if found is None:
            return []
        return [node for node, _ in walk(found) if role(node) == "list item" and showing(node)]

    def says(row) -> list[str]:
        return [node.get_name() or "" for node, _ in walk(row) if role(node) == "label" and showing(node)]

    def titles() -> list[str]:
        """Where each listed connection goes: the first thing its row says."""
        return [(says(row) or [""])[0] for row in rows()]

    def said(sentence: str):
        return next(
            (node for node, _ in walk(app)
             if role(node) == "label" and node.get_name() == sentence and showing(node)),
            None,
        )

    def named_button(name: str, inside=None):
        return next(
            (node for node, _ in walk(inside or app)
             if role(node) in ("push button", "button") and node.get_name() == name and showing(node)
             and node.get_state_set().contains(Atspi.StateType.SENSITIVE)),
            None,
        )

    def push(node, what: str) -> None:
        action = node.get_action_iface()
        if action is None or not action.do_action(0):
            fail(f"{what} could not be pressed through the accessibility interface")

    def search(value: str) -> None:
        name = text("connections.search")

        def probe():
            for node, _ in walk(app):
                if node.get_name() != name or not showing(node):
                    continue
                for candidate, _ in walk(node):
                    try:
                        writer = candidate.get_editable_text_iface()
                    except GLib.Error:
                        writer = None
                    if writer is not None:
                        return writer
            return None

        if not until(f"the text box {name!r}", probe).set_text_contents(value):
            fail(f"the text box {name!r} did not take {value!r} through the accessibility interface")

    def count(total: int, shown: int | None = None) -> str:
        if shown is not None:
            return text("connections.count.shown").replace("{0}", str(shown)).replace("{1}", str(total))
        return text("connections.count.one") if total == 1 else text("connections.count").replace("{0}", str(total))

    def listed(query: str = ""):
        """What the daemon lists, once the dialog lists the same and counts it the same."""
        answer = open_now(query)
        wanted = [row["target"] for row in answer["connections"]]
        counted = count(answer["total"], len(wanted) if query else None)
        return answer if titles() == wanted and said(counted) is not None else None

    address = core_ask(endpoint, "runtime_snapshot", {})["core"].get("detail") or ""
    if not re.fullmatch(r"127\.0\.0\.1:\d+", address):
        fail(f"the daemon says that its engine listens at {address!r}")
    proxy = int(address.rsplit(":", 1)[1])
    listener = held_server()
    port = listener.getsockname()[1]
    by_name, by_address = f"localhost:{port}", f"127.0.0.1:{port}"
    channels = {}
    try:
        channels[by_address] = through_proxy(proxy, "127.0.0.1", port)
        channels[by_name] = through_proxy(proxy, "localhost", port)
        until(
            f"the daemon to list the connections to {by_address} and {by_name}",
            lambda: {by_name, by_address} <= {row["target"] for row in open_now()["connections"]},
        )

        # The overview's row that counts the connections opens their list.
        press("overview.connections.open")
        try:
            answer = until("the dialog to list what the daemon lists", listed)
        except SystemExit:
            dump(app)
            raise
        for row in answer["connections"]:
            # Under where it goes, a row says by which rule and through which exit.
            drawn = next(found for found in rows() if (says(found) or [""])[0] == row["target"])
            how = " · ".join(part for part in (row["rule"], " → ".join(row["route"])) if part)
            if not any(how in line for line in says(drawn)[1:]):
                fail(f"the row of {row['target']} says {says(drawn)}, not {how!r}")
            if named_button(text("connections.close"), drawn) is None:
                fail(f"the row of {row['target']} has no button that closes the connection")

        # A search leaves the connections it names, and says how many of how many.
        search("localhost")
        until(f"the search to leave only {by_name}",
              lambda: titles() == [by_name] and listed("localhost") is not None)
        search("no such connection")
        until("the dialog to say that the search leaves nothing",
              lambda: not rows() and said(text("connections.no_match")) is not None)
        search("")
        until("the dialog to list every connection again", listed)

        if shots:
            picture = os.path.join(shots, "core-connections-zh-light.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--show", "connections",
                 "--screenshot", picture],
                check=True,
                timeout=60,
            )
            if not os.path.getsize(picture):
                fail(f"{picture} is empty")

        # Closing one connection ends that one, for the program that holds it too.
        drawn = next(found for found in rows() if (says(found) or [""])[0] == by_name)
        push(named_button(text("connections.close"), drawn), f"the button that closes {by_name}")
        until(f"the connection to {by_name} to be closed", lambda: ended(channels[by_name]))
        until(f"the dialog to list no connection to {by_name}",
              lambda: by_name not in titles() and by_address in titles() and listed() is not None)
        if ended(channels[by_address]):
            fail(f"closing the connection to {by_name} closed the one to {by_address} too")

        # "Close all" ends the rest.
        closer = until("the button that closes every connection",
                       lambda: named_button(text("connections.close_all")))
        push(closer, "the button that closes every connection")
        until(f"the connection to {by_address} to be closed", lambda: ended(channels[by_address]))
        until("the dialog to say that no connections are open",
              lambda: not rows() and said(text("connections.empty")) is not None
              and said(count(0)) is not None)
        if named_button(text("connections.close_all")) is not None:
            fail("the dialog offers to close every connection while none is open")

        # The dialog's own way out: the one button in it that is neither of the list's.
        dialog = closer
        while dialog is not None and role(dialog) != "dialog":
            dialog = dialog.get_parent()
        if dialog is None:
            dump(app)
            fail("the list of connections is not in a dialog")
        others = [
            node for node, _ in walk(dialog)
            if role(node) in ("push button", "button") and showing(node)
            and node.get_name() not in (text("connections.close_all"), text("connections.close"))
        ]
        if len(others) != 1:
            dump(app)
            fail(f"the dialog has {len(others)} buttons that could close it")
        push(others[0], "the button that closes the dialog")
        until("the dialog to be gone", lambda: said(text("connections.empty")) is None and listing() is None)
        return f"connections ({by_address}, {by_name}): listed, searched, closed one, closed all"
    finally:
        for channel in channels.values():
            channel.close()
        listener.close()


def check_activity(binary: str, endpoint: str, text, shots: str | None) -> str:
    """The activity and requests pages against the real daemon: every control of the page is there and named, the capture
    switch reaches the daemon and comes back, and the clear button and the log controls can be pressed."""
    window = subprocess.Popen(
        [binary, "--language", "zh", "--theme", "light", "--page", "activity", "--socket", endpoint]
    )
    try:
        app = until("the activity window on the accessibility bus", lambda: application(window.pid))
        # Capture belongs to the running engine: the daemon refuses it while disconnected, and the switch waits.
        core_ask(endpoint, "connect", {})
        # The engine is running before the page is asked: the daemon answers capture only from a running engine.
        until(
            "the daemon to be connected before the activity page is used",
            lambda: core_ask(endpoint, "runtime_snapshot", {}).get("connection") == "Connected",
        )

        def control(wording_id: str):
            def probe():
                for node, _ in walk(app):
                    if (
                        node.get_name() == text(wording_id)
                        and node.get_state_set().contains(Atspi.StateType.SHOWING)
                        and role(node) != "label"
                    ):
                        return node
                return None

            return until(f"the control {text(wording_id)!r} on the activity page", probe)

        def capturing() -> bool:
            answer = core_ask(endpoint, "runtime_control", {"request": {"cmd": "capture"}})
            return bool(answer.get("enabled"))

        for wording_id in (
            "activity.diagnostics", "activity.capture", "activity.capture_clear", "activity.export",
            "activity.session_save", "activity.sessions", "activity.logs", "activity.log_level",
            "activity.logs_clear", "activity.traffic_stats",
        ):
            control(wording_id)
        # The switch is enabled once the daemon has said whether it captures; a person waits for that too.
        def switch_enabled() -> bool:
            return control("activity.capture").get_state_set().contains(Atspi.StateType.SENSITIVE)

        deadline = time.monotonic() + WAIT
        while not switch_enabled() and time.monotonic() < deadline:
            time.sleep(0.1)
        if not switch_enabled():
            # What the page was told, for the log: the session and the capture the daemon answers now.
            switch_node = control("activity.capture")
            print(f"[activity] snapshot: {core_ask(endpoint, 'runtime_snapshot', {}).get('connection')!r}; "
                  f"capture: {core_ask(endpoint, 'runtime_control', {'request': {'cmd': 'capture'}})!r}; "
                  f"switch role {role(switch_node)!r} states {switch_node.get_state_set().get_states()!r}", flush=True)
            # What the page itself drew: the labels it writes in draw_session, draw_capture and capture_unavailable,
            # and the notice, so that the log says which of them ran.
            drawn = []
            for node, _ in walk(app):
                if role(node) == "label" and node.get_state_set().contains(Atspi.StateType.SHOWING):
                    label = node.get_name() or ""
                    if label:
                        drawn.append(label)
            print(f"[activity] labels shown: {drawn!r}", flush=True)
        until("the capture switch to be enabled", switch_enabled)
        switch = control("activity.capture")
        action = switch.get_action_iface()
        if action is None or not action.do_action(0):
            fail("the capture switch could not be operated through the accessibility interface")
        until("the daemon to capture after the switch was turned on", capturing)
        until("the switch to say it is on", lambda: control("activity.capture").get_state_set().contains(Atspi.StateType.CHECKED))
        if shots:
            picture = os.path.join(shots, "activity-capture-zh-light.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", "light", "--page", "activity", "--socket", endpoint,
                 "--size", "1080x1500", "--screenshot", picture],
                check=True,
                timeout=60,
            )
        action = control("activity.capture").get_action_iface()
        if action is None or not action.do_action(0):
            fail("the capture switch could not be turned off through the accessibility interface")
        until("the daemon to stop capturing after the switch was turned off", lambda: not capturing())
    finally:
        stop(window)
        # The pages after this one start from a daemon that is not connected (the settings window's gateway switch
        # waits and says why while nothing is connected), so what this page connected is undone here.
        core_ask(endpoint, "disconnect", {})
        until(
            "the daemon to be disconnected again after the activity page",
            lambda: core_ask(endpoint, "runtime_snapshot", {}).get("connection") != "Connected",
        )
    window = subprocess.Popen(
        [binary, "--language", "zh", "--theme", "light", "--page", "requests", "--socket", endpoint]
    )
    try:
        app = until("the requests window on the accessibility bus", lambda: application(window.pid))

        def named(wording_id: str, roles: tuple[str, ...] = ()):
            wanted = text(wording_id)
            deadline = time.monotonic() + WAIT
            while time.monotonic() < deadline:
                try:
                    for node, _ in walk(app):
                        if (
                            node.get_name() == wanted
                            and node.get_state_set().contains(Atspi.StateType.SHOWING)
                            and (not roles or role(node) in roles)
                        ):
                            return node
                except GLib.Error:
                    pass
                time.sleep(0.1)
            # What the tree held under that name, for the log, before failing.
            for node, _ in walk(app):
                if wanted in (node.get_name() or ""):
                    states = node.get_state_set()
                    print(f"[requests] {role(node)!r} {node.get_name()!r} showing="
                          f"{states.contains(Atspi.StateType.SHOWING)} sensitive={states.contains(Atspi.StateType.SENSITIVE)}",
                          flush=True)
            fail(f"timed out waiting for the control {wanted!r} on the requests page")

        for wording_id in (
            "requests.table", "requests.filter", "requests.count", "requests.quick_filter", "requests.inspector",
            "requests.inspector_tabs", "requests.replay", "requests.clear", "requests.scope",
        ):
            named(wording_id)
        description = named("requests.table").get_description() or ""
        if "j" not in description or "k" not in description:
            fail(f"the request list does not name its keys: {description!r}")
        if "Ctrl+R" not in (named("requests.replay").get_description() or ""):
            fail("the replay button does not name Ctrl+R")
        for tab, wording_id in (
            ("timeline", "requests.messages"), ("response", "requests.body"), ("connection", "requests.connection_raw"),
        ):
            # The tab button itself: the flow box cell that holds it takes the same name from its content.
            press_action = named(f"requests.tab.{tab}", ("toggle button",)).get_action_iface()
            if press_action is None or not press_action.do_action(0):
                fail(f"the tab {tab!r} could not be chosen through the accessibility interface")
            named(wording_id)
    finally:
        stop(window)
    return "activity (capture switch) and requests (table, tabs, keys)"


def check_extensions(binary: str, endpoint: str, text, shots: str | None) -> str:
    """The extensions page against the real daemon, in a window of its own: what the daemon holds (a decryption
    domain, a mapping, the phone capture's credentials) is on the page, the HTTPS decryption switch asks for the
    confirmation before the daemon turns decryption on, and the password switch changes what the daemon keeps."""
    window = subprocess.Popen([binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--page", "extensions"])
    try:
        app = until("the extensions window on the accessibility bus", lambda: application(window.pid))
        # The page's switches are the core's and are ready while the client is connected, as the overview's are.
        core_ask(endpoint, "connect", {})

        def named(wording_id: str, roles=None):
            wanted = text(wording_id)
            return next(
                (n for n, _ in walk(app) if n.get_name() == wanted and (roles is None or role(n) in roles)),
                None,
            )

        def present(wording_id: str):
            return until(f"the control {text(wording_id)!r}", lambda: named(wording_id))

        def operate(wording_id: str, roles=None) -> None:
            node = until(
                f"the control {text(wording_id)!r} to be ready",
                lambda: (lambda found: found if found is not None and found.get_state_set().contains(Atspi.StateType.SENSITIVE) else None)(named(wording_id, roles)),
            )
            action = node.get_action_iface()
            if action is None or not action.do_action(0):
                fail(f"the control {text(wording_id)!r} could not be operated through the accessibility interface")

        def on(wording_id: str, roles=None) -> bool:
            node = until(f"the control {text(wording_id)!r}", lambda: named(wording_id, roles))
            return node.get_state_set().contains(Atspi.StateType.CHECKED)

        def says(label: str):
            return until(f"the page to say {label!r}", lambda: next((n for n, _ in walk(app) if (n.get_name() or "") == label), None))

        def holds(command: str, args: dict, wanted) -> None:
            until(f"the daemon to answer {command}", lambda: wanted(core_ask(endpoint, command, args)))

        # Every part of the page is there: the switches, the lists and the views the parity manifest names.
        for wording_id in (
            "extensions.decrypt", "extensions.root_status", "extensions.root_trust", "extensions.root_remove",
            "extensions.custom_root_import", "extensions.custom_root_fingerprint", "extensions.plugins",
            "extensions.plugin_import", "extensions.decrypt_hosts", "extensions.decrypt_host_add",
            "extensions.decrypt_results", "extensions.decrypt_results_clear", "extensions.mappings",
            "extensions.mapping_add", "extensions.redirects", "extensions.redirect_add",
            "extensions.lan_auth_user", "extensions.lan_auth_password", "extensions.lan_auth_copy",
            "extensions.lan_auth_regenerate", "extensions.lan_auth_required", "extensions.phone_qr",
            "extensions.debug_setup",
        ):
            present(wording_id)

        # What the daemon holds is on the page.
        core_ask(endpoint, "add_decrypt_host", {"host": "a11y.example.com", "exclude": False})
        says("a11y.example.com")
        core_ask(
            endpoint,
            "save_debug_mapping",
            {"entry": {"kind": "remote", "match": "prefix", "pattern": "https://map.example.com/", "target": "https://other.example.com/"}},
        )
        says("https://map.example.com/")
        auth = core_ask(endpoint, "lan_share_auth", {})
        until(
            "the proxy user name on the page",
            lambda: (present("extensions.lan_auth_user").get_description() or "") == auth["username"] or None,
        )
        if not auth["required"]:
            fail("the proxy credentials are not required on a new daemon")

        # The password switch is the daemon's switch.
        if not on("extensions.lan_auth_required"):
            fail("the switch of the proxy password is off while the daemon requires it")
        operate("extensions.lan_auth_required")
        holds("lan_share_auth", {}, lambda now: now["required"] is False)
        operate("extensions.lan_auth_required")
        holds("lan_share_auth", {}, lambda now: now["required"] is True)

        # HTTPS decryption asks first: declining changes nothing, accepting turns it on, the switch turns it off.
        operate("extensions.decrypt", ("toggle button", "switch", "check box"))
        until("the confirmation", lambda: named("extensions.consent.accept"))
        operate("extensions.confirm.cancel")
        time.sleep(1.0)
        if core_ask(endpoint, "runtime_snapshot", {}).get("httpsDecryptionEnabled"):
            fail("HTTPS decryption was turned on although the confirmation was declined")
        operate("extensions.decrypt", ("toggle button", "switch", "check box"))
        until("the confirmation", lambda: named("extensions.consent.accept"))
        operate("extensions.consent.accept")
        holds("runtime_snapshot", {}, lambda now: bool(now.get("httpsDecryptionEnabled")))
        until("the switch to show decryption", lambda: on("extensions.decrypt", ("toggle button", "switch", "check box")) or None)
        if shots:
            picture = os.path.join(shots, "extensions-zh-light.png")
            subprocess.run(
                [binary, "--language", "zh", "--theme", "light", "--socket", endpoint, "--page", "extensions", "--screenshot", picture],
                check=True,
                timeout=60,
            )
            if not os.path.getsize(picture):
                fail(f"{picture} is empty")
        operate("extensions.decrypt", ("toggle button", "switch", "check box"))
        holds("runtime_snapshot", {}, lambda now: not now.get("httpsDecryptionEnabled"))
        core_ask(endpoint, "remove_decrypt_host", {"host": "a11y.example.com"})
        core_ask(endpoint, "disconnect", {})
        return "extensions page"
    finally:
        stop(window)


def check_core(binary: str, daemon: str, wording: dict, shots: str | None) -> None:
    """The window against a real daemon: away, found, connected, disconnected, away again, found again."""
    language = "zh"
    text = lambda key: wording[key][language]  # noqa: E731
    before, after = text("core.connected").split("{0}")

    def connected(name: str) -> bool:
        if not (name.startswith(before) and name.endswith(after)):
            return False
        version = name[len(before):len(name) - len(after)]
        return re.fullmatch(r"\d+\.\d+\.\d+\S*", version) is not None

    with tempfile.TemporaryDirectory(prefix="anixops-net-core-") as folder:
        endpoint = os.path.join(folder, "run", "core.sock")

        def start_daemon() -> subprocess.Popen:
            return subprocess.Popen([daemon, "--dir", os.path.join(folder, "data"), "--socket", endpoint])

        window = subprocess.Popen([binary, "--language", language, "--theme", "light", "--socket", endpoint])
        core = None
        try:
            app = until("the window on the accessibility bus", lambda: application(window.pid))

            def says(wanted):
                return next(
                    (node for node, _ in walk(app) if role(node) == "label" and wanted(node.get_name() or "")),
                    None,
                )

            def away(when: str) -> None:
                until(f"the window to say {when} that the core service is not running",
                      lambda: says(lambda name: name == text("core.unavailable")))

            def found(when: str) -> str:
                return until(f"the window to say {when} which core service answers",
                             lambda: says(connected)).get_name()

            away("before the daemon started")
            core = start_daemon()
            line = found("after the daemon started")
            if core.poll() is not None:
                fail(f"the daemon stopped by itself with status {core.returncode}")

            def button(wording_id: str):
                """The overview's button under that name, once it can be pressed."""

                def probe():
                    for node, _ in walk(app):
                        if role(node) not in ("push button", "button") or node.get_name() != text(wording_id):
                            continue
                        if node.get_state_set().contains(Atspi.StateType.SENSITIVE):
                            return node
                    return None

                return until(f"the button {text(wording_id)!r} to be ready", probe)

            def press(wording_id: str) -> None:
                action = button(wording_id).get_action_iface()
                if action is None or not action.do_action(0):
                    fail(f"the button {text(wording_id)!r} could not be pressed through the accessibility interface")

            def sentence(wording_id: str) -> None:
                until(f"the window to say {text(wording_id)!r}", lambda: says(lambda name: name == text(wording_id)))

            def switch_is(on: bool):
                """The connection switch at the foot of the sidebar is on (or off): it follows the daemon."""
                found = next(
                    (node for node, _ in walk(app)
                     if role(node) in ("switch", "toggle button") and node.get_name() == text("connection.switch")
                     and node.get_state_set().contains(Atspi.StateType.SHOWING)),
                    None,
                )
                return found is not None and found.get_state_set().contains(Atspi.StateType.CHECKED) == on

            # A daemon that was never given a subscription has no node: nothing to connect through.
            sentence("overview.state.disconnected")
            sentence("overview.node.none")
            core_ask(endpoint, "set_direct_egress", {"enabled": True})
            sentence("overview.node.direct")
            until("the connection switch to be off while not connected", lambda: switch_is(False))
            press("overview.connect")
            sentence("overview.state.connected")
            until("the connection switch to be on once connected", lambda: switch_is(True))
            # The engine's counters: two rates, and the totals under them.
            rates = until(
                "the two rates",
                lambda: (lambda found: found if len(found) == 2 else None)(
                    [
                        node.get_name()
                        for node, _ in walk(app)
                        if role(node) == "label" and re.fullmatch(r"\d+(\.\d)? [KMGT]?B/s", node.get_name() or "")
                    ]
                ),
            )
            panels = check_overview_panels(app, endpoint, text)
            if shots:
                # A second window, as short-lived as every screenshot: it finds the daemon by itself.
                for theme in ("light", "dark"):
                    picture = os.path.join(shots, f"core-connected-zh-{theme}.png")
                    subprocess.run(
                        [binary, "--language", language, "--theme", theme, "--socket", endpoint, "--screenshot", picture],
                        check=True,
                        timeout=60,
                    )
                    if not os.path.getsize(picture):
                        fail(f"{picture} is empty")
            open_connections = check_connections(app, binary, endpoint, text, press, shots)
            press("overview.disconnect")
            sentence("overview.state.disconnected")
            until("the connection switch to be off again once disconnected", lambda: switch_is(False))
            button("overview.connect")
            network = check_network(app, binary, endpoint, text, button, press, sentence, shots)
            nodes = check_proxies(app, binary, endpoint, text, button, press, sentence, shots)
            node = check_node(app, binary, endpoint, text, shots)
            groups = check_groups(app, binary, endpoint, text, press, shots)
            subscriptions = check_subscriptions(app, binary, endpoint, text, press, shots)
            activity = check_activity(binary, endpoint, text, shots)
            settings = check_settings(binary, endpoint, wording, shots)
            extensions = check_extensions(binary, endpoint, text, shots)
            stop(core)
            core = None
            away("after the daemon stopped")
            core = start_daemon()
            found("after the daemon started again")
            print(f"[core] not running, found ({line!r}), connected ({', '.join(rates)}), "
                  f"{open_connections}, {panels}, disconnected, "
                  f"{network}, proxies ({nodes}), {node}, {groups}, {subscriptions}, {activity}, {settings}, {extensions}, stopped, found again")
        finally:
            stop(window)
            stop(core)


def check_mesh(binary: str, daemon: str, wording: dict) -> None:
    """The mesh page in demo mode, against a real daemon (it answers the shared `view.mesh_*` questions): the
    segments of the subnets and the paths, the sorting by a column's name, and the details at the side, which
    open for the member named on the command line and close with their button."""
    language = "zh"
    text = lambda key: wording[key][language]  # noqa: E731

    with tempfile.TemporaryDirectory(prefix="anixops-net-mesh-") as folder:
        endpoint = os.path.join(folder, "run", "core.sock")
        core = subprocess.Popen([daemon, "--dir", os.path.join(folder, "data"), "--socket", endpoint])
        windows: list[subprocess.Popen] = []
        try:
            for _ in range(100):
                if os.path.exists(endpoint):
                    break
                time.sleep(0.1)
            else:
                fail("the daemon did not come up for the mesh page")

            def start(*extra: str):
                window = subprocess.Popen(
                    [binary, "--language", language, "--theme", "light", "--page", "mesh", "--demo-mesh",
                     "--socket", endpoint, *extra]
                )
                windows.append(window)
                return until("the mesh window on the accessibility bus", lambda: application(window.pid))

            def showing(app, wanted: str, kinds: tuple[str, ...] = ("label",)):
                """The node of this name that is on screen, not only in the tree."""
                for node, _ in walk(app):
                    if role(node) in kinds and node.get_name() == wanted:
                        if node.get_state_set().contains(Atspi.StateType.SHOWING):
                            return node
                return None

            def press(app, wanted: str, kinds: tuple[str, ...]) -> None:
                node = until(f"{wanted!r} to be shown", lambda: showing(app, wanted, kinds))
                action = node.get_action_iface()
                if action is None or not action.do_action(0):
                    fail(f"{wanted!r} could not be pressed through the accessibility interface")

            buttons = ("push button", "button", "toggle button")
            app = start()
            until("the demo's gateway in the members table", lambda: showing(app, "ams-gw"))
            # The subnets: the table of the same component, with its names of columns that sort.
            press(app, text("mesh.view.subnets"), buttons)
            until("a subnet of the demo", lambda: showing(app, "192.168.20.0/24"))
            for column in ("mesh.column.subnet", "mesh.column.type", "mesh.column.advertiser", "mesh.region"):
                until(f"the name of the column {text(column)!r}", lambda: showing(app, text(column), buttons))
            press(app, text("mesh.column.advertiser"), buttons)
            until("the subnets after they were sorted", lambda: showing(app, "192.168.20.0/24"))
            # The paths: the three sections, each under its heading.
            press(app, text("mesh.view.paths"), buttons)
            for heading in ("mesh.paths.default", "mesh.paths.links", "mesh.paths.custom"):
                until(f"the heading {text(heading)!r}", lambda: showing(app, text(heading)))
            # The default demo omits raw paths: a legacy snapshot cannot start a whole-list write.
            if any(role(node) in buttons and node.get_name() == text("mesh.path.add") for node, _ in walk(app)):
                fail("a legacy snapshot exposed Add Path")
            # The names of the columns of the links table sort too: the table is still there afterwards.
            press(app, text("mesh.column.latency"), buttons)
            until("the links after they were sorted", lambda: showing(app, text("mesh.column.latency"), buttons))
            stop(windows.pop())

            # A present but empty list must allow the first path, not just editing existing rows.
            app = start("--mesh-view", "paths", "--mesh-variant", "paths-empty")
            add_path = until("the supported Add Path button", lambda: next(
                (node for node, _ in walk(app) if role(node) in buttons and node.get_name() == text("mesh.path.add")),
                None,
            ))
            action = add_path.get_action_iface()
            if action is None or not action.do_action(0):
                fail("the supported path editor could not be opened")
            until("the path editor", lambda: showing(app, text("mesh.path.waypoint_add"), buttons))
            stop(windows.pop())

            # The details of a member at the side, closed with their button.
            app = start("--mesh-select", "ams-gw")
            until("the details of the member", lambda: showing(app, text("mesh.detail.member")))
            until("the button that closes them", lambda: showing(app, text("mesh.detail.close"), buttons))
            press(app, text("mesh.detail.close"), buttons)
            until("the details to be closed", lambda: showing(app, text("mesh.detail.member")) is None)
            stop(windows.pop())

            # This device's segment: its parts under their headings, and the two roles as switches with a name.
            app = start("--mesh-view", "own")
            for heading in ("mesh.own.identity", "mesh.region", "mesh.own.roles", "mesh.own.advertised"):
                until(f"the heading {text(heading)!r}", lambda: showing(app, text(heading)))
            for role_name in ("mesh.role.relay", "mesh.role.host_mode"):
                until(f"the switch {text(role_name)!r}", lambda: showing(app, text(role_name)))
            stop(windows.pop())

            # The forms: network settings (it only closes), 添加网络 (cancel and the button that joins) and 移除网络
            # (its button stays off until the name is typed).
            app = start("--mesh-dialog", "settings")
            until("the network settings", lambda: showing(app, text("mesh.action.network_settings")))
            until("the switch of the internal domains", lambda: showing(app, text("mesh.settings.dns_enabled")))
            # The dialog has no button of its own at the foot: it is closed by the close button of its title bar,
            # which is the library's. The library names it in the system's language ("Close" here), the page's
            # words are accepted too; either way it has to be named. It is looked for from the dialog's title up,
            # so that the close button of the window itself is not taken for it.
            close_names = {text("action.close"), "Close"}

            def settings_close():
                title = showing(app, text("mesh.action.network_settings"))
                node = title.get_parent() if title is not None else None
                while node is not None and node != app:
                    for found, _ in walk(node):
                        if (role(found) in buttons and found.get_name() in close_names
                                and found.get_state_set().contains(Atspi.StateType.SHOWING)):
                            return found
                    node = node.get_parent()
                return None

            close = until("the button that closes the settings", settings_close)
            if not close.get_name():
                fail("the button that closes the settings has no accessible name")
            action = close.get_action_iface()
            if action is None or not action.do_action(0):
                fail("the button that closes the settings could not be pressed through the accessibility interface")
            until("the settings to be closed", lambda: showing(app, text("mesh.settings.dns_enabled")) is None)
            stop(windows.pop())

            app = start("--mesh-dialog", "add")
            until("the form that adds a network", lambda: showing(app, text("mesh.add.peers")))
            until("its cancel button", lambda: showing(app, text("action.cancel"), buttons))
            until("its button that joins", lambda: showing(app, text("mesh.join"), buttons))
            # Nothing was typed: cancelling closes it at once, without the question about discarding.
            press(app, text("action.cancel"), buttons)
            until("the form to be closed", lambda: showing(app, text("mesh.add.peers")) is None)
            stop(windows.pop())

            app = start("--mesh-dialog", "remove")
            removing = until("the button that removes", lambda: showing(app, text("mesh.network.remove"), buttons))
            # The question names the network; nothing has to be typed before the answer is available.
            if not removing.get_state_set().contains(Atspi.StateType.SENSITIVE):
                fail("the button that removes the network is off; the question asks for nothing to be typed")
            until("the cancel button", lambda: showing(app, text("action.cancel"), buttons))
            press(app, text("action.cancel"), buttons)
            until("the question to be closed", lambda: showing(app, text("mesh.network.remove"), buttons) is None)
            print("[mesh] subnets, paths, details, this device and its forms")
        finally:
            for window in windows:
                stop(window)
            stop(core)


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


def tun_devices() -> list[str]:
    """The TUN devices of this program on the machine (`anxtun0`, ...)."""
    out = subprocess.run(["ip", "-o", "link", "show"], capture_output=True, text=True, check=True).stdout
    names = [line.split(":")[1].strip().split("@")[0] for line in out.splitlines() if ":" in line]
    return [name for name in names if name.startswith("anxtun")]


def check_live_tun(binary: str, wording: dict, endpoint: str) -> None:
    """The TUN switch while connected, against the daemon as the systemd unit runs it (root; this script runs as
    a user who is signed in at the machine). No outcome is tolerated: switching on makes the device with its
    routes and the daemon says TUN on and connected; switching off removes it, still connected; and when the
    device cannot be configured (a route the device needs is taken) the switch goes back, the connection runs
    on and the refusal is coded."""
    language = "zh"
    text = lambda key: wording[key][language]  # noqa: E731
    controls = ("toggle button", "radio button", "check box", "switch", "push button", "button")
    window = subprocess.Popen([binary, "--language", language, "--theme", "light", "--socket", endpoint])
    blocker = "anxblock0"
    try:
        app = until("the window on the accessibility bus", lambda: application(window.pid))

        def named(wording_id: str):
            wanted = text(wording_id)
            return next((n for n, _ in walk(app) if role(n) in controls and n.get_name() == wanted), None)

        def ready(wording_id: str):
            return until(
                f"the control {text(wording_id)!r} to be ready",
                lambda: (lambda found: found if found is not None
                         and found.get_state_set().contains(Atspi.StateType.SENSITIVE) else None)(named(wording_id)),
            )

        def operate(wording_id: str) -> None:
            action = ready(wording_id).get_action_iface()
            if action is None or not action.do_action(0):
                fail(f"the control {text(wording_id)!r} could not be operated through the accessibility interface")

        def window_shows_tun(wanted: bool) -> None:
            def probe():
                found = named("network.tun")
                if found is None:
                    return False
                states = found.get_state_set()
                return (states.contains(Atspi.StateType.CHECKED) or states.contains(Atspi.StateType.PRESSED)) == wanted

            until(f"the TUN switch to be {'on' if wanted else 'off'}", probe)

        def says(wanted: str):
            return until(f"the window to say {wanted!r}",
                         lambda: next((n for n, _ in walk(app)
                                       if role(n) == "label" and n.get_name() == wanted), None))

        def snapshot() -> dict:
            now, _ = core_ask_raw(endpoint, "runtime_snapshot", {})
            return now

        def dump(why: str) -> None:
            # What the daemon and the window say at the moment a wait ran out, so the failure explains itself.
            print(f"[tun] {why}; window alive: {window.poll() is None}", flush=True)
            for command in ("runtime_snapshot", "overview"):
                try:
                    answer, _ = core_ask_raw(endpoint, command, {})
                    print(f"[tun] {command}: {json.dumps(answer, ensure_ascii=False)[:3000]}", flush=True)
                except Exception as error:  # noqa: BLE001 - a dump must not hide the failure it explains
                    print(f"[tun] {command}: could not be read: {error}", flush=True)
            print(f"[tun] TUN devices: {tun_devices()}", flush=True)
            print(subprocess.run(["ip", "route", "show"], capture_output=True, text=True).stdout, flush=True)
            switch = named("network.tun")
            if switch is not None:
                states = switch.get_state_set()
                print("[tun] window switch: sensitive "
                      f"{states.contains(Atspi.StateType.SENSITIVE)}, checked {states.contains(Atspi.StateType.CHECKED)}, "
                      f"pressed {states.contains(Atspi.StateType.PRESSED)}", flush=True)

        def core_says_tun(wanted: bool) -> None:
            try:
                until(f"the daemon to say TUN {wanted}", lambda: bool(snapshot()["tunModeEnabled"]) == wanted)
            except SystemExit:
                dump(f"the daemon did not say TUN {wanted}")
                raise

        def still_connected(when: str) -> None:
            # The overview's own state word, read at the daemon, and the window's sentence.
            state, _ = core_ask_raw(endpoint, "overview", {})
            if state.get("state") != "connected":
                fail(f"{when}: the daemon says {state.get('state')!r}, not connected")
            says(text("overview.state.connected"))

        def device_with_routes() -> str:
            # The daemon says TUN on as soon as the switch is taken, while it is still making the device: the
            # device exists before its address and routes do. Wait, bounded, for the finished state; a device
            # that never gets there fails with what it did have.
            names = until("the TUN device to exist", lambda: tun_devices() or None)
            if len(names) != 1:
                fail(f"expected one TUN device, found {names}")
            name = names[0]
            seen: dict = {}

            def configured():
                seen["routes"] = subprocess.run(["ip", "route", "show", "dev", name],
                                                capture_output=True, text=True).stdout
                seen["addresses"] = subprocess.run(["ip", "-4", "addr", "show", "dev", name],
                                                   capture_output=True, text=True).stdout
                return (all(wanted in seen["routes"] for wanted in ("0.0.0.0/1", "128.0.0.0/1"))
                        and "198.18.0.1/24" in seen["addresses"])

            deadline = time.monotonic() + WAIT
            while not configured():
                if time.monotonic() > deadline:
                    fail(f"{name} was not given its address and both default halves within {WAIT}s: "
                         f"routes {seen['routes']!r}, addresses {seen['addresses']!r}")
                time.sleep(0.1)
            return name

        def sudo(*args: str, check: bool = True) -> None:
            done = subprocess.run(["sudo", "-n", *args], capture_output=True, text=True)
            if check and done.returncode != 0:
                fail(f"sudo {' '.join(args)}: {done.stderr.strip()}")

        if tun_devices():
            fail(f"a TUN device exists before the test: {tun_devices()}")
        core_ask_raw(endpoint, "set_direct_egress", {"enabled": True})
        until("the connect button", lambda: named("overview.connect"))
        operate("overview.connect")
        says(text("overview.state.connected"))
        core_says_tun(False)
        window_shows_tun(False)
        if tun_devices():
            fail(f"TUN is off and a device exists: {tun_devices()}")

        # On, connected: the device, its address and routes; the daemon says TUN on and is still connected.
        operate("network.tun")
        core_says_tun(True)
        window_shows_tun(True)
        name = device_with_routes()
        still_connected("after TUN on")
        print(f"[tun] on while connected: {name} with its address and both default halves")

        # Off, connected: the device is gone, the connection runs on in system-proxy mode.
        operate("network.tun")
        core_says_tun(False)
        window_shows_tun(False)
        until(f"{name} to be removed", lambda: not tun_devices())
        still_connected("after TUN off")
        print("[tun] off while connected: the device is gone")

        # The device cannot be made ready: a route it needs is taken by another device. The switch goes back
        # to off, the connection runs on and the daemon's refusal is coded.
        sudo("ip", "link", "add", blocker, "type", "dummy")
        sudo("ip", "link", "set", blocker, "up")
        sudo("ip", "route", "add", "0.0.0.0/1", "dev", blocker)
        operate("network.tun")
        # The window's attempt (device, reconnect, refusal, reconnect back) runs in the daemon; let it end before
        # asking again, or before the blocker goes.
        time.sleep(5)
        core_says_tun(False)
        window_shows_tun(False)
        if tun_devices():
            fail(f"the failed switch left a device: {tun_devices()}")
        still_connected("after the refused TUN switch")
        _, refusal = core_try(endpoint, "set_tun_mode", {"enabled": True})
        if refusal is None or not refusal.startswith("error.tun_on_failed: "):
            fail(f"expected the coded refusal error.tun_on_failed, got {refusal!r}")
        core_says_tun(False)
        if tun_devices():
            fail(f"the second failed switch left a device: {tun_devices()}")
        still_connected("after the second refused TUN switch")
        print(f"[tun] refused when the device cannot be configured: switch back off, connected, {refusal.split(':')[0]}")

        # With the route free again the same switch works: the rollback left nothing behind.
        sudo("ip", "link", "del", blocker)
        operate("network.tun")
        core_says_tun(True)
        device_with_routes()
        still_connected("after TUN on again")
        operate("network.tun")
        core_says_tun(False)
        until("the device to be removed again", lambda: not tun_devices())
        operate("overview.disconnect")
        says(text("overview.state.disconnected"))
        print("[tun] on again after the refusal, off, disconnected")
    finally:
        stop(window)
        subprocess.run(["sudo", "-n", "ip", "link", "del", blocker], capture_output=True)


def check_rules(binary: str, wording: dict) -> None:
    """The rules page in demo mode (`--demo-rules`: made-up rules, hits and rule sets, nothing sent): its four tabs, the
    table with its rows and hit counts, the rule sets, the data lists and device names, the DNS choice, and the forms
    behind the toolbar's buttons. No core is needed, so the window is pointed at a socket nobody listens on."""
    language = "zh"
    text = lambda key: wording[key][language]  # noqa: E731
    with tempfile.TemporaryDirectory(prefix="anixops-net-rules-") as folder:
        window = subprocess.Popen(
            [binary, "--language", language, "--theme", "light", "--page", "rules", "--demo-rules",
             "--socket", os.path.join(folder, "none.sock")]
        )
        try:
            app = until("the rules window on the accessibility bus", lambda: application(window.pid))
            buttons = ("push button", "button", "toggle button", "radio button")

            def showing(wanted: str, kinds: tuple[str, ...] | None = ("label",)):
                """The node of this name that is on screen, not only in the tree (of any role when none is given)."""
                for node, _ in walk(app):
                    try:
                        if (kinds is None or role(node) in kinds) and node.get_name() == wanted:
                            if node.get_state_set().contains(Atspi.StateType.SHOWING):
                                return node
                    except GLib.Error:
                        # A node of a form that is closing is gone before it is read: it is not on screen.
                        continue
                return None

            def press(wanted: str, kinds: tuple[str, ...] = buttons) -> None:
                node = until(f"{wanted!r} to be shown", lambda: showing(wanted, kinds))
                action = node.get_action_iface()
                if action is None or not action.do_action(0):
                    fail(f"{wanted!r} could not be pressed through the accessibility interface")

            def rows(name: str) -> int:
                lists = []
                for node, _ in walk(app):
                    try:
                        if role(node) == "list" and node.get_name() == name and node.get_state_set().contains(Atspi.StateType.SHOWING):
                            lists.append(node)
                    except GLib.Error:
                        continue  # gone while the page changes: not shown
                return len([item for item in children(lists[0]) if role(item) == "list item"]) if lists else -1

            # My rules: the tabs by name, the seven rules of the demo and the busiest ones under them.
            for tab in ("mine", "sets", "data", "dns"):
                until(f"the tab {text('rules.tab.' + tab)!r}", lambda tab=tab: showing(text("rules." + "tab." + tab), buttons))
            for tool in ("rules.add", "rules.test", "rules.my_edit", "rules.hits_clear", "rules.inspector"):
                until(f"the button {text(tool)!r}", lambda tool=tool: showing(text(tool), buttons))
            until("the seven rules of the demo", lambda: rows(text("rules.list")) == 7 or None)
            until("the hit counts", lambda: rows(text("rules.hits")) > 0 or None)
            until("what importing left out", lambda: showing(text("rules.import_warnings")))

            # Choosing a rule shows its inspector with the fields named.
            lists = settled(
                "the table of rules",
                lambda: [node for node, _ in walk(app) if role(node) == "list" and node.get_name() == text("rules.list")],
            )
            first = settled(
                "the first rule of the table",
                lambda: next(item for item in children(lists[0]) if role(item) == "list item"),
            )
            selection = lists[0].get_selection_iface()
            if selection is None or not selection.select_child(0):
                fail("a rule of the table could not be chosen through the accessibility interface")
            del first
            for field in ("rules.field.kind", "rules.field.value", "rules.field.policy", "rules.field.no_resolve"):
                until(f"the field {text(field)!r}", lambda field=field: showing(text(field), None))

            # The forms behind the toolbar: a new rule, the rule text and the tester.
            for tool, confirm in (("rules.add", "rules.add.confirm"), ("rules.my_edit", "rules.my_save"), ("rules.test", "rules.test_run")):
                press(text(tool))
                until(f"the form of {text(tool)!r}", lambda confirm=confirm: showing(text(confirm), buttons))
                node = settled(
                    "the cancel or close button of the form",
                    lambda: showing(text("action.cancel"), buttons) or showing(text("action.close"), buttons),
                )
                if node is not None and node.get_action_iface() is not None:
                    node.get_action_iface().do_action(0)
                else:
                    # An adw dialog closes with Escape; the button above is only there when the form has one.
                    Atspi.generate_keyboard_event(0xFF1B, None, Atspi.KeySynthType.SYM)
                until(f"the form of {text(tool)!r} to be closed", lambda confirm=confirm: showing(text(confirm), buttons) is None or None)

            # Rule sets.
            press(text("rules.tab.sets"))
            for name in ("geoip-cn", "lan-names"):
                until(f"the rule set {name!r}", lambda name=name: showing(name))
            until("the button that updates", lambda: showing(text("rules.rule_sets_update"), buttons))
            # Data lists and device names.
            press(text("rules.tab.data"))
            for name in ("asn-64500", "Printer"):
                until(f"{name!r} on the data tab", lambda name=name: showing(name))
            for tool in ("rules.data_list_add", "rules.device_add"):
                until(f"the button {text(tool)!r}", lambda tool=tool: showing(text(tool), buttons))
            # DNS: the three choices, the custom text and the Fake-IP switch.
            press(text("rules.tab.dns"))
            for choice in ("rules.dns.system", "rules.dns.encrypted", "rules.dns.custom"):
                until(f"the choice {text(choice)!r}", lambda choice=choice: showing(text(choice), buttons))
            until("the Fake-IP switch", lambda: showing(text("rules.fake_ip"), None))
            until("the Fake-IP note", lambda: showing(text("rules.fake_ip.note")))
            press(text("rules.dns.encrypted"))
            until("the note of the encrypted choice", lambda: showing(text("rules.dns.encrypted.note")))
            print("[rules] tabs, table, hit counts, inspector, forms, rule sets, data lists and DNS reached in demo mode")
        finally:
            stop(window)


def main() -> None:
    if len(sys.argv) == 5 and sys.argv[1] == "--live-tun":
        # <anixops-net> <catalogue.json> <socket of a daemon running as root>
        with open(sys.argv[3], encoding="utf-8") as file:
            wording = json.load(file)
        # Unbuffered, so the step log shows what happened in the order it happened beside the window's stderr.
        sys.stdout.reconfigure(line_buffering=True)
        Atspi.init()
        enable_accessibility()
        check_live_tun(sys.argv[2], wording, sys.argv[4])
        return
    if not 3 <= len(sys.argv) <= 5:
        fail("usage: linux-native-a11y.py <anixops-net> <catalogue.json> [<anixops-netd> [<screenshots>]]")
    binary, catalogue = sys.argv[1:3]
    daemon = sys.argv[3] if len(sys.argv) > 3 else None
    shots = sys.argv[4] if len(sys.argv) > 4 else None
    with open(catalogue, encoding="utf-8") as file:
        wording = json.load(file)
    Atspi.init()
    enable_accessibility()
    for language in LANGUAGES:
        check(binary, wording, language)
    check_rules(binary, wording)
    if daemon:
        check_core(binary, daemon, wording, shots)
        check_mesh(binary, daemon, wording)


if __name__ == "__main__":
    main()

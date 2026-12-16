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

The mesh demo checks the subnets and paths, custom path sort order, member details, this device's
two switches, the bidirectional variant's switch, grant list (empty too) and the names of its buttons, and the forms the page opens (network settings, 添加网络, 移除网络).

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
from linux_native_mesh_dialogs import check_edit_networks, check_remove_question  # noqa: E402

HERE = os.path.dirname(os.path.abspath(__file__))
if str(HERE) not in sys.path:  # run with -I or loaded by file path, the script directory is not on the path
    sys.path.insert(0, str(HERE))
from linux_native_a11y_parts.common import (  # noqa: E402,F401
    LANGUAGES,
    MESH_AT,
    PAGES,
    WAIT,
    application,
    application_of,
    children,
    core_ask,
    core_ask_raw,
    core_try,
    dump,
    enable_accessibility,
    fail,
    operate_by_keyboard,
    role,
    settled,
    stop,
    until,
    walk,
)
from linux_native_a11y_parts.network_proxies import (  # noqa: E402,F401
    FIRST_NODE,
    SECOND_NODE,
    check_network,
    check_node,
    check_overview_panels,
    check_proxies,
)
from linux_native_a11y_parts.subscriptions_groups import (  # noqa: E402,F401
    FOURTH_NODE,
    ROUTED,
    THIRD_NODE,
    USERINFO,
    check_groups,
    check_subscriptions,
    ended,
    held_server,
    routed_server,
    subscription_server,
    through_proxy,
)
from linux_native_a11y_parts.settings_connections import (  # noqa: E402,F401
    check_connections,
    check_settings,
)
from linux_native_a11y_parts.activity_extensions import (  # noqa: E402,F401
    check_activity,
    check_extensions,
)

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
    """Check the mesh demo against the daemon's shared `view.mesh_*` commands, including the editor in each language."""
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

            def start(*extra: str, language: str = language):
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

            # First change the order by target, since the demo arrives in ascending via order.
            app = start("--mesh-view", "paths", "--mesh-variant", "paths", "--size", "1080x1400")

            def path_order() -> list[str]:
                card = showing(app, text("mesh.paths.custom"), ("list",))
                rows = children(card) if card is not None else []
                return [row.get_name() for row in rows if role(row) == "list item"]

            targets = ["192.0.2.0/24", "lon-host", "198.51.100.0/24", "203.0.113.0/24"]
            for key, indices in (
                ("mesh.column.target", (0, 2, 3, 1)),
                ("column.path", (0, 1, 2, 3)),
                ("column.path", (3, 2, 1, 0)),
            ):
                expected = [targets[index] for index in indices]
                press(app, text(key), ("push button", "button"))  # Excludes the Paths segment toggle.
                until(f"custom paths sorted by {text(key)!r} as {expected}", lambda: path_order() == expected)
            stop(windows.pop())

            # A supported empty list still allows adding the first path.
            app = start("--mesh-view", "paths", "--mesh-variant", "paths-empty", "--size", "1080x1400")
            press(app, text("mesh.path.add"), buttons)
            until("the path editor", lambda: showing(app, text("mesh.path.waypoint_add"), buttons))
            stop(windows.pop())

            app = start("--mesh-select", "ams-gw")
            until("the details of the member", lambda: showing(app, text("mesh.detail.member")))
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

            # The bidirectional demo: the switch 「作为双向途经点」 in a group of its own, the grants under their heading with the one
            # button that adds a grant, and one button named 「移除授权」 on each of the two grants, told apart by their descriptions
            # (the member and the range). Taking a grant back is not asked about, so no question opens (T0).
            app = start("--mesh-view", "own", "--mesh-variant", "bidirectional", "--size", "1080x1400")
            for heading in ("mesh.waypoint.title", "mesh.waypoint.grants"):
                until(f"the heading {text(heading)!r}", lambda: showing(app, text(heading)))
            switches = [
                node for node, _ in walk(app)
                if role(node) in ("switch", "toggle button") and node.get_name() == text("mesh.waypoint.title")
            ]
            if not switches:
                dump(app)
                fail(f"no switch is named {text('mesh.waypoint.title')!r}: the switch has no name")
            print(f"[mesh] the switch {text('mesh.waypoint.title')!r} has the role {role(switches[0])!r}", flush=True)
            until("the button that adds a grant", lambda: showing(app, text("mesh.waypoint.grant_add"), buttons))
            def removals():
                found = [
                    node for node, _ in walk(app)
                    if role(node) in buttons and node.get_name() == text("mesh.waypoint.grant_remove")
                    and node.get_state_set().contains(Atspi.StateType.SHOWING)
                ]
                return found if len(found) == 2 else None

            described = sorted(
                node.get_description() or ""
                for node in until("one button that takes a grant back for each of the two grants", removals)
            )
            if not (described[0].endswith("10.144.144.12") and described[1].endswith("192.0.2.0/24")):
                fail(f"the buttons that take a grant back are told apart by {described!r}, not by member and range")
            stop(windows.pop())

            # With no grant the list says so and keeps the button that adds one; there is nothing to take back.
            app = start("--mesh-view", "own", "--mesh-variant", "bidirectional-empty", "--size", "1080x1400")
            until("the sentence of the empty list", lambda: showing(app, text("mesh.waypoint.grant_none")))
            until("the button that adds the first grant", lambda: showing(app, text("mesh.waypoint.grant_add"), buttons))
            if showing(app, text("mesh.waypoint.grant_remove"), buttons) is not None:
                fail("an empty list of grants has a button that takes one back")
            stop(windows.pop())

            # The forms: network settings (it only closes), 添加网络 (cancel and the button that joins) and 移除网络
            # (its button stays off until the name is typed); 编辑网络 is checked above, in each language.
            app = start("--mesh-dialog", "settings")
            until("the network settings", lambda: showing(app, text("mesh.action.network_settings")))
            until("the switch of the internal domains", lambda: showing(app, text("mesh.settings.dns_enabled")))
            # Find the dialog's title-bar Close button from its title, accepting the system's or app's language.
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
            action = close.get_action_iface()
            if action is None or not action.do_action(0):
                fail("the button that closes the settings could not be pressed through the accessibility interface")
            until("the settings to be closed", lambda: showing(app, text("mesh.settings.dns_enabled")) is None)
            stop(windows.pop())

            app = start("--mesh-dialog", "add")
            until("the form that adds a network", lambda: showing(app, text("mesh.add.peers")))
            until("its button that joins", lambda: showing(app, text("mesh.join"), buttons))
            # The demo answers as the pinned kernel does, which needs an address: the note says so and there is no range field;
            # internal domain names are a switch.
            # TODO(kalijerry, flip when pinned kernel accepts blank addresses): then the blank-address note and the range field.
            until("the note that an address is required", lambda: showing(app, text("mesh.add.address_hint_required")))
            if showing(app, text("mesh.add.range"), ("label", "text")) or showing(app, text("mesh.add.range_hint")):
                fail("the range of an automatic address is shown although the kernel needs an address")
            until("the switch of the internal domain names", lambda: showing(app, text("mesh.add.dns")))
            # Nothing was typed: cancelling closes it at once, without the question about discarding.
            press(app, text("action.cancel"), buttons)
            until("the form to be closed", lambda: showing(app, text("mesh.add.peers")) is None)
            stop(windows.pop())

            # A device that waits for the range of its automatic address says why, and the button opens the editor of the network.
            app = start("--mesh-variant", "acquiring")
            until(
                "the reason the address is not there yet",
                lambda: showing(app, text("mesh.joining.assigning_address") + "\n" + text("mesh.acquire.need_range")),
            )
            press(app, text("mesh.action.network_settings"), buttons)
            title = text("mesh.edit.title").replace("{0}", "office")
            until("the editor of the network to open", lambda: showing(app, title, ("label", "dialog")))
            stop(windows.pop())

            check_remove_question(start, showing, press, until, text, buttons, fail)
            check_edit_networks(LANGUAGES, wording, start, showing, press, walk, until, buttons, lambda: stop(windows.pop()))
            print("[mesh] subnets, paths, details, this device and its forms")
        finally:
            for window in windows:
                stop(window)
            stop(core)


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

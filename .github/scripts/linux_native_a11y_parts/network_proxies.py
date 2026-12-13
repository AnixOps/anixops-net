"""Moved out of linux-native-a11y.py unchanged, see the module docstring there."""

from __future__ import annotations

import os
import re
import subprocess

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

from .common import core_ask, dump, fail, role, until, walk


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

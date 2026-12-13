"""Moved out of linux-native-a11y.py unchanged, see the module docstring there."""

from __future__ import annotations

import os
import socket
import subprocess
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

from .common import WAIT, core_ask, dump, fail, role, until, walk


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

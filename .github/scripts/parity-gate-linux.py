#!/usr/bin/env python3
"""The feature-parity gate on Linux (docs/release-gate-parity.md), the way a screen reader sees the window.

    xvfb-run -a dbus-run-session -- python3 parity-gate-linux.py <anixops-net> <anixops-netd> <catalogue.json> \
        <features.json> <report.json>

Starts the real daemon on a socket of its own and the real window against it (the programs a package installs:
bin/ of the tarball, usr/bin of the deb), and walks every entry that docs/parity/features.json lists for the "linux"
platform: the control with that accessible name is on the page, it is enabled and reachable by the keyboard or through
the accessibility interface, and for a switch the daemon really took the command (the state comes back from the daemon,
also after the window is started again). The result is a JSON report that parity_gate.py judges; this script never
fails on a missing entry, because a missing entry is what the report is for. It exits non-zero only when it cannot run.

Needs at-spi2-core, gir1.2-atspi-2.0 and python3-gi, as linux-native-a11y.py does, which it borrows its helpers from.
"""

from __future__ import annotations

import contextlib
import importlib.util
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("linux_native_a11y", os.path.join(HERE, "linux-native-a11y.py"))
a11y = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(a11y)  # type: ignore[union-attr]
Atspi = a11y.Atspi
GLib = a11y.GLib

SETTLE = 8.0
CORE_WAIT = 60.0
ENABLE_WAIT = 15.0
FIRST_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#Test"
SECOND_NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.10:11111#Second"
PAGES = {"overview", "proxies", "rules", "extensions", "activity", "requests", "settings"}


def wait_for(probe, timeout: float):
    """The first truthy answer of probe within the timeout, or None. The tree changes under a question: ask again."""
    deadline = time.monotonic() + timeout
    while True:
        try:
            found = probe()
            if found:
                return found
        except GLib.Error:
            pass
        if time.monotonic() > deadline:
            return None
        time.sleep(0.25)


def showing(node) -> bool:
    return node.get_state_set().contains(Atspi.StateType.SHOWING)


def snapshot(app) -> dict[str, list]:
    """Every showing node with a name, by name; one walk of the tree, which costs a round trip per node."""
    found: dict[str, list] = {}
    for node, _ in a11y.walk(app):
        try:
            name = node.get_name() or ""
            if name and showing(node):
                found.setdefault(name, []).append(node)
        except GLib.Error:
            continue
    return found


def near_scope(scope, names: list[str], limit: int = 40) -> None:
    """For the log when a named control is missing: the nodes of the scope that are drop-downs, or whose name shares a
    word with the wanted one, whether they show or not, with their role, state and name. Bounded; read-only."""
    words = {word.lower() for name in names for word in name.replace("-", " ").split() if len(word) > 2}
    lines = []
    try:
        for node, depth in a11y.walk(scope):
            try:
                name = node.get_name() or ""
                role = a11y.role(node)
                states = node.get_state_set()
                similar = any(word in name.lower() for word in words)
                if role == "combo box" or similar:
                    lines.append(
                        f"  [{depth}] {role!r} name={name!r} showing={states.contains(Atspi.StateType.SHOWING)} "
                        f"visible={states.contains(Atspi.StateType.VISIBLE)} sensitive={states.contains(Atspi.StateType.SENSITIVE)}"
                    )
            except GLib.Error:
                continue
            if len(lines) >= limit:
                lines.append("  (more omitted)")
                break
    except GLib.Error as problem:
        lines.append(f"  (the tree could not be read: {problem})")
    print(f"[parity] nodes near {names}:" + ("\n" + "\n".join(lines) if lines else " none"), file=sys.stderr, flush=True)


def reachable(node) -> bool:
    if node.get_state_set().contains(Atspi.StateType.FOCUSABLE):
        return True
    try:
        action = node.get_action_iface()
        if action is not None and action.get_n_actions() > 0:
            return True
        if node.get_editable_text_iface() is not None:
            return True
    except GLib.Error:
        pass
    for child, _ in a11y.walk(node):
        try:
            if child.get_state_set().contains(Atspi.StateType.FOCUSABLE):
                return True
        except GLib.Error:
            continue
    return False


def role_is_button(node) -> bool:
    return a11y.role(node) in ("push button", "button")


def press(node) -> bool:
    action = node.get_action_iface()
    return action is not None and bool(action.do_action(0))


# The roles of the control an entry of a kind is, in the accessibility tree. A row names itself and its title by the same
# words as its control, and comes before it in the tree: the control is the node of the role the kind asks for.
KIND_ROLES = {
    "switch": ("switch", "toggle button", "check box"),
    "button": ("push button", "button"),
    "link": ("link", "push button", "button"),
    "list": ("list",),
    "choice": ("combo box", "toggle button", "radio button"),
}


def pick(nodes: list, kind: str):
    """The node of the role the kind asks for, else the first one; None when there is none."""
    roles = KIND_ROLES.get(kind)
    if roles:
        for node in nodes:
            if a11y.role(node) in roles:
                return node
    return nodes[0] if nodes else None


STEP_ROLES = ("push button", "button", "toggle button", "radio button", "page tab")


def step_target(nodes: list):
    """The control an opening step presses. A step is named by wording that the window may use more than once: the tab
    "Connection" of the request inspector is also the name of the connection switch and its label at the foot of the
    sidebar, which come first in the tree, and a press on the label does nothing (it has no action worth the name) while
    the switch would change the daemon. So the nodes that can be pressed come first and, of several, the one furthest
    to the right: the sidebar is at the left of the page, which holds the tabs."""
    pressable = [node for node in nodes if a11y.role(node) in STEP_ROLES] or nodes
    if len(pressable) < 2:
        return pressable[0] if pressable else None

    def left(node) -> int:
        try:
            component = node.get_component_iface()
            return component.get_extents(Atspi.CoordType.SCREEN).x if component is not None else -1
        except GLib.Error:
            return -1

    return max(pressable, key=left)


def checked(node) -> bool:
    return node.get_state_set().contains(Atspi.StateType.CHECKED)


class Entry:
    def __init__(self, feature: str, raw: dict):
        self.feature = feature
        self.locator = raw["locator"]
        self.alt = raw.get("alt", [])
        self.kind = raw["kind"]
        self.page = raw["page"]
        self.enabled = raw.get("enabled", "yes")
        self.verify = raw.get("verify", "runtime")
        self.accelerator = raw.get("accelerator", "")
        self.open = raw.get("open", [])
        self.needs = raw.get("needs", [])
        self.ack = raw.get("ack") or {"type": "none"}

    @property
    def group(self) -> tuple:
        return (self.page, tuple(self.open), tuple(sorted(self.needs)))


def read_entries(manifest: dict) -> list[Entry]:
    found = []
    for feature in manifest["features"]:
        block = feature.get("linux") or {}
        if block.get("applicable", True) is False:
            continue
        for raw in block.get("entries", []):
            found.append(Entry(feature["id"], raw))
    return found


def subscription_server():
    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):  # noqa: N802
            body = (FIRST_NODE + "\n" + SECOND_NODE).encode()
            self.send_response(200)
            self.send_header("content-type", "text/plain; charset=utf-8")
            self.send_header("content-length", str(len(body)))
            self.send_header("subscription-userinfo", "upload=100; download=900; total=5000; expire=1999999999")
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    Thread(target=server.serve_forever, daemon=True).start()
    return server, f"http://127.0.0.1:{server.server_address[1]}/nodes"


class Gate:
    def __init__(self, binary: str, daemon: str, wording: dict, manifest: dict):
        self.binary = binary
        self.daemon_binary = daemon
        self.wording = wording
        self.markers = [
            text
            for text in manifest["placeholders"]["texts"]
            if len(text) > 8
        ]
        self.outcomes: list[tuple[Entry, list[str]]] = []
        self.hits: list[dict] = []
        self.folder = tempfile.mkdtemp(prefix="anixops-net-parity-")
        self.endpoint = os.path.join(self.folder, "run", "core.sock")
        self.daemon: subprocess.Popen | None = None
        self.rooted = False
        self.pidfile = ""
        before, after = self.text("core.connected").split("{0}")
        self.core_line = (before, after)

    def text(self, wording_id: str) -> str:
        return self.wording[wording_id]["en"]

    def names(self, entry: Entry) -> list[str]:
        found = []
        for wording_id in [entry.locator] + entry.alt:
            if wording_id in self.wording:
                found.append(self.text(wording_id))
        return found

    # ---- the daemon and the window

    def start_daemon(self, root: bool = False) -> None:
        """A daemon with an empty data directory of its own: every group starts from the state linux-native-a11y.py
        starts from. A daemon shared between groups keeps the subscriptions of the earlier ones, and the selected
        one then decides which nodes are the daemon's own (the dialog of another source's node is refused).

        With `root` the daemon runs as the systemd unit runs it (packaging/anixops-netd.service), as root: only that
        daemon can make the TUN device and change the forwarding settings, which the group's step 'tun' needs. The
        window stays the runner's user, signed in at the machine as in every other group, and reaches the socket the
        daemon makes in the folder (the CI step "The TUN switch while connected, against the daemon as root" does the same)."""
        self.stop_daemon()
        self.folder = tempfile.mkdtemp(prefix="anixops-net-parity-")
        self.endpoint = os.path.join(self.folder, "run", "core.sock")
        arguments = [self.daemon_binary, "--dir", os.path.join(self.folder, "data"), "--socket", self.endpoint]
        self.rooted = root
        if root:
            self.pidfile = os.path.join(self.folder, "daemon.pid")
            arguments = ["sudo", "-n", "bash", "-c", 'echo $$ > "$1"; exec "${@:2}"', "_", self.pidfile, *arguments]
        self.daemon = subprocess.Popen(arguments)

    def stop_daemon(self) -> None:
        """Stops the daemon; a root daemon cannot be signalled by the runner's user, so it is stopped through sudo and
        the TUN devices it made are removed, as the CI step of the live TUN switch removes them."""
        if self.rooted:
            try:
                with open(self.pidfile, encoding="utf-8") as file:
                    pid = file.read().strip()
            except OSError:
                pid = ""
            if pid.isdigit():
                subprocess.run(["sudo", "-n", "kill", "-TERM", pid], check=False)
                deadline = time.monotonic() + 15
                while time.monotonic() < deadline and subprocess.run(
                    ["sudo", "-n", "kill", "-0", pid], check=False, capture_output=True
                ).returncode == 0:
                    time.sleep(0.2)
                subprocess.run(["sudo", "-n", "kill", "-KILL", pid], check=False, capture_output=True)
            links = subprocess.run(["ip", "-o", "link", "show"], capture_output=True, text=True, check=False).stdout
            for line in links.splitlines():
                device = line.split(": ")[1].split("@")[0] if ": " in line else ""
                if device.startswith(("anxtun", "anxblock")):
                    subprocess.run(["sudo", "-n", "ip", "link", "del", device], check=False)
            self.rooted = False
        a11y.stop(self.daemon)
        self.daemon = None

    def start_window(self, page: str) -> subprocess.Popen:
        page = page if page in PAGES else "overview"
        window = subprocess.Popen(
            [self.binary, "--language", "en", "--theme", "light", "--page", page, "--socket", self.endpoint]
        )
        return window

    def ready(self, window: subprocess.Popen):
        """The window on the accessibility bus, once it says which core service answers."""
        app = wait_for(lambda: a11y.application(window.pid), CORE_WAIT)
        if app is None:
            raise RuntimeError("the window never appeared on the accessibility bus")
        before, after = self.core_line

        def connected():
            for node, _ in a11y.walk(app):
                if a11y.role(node) == "label":
                    name = node.get_name() or ""
                    if name.startswith(before) and name.endswith(after) and len(name) > len(before) + len(after):
                        return True
            return False

        if not wait_for(connected, CORE_WAIT):
            raise RuntimeError("the window never found the daemon")
        return app

    def ask(self, command: str, args: dict | None = None):
        try:
            return a11y.core_ask(self.endpoint, command, args or {})
        except SystemExit as stop:  # core_ask reports a refusal by exiting
            raise RuntimeError(str(stop)) from None

    # ---- one group of entries: the same page, steps and data

    def check_group(self, entries: list[Entry]) -> None:
        first = entries[0]
        self.start_daemon(root="tun" in first.needs)
        window = self.start_window(first.page)
        server = None
        held = []  # what the group holds open through the engine: the listener and the connections to it
        try:
            app = self.ready(window)
            if "direct_egress" in first.needs or "connected" in first.needs or "tun" in first.needs:
                self.ask("set_direct_egress", {"enabled": True})
            if "nodes" in first.needs:
                self.ask("import_subscription", {"location": FIRST_NODE + "\n" + SECOND_NODE})
            if "subscription" in first.needs:
                server, link = subscription_server()
                self.ask("import_subscription", {"location": link})
            if "groups" in first.needs:
                # The button of the policy groups is only on the page when the subscription in use has groups.
                server, link = a11y.routed_server()
                self.ask("import_subscription", {"location": link})
            if "connected" in first.needs or "tun" in first.needs:
                self.ask("connect")
                if not wait_for(lambda: self.text("overview.state.connected") in snapshot(app), CORE_WAIT):
                    raise RuntimeError("the daemon did not connect")
            if "overview.connections.open" in first.open:
                # The list of connections turns its search off while the core lists none, so that a connected engine
                # alone is not enough: hold two connections open through it, as linux-native-a11y.py does, and wait
                # until the daemon lists them, before the dialog is opened.
                held.extend(self.hold_connections())
            if "tun" in first.needs:
                # What the gateway needs: a connected engine in TUN mode, run by a daemon with the rights to make the
                # device and change the forwarding settings. Waited for by the daemon's own answer, which is what the
                # window's switch reads; a daemon that never gets there fails the group, it is not skipped.
                self.ask("set_tun_mode", {"enabled": True})

                def gateway_available():
                    return bool(self.ask("gateway_status").get("available"))

                if not wait_for(gateway_available, CORE_WAIT):
                    raise RuntimeError(f"the gateway never became available in TUN mode: {self.ask('gateway_status')}")

            # Where the entries are looked for: the window, or, once a node's dialog is open, that dialog only,
            # so that a control of the same name on the page behind it cannot stand in for one of the dialog.
            scope = app
            if "node_dialog" in first.needs:
                if "nodes" not in first.needs:
                    raise RuntimeError("the step 'node_dialog' needs the step 'nodes' before it")
                scope = self.open_node_dialog(app)

            self.take_steps(app, first)

            wanted = {name for entry in entries for name in self.names(entry)[:1]}
            deadline = time.monotonic() + SETTLE
            seen = snapshot(scope)
            while not wanted <= set(seen) and time.monotonic() < deadline:
                time.sleep(0.5)
                seen = snapshot(scope)

            on_page = [m for m in self.markers if any(m in name for name in seen)]
            for marker in on_page:
                self.hits.append({"file": f"window:{first.page}", "marker": marker})

            acked = []
            for entry in entries:
                problems = self.probe(entry, seen, scope)
                if on_page and not first.open:
                    problems.append(f"the page shows a placeholder ({on_page[0]!r})")
                self.outcomes.append((entry, problems))
                if not problems and entry.ack.get("type") in ("toggle", "watch"):
                    acked.append(entry)
            # The watches press in this group's own window; the toggles start windows of their own (a switch is checked
            # again by a window started again). The overview is the one page whose window is unique to the user (the
            # app forwards a second `--page overview` window to the one that is open and exits, see launch flags in
            # window.rs), so the toggles come last and the group's window is closed before the first of them: with it
            # still open, the window of the toggle never appears on the accessibility bus.
            acked.sort(key=lambda entry: entry.ack["type"] != "watch")
            closed = False
            for entry in acked:
                if entry.ack["type"] == "toggle" and not closed:
                    a11y.stop(window)
                    closed = True
                problem = self.ack_watch(app, entry) if entry.ack["type"] == "watch" else self.ack_toggle(first, entry)
                if problem:
                    next(problems for done, problems in self.outcomes if done is entry).append(problem)
        finally:
            if "connected" in first.needs or "direct_egress" in first.needs or "tun" in first.needs:
                try:
                    self.ask("disconnect")
                except RuntimeError:
                    pass
            if server is not None:
                server.shutdown()
            for item in held:
                try:
                    item.close()
                except OSError:
                    pass
            a11y.stop(window)
            self.stop_daemon()

    def hold_connections(self) -> list:
        """Two connections held open through the connected engine to a server of this machine, once the daemon lists
        both. Returns what to close afterwards (the listener and the connections)."""
        address = self.ask("runtime_snapshot")["core"].get("detail") or ""
        if not re.fullmatch(r"127\.0\.0\.1:\d+", address):
            raise RuntimeError(f"the daemon says that its engine listens at {address!r}")
        proxy = int(address.rsplit(":", 1)[1])
        listener = a11y.held_server()
        held = [listener]
        try:
            port = listener.getsockname()[1]
            held.append(a11y.through_proxy(proxy, "127.0.0.1", port))
            held.append(a11y.through_proxy(proxy, "localhost", port))
            wanted = {f"127.0.0.1:{port}", f"localhost:{port}"}
            if not wait_for(lambda: wanted <= {row["target"] for row in self.ask("connections", {"query": ""})["connections"]}, CORE_WAIT):
                raise RuntimeError(f"the daemon never listed the connections {sorted(wanted)}: {self.ask('connections', {'query': ''})}")
        except BaseException:
            for item in held:
                item.close()
            raise
        return held

    def take_steps(self, app, first: Entry) -> None:
        """The steps that open the entries (a tab of the settings window, the list of the policy groups)."""
        for wording_id in first.open:
            name = self.text(wording_id)
            button = wait_for(lambda: step_target(snapshot(app).get(name, [])), 20.0)
            if button is None or not press(button):
                raise RuntimeError(f"the step '{wording_id}' that opens the entries could not be taken")
            time.sleep(0.8)

    def open_node_dialog(self, app):
        """Opens the details dialog of the node 'Test' with the button of its row, as linux-native-a11y.py does, and
        returns the dialog's own node: the nearest ancestor of the Name field that also holds the Save button."""
        list_name = self.text("proxies.list")
        row_name = "Test"
        details_name = self.text("node.details")

        def row():
            for listing, _ in a11y.walk(app):
                if listing.get_name() != list_name or not showing(listing):
                    continue
                for item, _ in a11y.walk(listing):
                    if a11y.role(item) == "list item" and item.get_name() == row_name and showing(item):
                        return item
            return None

        def opener():
            found = row()
            if found is None:
                return None
            for button, _ in a11y.walk(found):
                if (
                    role_is_button(button)
                    and button.get_name() == details_name
                    and showing(button)
                    and button.get_state_set().contains(Atspi.StateType.SENSITIVE)
                ):
                    return button
            return None

        button = wait_for(opener, 30.0)
        if button is None or not press(button):
            raise RuntimeError(f"the details button of the node '{row_name}' could not be pressed")

        field_name = self.text("node.name")
        save_name = self.text("action.save")

        def holds(node):
            """(the node holds the Name field showing the node's name, the node holds the Save button), by one walk
            down from it. The dialog is found from the top, never by climbing from the field with get_parent(): the
            parent of a widget inside an AdwDialog is not reliably the widget the walk down came through."""
            try:
                name = node.get_name() or ""
                has_field = False
                if name == field_name and showing(node):
                    for candidate, _ in a11y.walk(node):
                        try:
                            writer = candidate.get_editable_text_iface()
                        except GLib.Error:
                            writer = None
                        if writer is None:
                            continue
                        reader = candidate.get_text_iface()
                        if reader is not None and Atspi.Text.get_text(
                            reader, 0, Atspi.Text.get_character_count(reader)
                        ) == row_name:
                            has_field = True
                            break
                has_save = role_is_button(node) and name == save_name and showing(node)
                count = node.get_child_count()
            except GLib.Error:
                return False, False, None
            inside = None
            for index in range(count):
                try:
                    child = node.get_child_at_index(index)
                except GLib.Error:
                    continue
                if child is None:
                    continue
                field_in, save_in, smallest = holds(child)
                has_field = has_field or field_in
                has_save = has_save or save_in
                if smallest is not None:
                    inside = smallest
            if inside is not None:
                return True, True, inside
            if has_field and has_save:
                return True, True, node
            return has_field, has_save, None

        def dialog():
            return holds(app)[2]

        found = wait_for(dialog, 30.0)
        if found is None:
            try:
                labels = sorted(n["label"] for s in self.ask("proxies")["sections"] for n in s["nodes"])
            except (RuntimeError, KeyError, OSError) as problem:
                labels = f"unknown ({problem})"
            print(f"[parity] daemon nodes: {labels}", file=sys.stderr, flush=True)
            with contextlib.redirect_stdout(sys.stderr):
                a11y.dump(app)  # what the window did show, for the log
            sys.stderr.flush()
            raise RuntimeError(f"the dialog of the node '{row_name}' never showed its name and a save button")
        time.sleep(0.5)
        return found

    def probe(self, entry: Entry, seen: dict[str, list], scope) -> list[str]:
        names = self.names(entry)
        if not names:
            return [f"'{entry.locator}' has no wording in the catalogue, so no control can carry that name"]
        node = next((n for n in (pick(seen.get(name, []), entry.kind) for name in names) if n is not None), None)
        if node is None:
            where = "in the node's dialog" if "node_dialog" in entry.needs else f"on the '{entry.page}' page"
            near_scope(scope, names)
            return [f"no control named {names} {where}"]
        problems = []
        try:
            enabled = node.get_state_set().contains(Atspi.StateType.SENSITIVE)
            if not enabled and entry.enabled != "conditional":
                # A control the window turns off only while the core is busy (a subscription's row is off while it
                # is being downloaded, which the import of the group's data starts) is not a control that is
                # disabled: give the busy period a bounded time to end. One that stays off still fails below.
                names = self.names(entry)

                def turned_on():
                    again = next((n for n in (pick(snapshot(scope).get(name, []), entry.kind) for name in names) if n is not None), None)
                    if again is not None and again.get_state_set().contains(Atspi.StateType.SENSITIVE):
                        return again
                    return None

                renewed = wait_for(turned_on, ENABLE_WAIT)
                if renewed is not None:
                    node, enabled = renewed, True
            operable = entry.kind in ("button", "switch", "field", "choice", "link", "list", "shortcut")
            if not enabled:
                if entry.enabled != "conditional":
                    problems.append("it is disabled")
            elif operable and not reachable(node):
                problems.append("it cannot be reached with the keyboard or through the accessibility interface")
            if entry.kind == "switch" and node.get_action_iface() is None:
                problems.append("a switch must offer an action")
            if entry.kind == "shortcut":
                description = node.get_description() or ""
                for key in [k.strip() for k in entry.accelerator.replace("/", ",").split(",") if k.strip()]:
                    if key.lower() not in description.lower():
                        problems.append(f"its description {description!r} does not name {key!r}")
        except GLib.Error as error:
            problems.append(f"the control went away while it was checked: {error.message}")
        return problems

    # ---- the daemon's receipt

    def ack_watch(self, app, entry: Entry) -> str | None:
        expected = self.text(entry.ack["expect_after"])
        names = self.names(entry)

        def control():
            seen = snapshot(app)
            return next((n for name in names for n in seen.get(name, []) if n.get_state_set().contains(Atspi.StateType.SENSITIVE)), None)

        node = wait_for(control, CORE_WAIT)
        if node is None or not press(node):
            return "it cannot be pressed through the accessibility interface"
        if not wait_for(lambda: expected in snapshot(app), CORE_WAIT):
            return f"the daemon did not answer the command: the window never said {expected!r}"
        again = wait_for(control, 20.0)
        if again is not None:
            press(again)
        return None

    def diagnosis(self, app, name: str) -> str:
        """What a toggle that did not work leaves to read: the settings window's notice (the core's refusal, or that the
        core was unreachable), the switch's state, and the daemon's own gateway_status. Read-only."""
        found = []
        try:
            failed = self.text("settings.failed").split("{0}")[0]
            unreachable = self.text("settings.unreachable")
            seen = snapshot(app)
            found = [n for n in seen if (failed and n.startswith(failed)) or n == unreachable]
            current = pick(seen.get(name, []), "switch")
            if current is None:
                switch = "gone"
            else:
                switch = f"checked={checked(current)} sensitive={current.get_state_set().contains(Atspi.StateType.SENSITIVE)}"
        except (GLib.Error, KeyError) as problem:
            switch = f"unreadable ({problem})"
        try:
            status = json.dumps(self.ask("gateway_status"), ensure_ascii=False)
        except RuntimeError as problem:
            status = f"unreadable ({problem})"
        return f"notice: {found if found else '(none)'}; switch: {switch}; gateway_status: {status}"

    def ack_toggle(self, first: Entry, entry: Entry) -> str | None:
        name = self.names(entry)[0]
        window = self.start_window(first.page)
        try:
            app = self.ready(window)
            self.take_steps(app, first)

            def node(current):
                return pick(snapshot(current).get(name, []), "switch")

            control = wait_for(lambda: node(app), 20.0)
            if control is None:
                return "the switch went away"
            # A switch that depends on the daemon's state (the gateway, which needs a connected TUN engine) is on once the
            # window has read that state. The state is the daemon's, not the window's: the engine of the group can have
            # been restarted since the group's own wait (its own recovery), so the need is re-established by the daemon's
            # answer first, bounded as the group's wait is, and a daemon that does not get there fails the entry.
            if "tun" in first.needs:
                if not wait_for(lambda: bool(self.ask("gateway_status").get("available")), CORE_WAIT):
                    return f"the daemon's gateway was not available when the window started: {self.diagnosis(app, name)}"

            def sensitive(current):
                n = node(current)
                return n is not None and n.get_state_set().contains(Atspi.StateType.SENSITIVE)

            # A press on a switch that is disabled is dropped without an error by the accessibility interface, so the
            # switch must be on before it is pressed; the window reads the daemon every 2 s, and it is waited for, bounded.
            if not wait_for(lambda: sensitive(app), ENABLE_WAIT):
                return f"the switch stayed disabled although the daemon is ready: {self.diagnosis(app, name)}"
            control = node(app) or control
            before = checked(control)
            if not press(control):
                return "the switch cannot be switched through the accessibility interface"
            if not wait_for(lambda: (lambda n: n is not None and checked(n) != before)(node(app)), 30.0):
                return f"the switch did not change its state when it was switched: {self.diagnosis(app, name)}"
            # The switch moves under the press before the daemon has answered, and moves back when the answer is a refusal
            # (polkit's, the core's), so the state seen at the window is not the proof: the daemon's own state is. For the
            # gateway it must say that it is on, which only happens once polkit has said yes to the real question.
            if entry.locator == "settings.gateway" and before is False:
                if not wait_for(lambda: bool(self.ask("gateway_status").get("on")), CORE_WAIT):
                    return f"the daemon never turned the gateway on, the switch only moved: {self.diagnosis(app, name)}"
            if entry.ack.get("persist"):
                a11y.stop(window)
                window = self.start_window(first.page)
                app = self.ready(window)
                self.take_steps(app, first)
                kept = wait_for(lambda: node(app), 20.0)
                if kept is None or checked(kept) == before:
                    if kept is not None:
                        press(kept)
                    return "the daemon did not keep the state: a window started again reads the old one"
            back = wait_for(lambda: node(app), 20.0)
            if back is None or not press(back):
                return "the switch could not be put back"
            if not wait_for(lambda: (lambda n: n is not None and checked(n) == before)(node(app)), 30.0):
                return "the switch could not be put back"
            return None
        except RuntimeError as problem:
            return f"the switch could not be checked: {problem}"
        finally:
            a11y.stop(window)


def main() -> None:
    if len(sys.argv) != 6:
        sys.exit("usage: parity-gate-linux.py <anixops-net> <anixops-netd> <catalogue.json> <features.json> <report.json>")
    binary, daemon, catalogue, manifest_path, report_path = sys.argv[1:]
    with open(catalogue, encoding="utf-8") as file:
        wording = json.load(file)
    with open(manifest_path, encoding="utf-8") as file:
        manifest = json.load(file)
    Atspi.init()
    a11y.enable_accessibility()

    gate = Gate(binary, daemon, wording, manifest)
    harness = None
    try:
        entries = [e for e in read_entries(manifest) if e.verify == "runtime" and e.kind != "protocol"]
        groups: dict[tuple, list[Entry]] = {}
        for entry in entries:
            groups.setdefault(entry.group, []).append(entry)
        for members in groups.values():
            try:
                gate.check_group(members)
            except (RuntimeError, GLib.Error, SystemExit, OSError) as problem:
                for entry in members:
                    if all(done is not entry for done, _ in gate.outcomes):
                        gate.outcomes.append((entry, [f"the check stopped: {problem}"]))
    except (RuntimeError, OSError) as problem:
        harness = str(problem)
    finally:
        gate.stop_daemon()

    report = {
        "platform": "linux",
        "results": [
            {"feature": e.feature, "locator": e.locator, "result": "fail" if problems else "pass", "problems": problems}
            for e, problems in gate.outcomes
        ],
        "placeholder_hits": gate.hits,
        "harness_error": harness,
    }
    os.makedirs(os.path.dirname(os.path.abspath(report_path)), exist_ok=True)
    with open(report_path, "w", encoding="utf-8") as file:
        json.dump(report, file, ensure_ascii=False, indent=1)
    passed = sum(1 for _, problems in gate.outcomes if not problems)
    print(f"parity-gate-linux: {passed} of {len(gate.outcomes)} entries found; report in {report_path}")


if __name__ == "__main__":
    main()

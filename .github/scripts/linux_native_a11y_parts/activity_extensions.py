"""Moved out of linux-native-a11y.py unchanged, see the module docstring there."""

from __future__ import annotations

import os
import subprocess
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

from .common import WAIT, application, core_ask, fail, role, stop, until, walk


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
            "activity.logs_clear", "activity.traffic_stats", "path.title",
        ):
            control(wording_id)
        # Connected, the path latency section asks the daemon and shows a row for each hop (no node hop while
        # traffic leaves directly, so that one is not asked for).
        for wording_id in ("path.hop.device", "path.hop.gateway", "path.hop.dns", "path.hop.target"):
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

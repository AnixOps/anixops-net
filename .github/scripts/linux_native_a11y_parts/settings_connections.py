"""Moved out of linux-native-a11y.py unchanged, see the module docstring there."""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402

from .common import (
    application,
    children,
    core_ask,
    core_try,
    dump,
    fail,
    operate_by_keyboard,
    role,
    stop,
    until,
    walk,
)
from .subscriptions_groups import ended, held_server, through_proxy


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
        # The clear button's row is persistent: the window only replaces the entry rows above it when the daemon's log
        # changes, so a single press must clear the log (no retries).
        operate("settings.agent_log.clear")
        cleared = None
        deadline = time.monotonic() + 4.0
        while time.monotonic() < deadline:
            cleared = core_ask(endpoint, "agent_access_log", {})
            if cleared == []:
                break
            time.sleep(0.1)
        if cleared != []:
            fail(f"the daemon's log was not empty after one press of {text('settings.agent_log.clear')!r}; "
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
        try:
            return node.get_state_set().contains(Atspi.StateType.SHOWING)
        except GLib.Error:
            return False  # gone while the page redraws: not on screen

    def open_now(query: str = "") -> dict:
        return core_ask(endpoint, "connections", {"query": query})

    def listing():
        return next(
            (node for node, _ in walk(app)
             if role(node) == "list" and node.get_name() == text("overview.connections") and showing(node)),
            None,
        )

    def items() -> list:
        """The list's rows on screen: one per connection, and after an opened one the row with its decision."""
        found = listing()
        if found is None:
            return []
        return [node for node, _ in walk(found) if role(node) == "list item" and showing(node)]

    def rows() -> list:
        return [node for node in items() if node.get_name() != text("connections.trace.title")]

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

    def usable(node, name: str) -> bool:
        try:
            return node.get_name() == name and node.get_state_set().contains(Atspi.StateType.SENSITIVE)
        except GLib.Error:
            return False  # gone while the page redraws

    def named_button(name: str, inside=None):
        return next(
            (node for node, _ in walk(inside or app)
             if role(node) in ("push button", "button") and showing(node) and usable(node, name)),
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

        def decision(target: str) -> tuple:
            """The row of `target`, its button under `wording`, and its decision view while that is on screen."""
            listed_now = items()
            at = next(at for at, found in enumerate(listed_now) if (says(found) or [""])[0] == target)
            drawn = listed_now[at]
            # The decision is in the row directly after the connection's own.
            after = [node for item in listed_now[at + 1:at + 2] for node, _ in walk(item)]

            def button(wording: str):
                return next(
                    (node for node, _ in walk(drawn)
                     if role(node) == "toggle button" and showing(node) and usable(node, text(wording))),
                    None,
                )

            view = next(
                (node for node in after
                 if role(node) not in ("label", "list item") and node.get_name() == text("connections.trace.title") and showing(node)),
                None,
            )
            return drawn, button, view

        # A row is closed until its button opens the route decision.
        _, button, view = decision(by_address)
        if view is not None or button("connections.trace.show") is None:
            fail(f"the row of {by_address} is not closed with a button that shows its route decision")
        push(button("connections.trace.show"), f"the button that shows the decision of {by_address}")
        until(f"the route decision of {by_address}", lambda: decision(by_address)[2] is not None)
        if decision(by_address)[1]("connections.trace.hide") is None:
            fail("the button of an opened row does not say that it hides the route decision")

        # Closing one connection ends that one, for the program that holds it too.
        drawn = next(found for found in rows() if (says(found) or [""])[0] == by_name)
        push(named_button(text("connections.close"), drawn), f"the button that closes {by_name}")
        until(f"the connection to {by_name} to be closed", lambda: ended(channels[by_name]))
        until(f"the dialog to list no connection to {by_name}",
              lambda: by_name not in titles() and by_address in titles() and listed() is not None)
        if ended(channels[by_address]):
            fail(f"closing the connection to {by_name} closed the one to {by_address} too")
        # The list was drawn anew around the row that stays: it is still open.
        if decision(by_address)[2] is None:
            fail(f"the route decision of {by_address} was closed when the list changed")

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

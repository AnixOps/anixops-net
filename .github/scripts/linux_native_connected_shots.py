"""The pictures that only a connected daemon can draw, taken into the folder ui_geometry.py measures.

    linux_native_connected_shots.py <anixops-net> <daemon socket> <catalogue.json> <output directory> <w>x<h>

Run by linux-native-screenshots.sh inside its display. It connects the daemon, holds two connections open through
the engine, and draws the activity page with its path latency section (`activity-latency-*`, at the size given) and
the open connections with the first one's route decision opened (`connections-decision-*`). Each picture's layout
file must show all of what the picture is for: a window takes its picture anyway when its wait runs out.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys

from linux_native_a11y_parts.common import core_ask, fail, until
from linux_native_a11y_parts.subscriptions_groups import held_server, through_proxy

SHOWN = (("zh", "light"), ("en", "dark"))


def layout_of(picture: str) -> list[dict]:
    with open(picture.removesuffix(".png") + ".layout.json", encoding="utf-8") as file:
        return json.load(file)["nodes"]


def row_of(nodes: list[dict], node: dict) -> dict | None:
    """The row a node is in."""
    by_id = {each["id"]: each for each in nodes}
    while node is not None and node["role"] != "row":
        node = by_id.get(node["parent"])
    return node


def whole(nodes: list[dict], picture: str, what: str, wanted) -> dict:
    """The first node that is wanted, which must be on the picture and not cut off."""
    found = next((node for node in nodes if wanted(node)), None)
    if found is None or "visibleFrame" in found:
        fail(f"{os.path.basename(picture)}: {what} is {'missing' if found is None else 'cut off'}")
    return found


def check_latency(picture: str, say) -> None:
    nodes = layout_of(picture)
    title = say("path.title")
    whole(nodes, picture, f"the heading {title!r}", lambda n: n["role"] == "text" and n["label"] == title)
    for kind in ("device", "gateway", "dns", "target"):
        whole(nodes, picture, f"the {kind} hop", lambda n, name=f"activity.path_latency.hop.{kind}": n["name"] == name)
    measured = say("path.measured_at").split("{0}")[0]
    whole(nodes, picture, "the summary", lambda n: n["role"] == "text" and measured in n["label"])
    # Whether a hop has a delay depends on the machine: a CI runner's gateway answers no echo.


def check_decision(picture: str, say) -> None:
    nodes = layout_of(picture)
    title = say("connections.trace.title")
    heading = whole(nodes, picture, f"the heading {title!r}", lambda n: n["role"] == "text" and n["label"] == title)
    row = row_of(nodes, heading)
    if row is None or "visibleFrame" in row:
        fail(f"{os.path.basename(picture)}: the opened row is not on the picture as a whole")


def draw(binary: str, endpoint: str, picture: str, language: str, theme: str, options: list[str]) -> None:
    subprocess.run(
        [binary, "--language", language, "--theme", theme, "--socket", endpoint, "--screenshot", picture, *options],
        check=True,
        timeout=60,
    )


def main() -> None:
    if len(sys.argv) != 6:
        fail("usage: linux_native_connected_shots.py <anixops-net> <socket> <catalogue.json> <directory> <w>x<h>")
    binary, endpoint, catalogue, out, size = sys.argv[1:]
    with open(catalogue, encoding="utf-8") as file:
        wording = json.load(file)
    # This daemon has no subscription: its traffic leaves directly.
    core_ask(endpoint, "set_direct_egress", {"enabled": True})
    core_ask(endpoint, "connect", {})
    until("the daemon to be connected",
          lambda: core_ask(endpoint, "runtime_snapshot", {}).get("connection") == "Connected")
    channels = []
    listener = held_server()
    try:
        address = core_ask(endpoint, "runtime_snapshot", {})["core"].get("detail") or ""
        if not re.fullmatch(r"127\.0\.0\.1:\d+", address):
            fail(f"the daemon says that its engine listens at {address!r}")
        proxy = int(address.rsplit(":", 1)[1])
        port = listener.getsockname()[1]
        targets = set()
        for host in ("127.0.0.1", "localhost"):
            channels.append(through_proxy(proxy, host, port))
            targets.add(f"{host}:{port}")
        until("the daemon to list the held connections",
              lambda: targets <= {row["target"] for row in core_ask(endpoint, "connections", {"query": ""})["connections"]})
        for language, theme in SHOWN:
            def say(wording_id: str) -> str:
                return wording[wording_id][language]

            picture = os.path.join(out, f"activity-latency-{language}-{theme}.png")
            draw(binary, endpoint, picture, language, theme,
                 ["--page", "activity", "--show", "path-latency", "--size", size])
            check_latency(picture, say)
            picture = os.path.join(out, f"connections-decision-{language}-{theme}.png")
            draw(binary, endpoint, picture, language, theme, ["--show", "connection-decision"])
            check_decision(picture, say)
    finally:
        for channel in channels:
            channel.close()
        listener.close()
        core_ask(endpoint, "disconnect", {})


if __name__ == "__main__":
    main()

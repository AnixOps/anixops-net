#!/usr/bin/env python3
"""anixops, the command-line tool, against the real Linux daemon (docs/desktop-cli.md).

Usage: linux-cli-e2e.py <anixops-netd> <anixops>

Starts the daemon on a socket and a data folder of its own and runs the tool as a user would: without a daemon it
exits 69; with one, status and `status -q` (3 while not connected), nothing to connect before an import (69),
import from standard input and from a file, nodes without the node's address or credentials, the mode, selecting a
node, the usage and data errors (64, 65, 66), the words in each language, and that the command-line role reaches
only its own requests: a window's command and an AI tool's request are refused, and nothing the tool did touched
what AI tools may read.
"""

import json
import os
import socket
import struct
import subprocess
import sys
import tempfile
import time

NODE = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#Test"
OTHER = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.10:11112#Other"
SECRETS = ("203.0.113.9", "203.0.113.10", "11111", "11112", "YWVz")


def fail(message: str) -> None:
    print(f"::error::{message}")
    sys.exit(1)


def send(channel: socket.socket, message: dict) -> None:
    payload = json.dumps(message).encode()
    channel.sendall(struct.pack(">I", len(payload)) + payload)


def receive(channel: socket.socket) -> dict:
    def exactly(count: int) -> bytes:
        data = b""
        while len(data) < count:
            more = channel.recv(count - len(data))
            if not more:
                fail("the daemon closed the channel while a command waited for its answer")
            data += more
        return data

    (length,) = struct.unpack(">I", exactly(4))
    return json.loads(exactly(length))


def ask(endpoint: str, role: str, command: str, args: dict):
    """One request as `role` greets, with the daemon's answer: ('ok', value) or ('error', sentence)."""
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as channel:
        channel.settimeout(60)
        channel.connect(endpoint)
        send(channel, {"type": "hello", "protocol": 1, "role": role, "version": "0.0.0"})
        if receive(channel).get("type") != "hello":
            fail("the daemon did not introduce itself")
        send(channel, {"type": "request", "id": 1, "command": command, "args": args})
        while True:
            message = receive(channel)
            if message.get("type") == "response" and message.get("id") == 1:
                if "error" in message:
                    return "error", message["error"]
                return "ok", message.get("ok")


def window(endpoint: str, command: str, args: dict):
    kind, value = ask(endpoint, "window", command, args)
    if kind != "ok":
        fail(f"the daemon refused {command}: {value}")
    return value


def cli(program: str, endpoint: str, *arguments: str, stdin: str = "", lang: str = "en", socket_option: bool = True):
    """Runs the tool; returns (exit code, standard output, standard error)."""
    command = [program]
    if socket_option:
        command += ["--socket", endpoint]
    command += list(arguments)
    environment = dict(os.environ, ANIXOPS_LANG=lang)
    done = subprocess.run(command, input=stdin, capture_output=True, text=True, timeout=120, env=environment)
    return done.returncode, done.stdout, done.stderr


def expect(result, code: int, what: str, contains: str = "", stream: int = 1):
    if result[0] != code:
        fail(f"{what}: exit code {result[0]}, expected {code}\nstdout: {result[1]}\nstderr: {result[2]}")
    if contains and contains not in result[stream]:
        fail(f"{what}: expected {contains!r} in {result[stream]!r}")
    return result


def main() -> None:
    if len(sys.argv) != 3:
        fail("usage: linux-cli-e2e.py <anixops-netd> <anixops>")
    daemon, program = sys.argv[1], sys.argv[2]
    folder = tempfile.mkdtemp(prefix="anixops-cli-e2e-")
    endpoint = os.path.join(folder, "core.sock")

    # The tool by itself: version, help and a mistake need no daemon; a missing daemon is 69.
    expect(cli(program, endpoint, "--version", socket_option=False), 0, "--version", "anixops ")
    expect(cli(program, endpoint, "version"), 0, "version", "anixops ")
    expect(cli(program, endpoint, "--help"), 0, "--help", "anixops <command>")
    expect(cli(program, endpoint, "frobnicate"), 64, "an unknown command", "frobnicate", stream=2)
    expect(cli(program, endpoint, "status", "--timeout", "0"), 64, "a timeout of 0")
    expect(cli(program, endpoint, "status"), 69, "status without the daemon", "not running", stream=2)
    expect(cli(program, endpoint, "status", "-q"), 69, "status -q without the daemon")
    if expect(cli(program, endpoint, "status", "-q"), 69, "status -q is quiet")[2]:
        fail("status -q printed an error")
    expect(cli(program, endpoint, "status", lang="zh"), 69, "status without the daemon, in Chinese", "没有运行", stream=2)

    process = subprocess.Popen([daemon, "--dir", os.path.join(folder, "data"), "--socket", endpoint])
    try:
        deadline = time.monotonic() + 60
        while not os.path.exists(endpoint):
            if process.poll() is not None or time.monotonic() > deadline:
                fail("the daemon did not start listening")
            time.sleep(0.2)

        # Nothing imported yet.
        status = json.loads(expect(cli(program, endpoint, "status", "--json"), 0, "status --json")[1])
        if status.get("ok") is not True or status["status"]["connection"] != "unconfigured":
            fail(f"status of a new installation: {status}")
        if "code" in status:
            fail(f"the tool's own code leaked into --json: {status}")
        expect(cli(program, endpoint, "status", "-q"), 3, "status -q while not connected")
        expect(cli(program, endpoint, "status"), 0, "status", "State: Not set up (unconfigured)")
        expect(cli(program, endpoint, "status", lang="zh"), 0, "status in Chinese", "状态: 未配置")
        expect(cli(program, endpoint, "status", lang="zh-Hant"), 0, "status in Traditional Chinese", "狀態: 未設定")
        expect(cli(program, endpoint, "nodes"), 0, "nodes of a new installation", "No nodes imported yet")
        expect(cli(program, endpoint, "connect"), 69, "connect with nothing imported", "No nodes", stream=2)
        expect(cli(program, endpoint, "test"), 69, "test with nothing imported")

        # Import: standard input, then a file; the answer never echoes the text.
        expect(cli(program, endpoint, "import", "-", stdin=NODE + "\n"), 0, "import from standard input", "Imported")
        nodes_file = os.path.join(folder, "nodes.txt")
        with open(nodes_file, "w") as handle:
            handle.write(OTHER + "\n")
        expect(cli(program, endpoint, "import", nodes_file), 0, "import from a file")
        expect(cli(program, endpoint, "import", os.path.join(folder, "missing.txt")), 66, "import of a missing file")
        expect(cli(program, endpoint, "import", "-", stdin="not a node\nat all\n"), 65, "import of text without a node")

        listed = expect(cli(program, endpoint, "nodes"), 0, "nodes")[1]
        for name in ("Test", "Other", "shadowsocks"):
            if name not in listed:
                fail(f"nodes does not list {name}: {listed}")
        everything = listed + expect(cli(program, endpoint, "nodes", "--json"), 0, "nodes --json")[1]
        for secret in SECRETS:
            if secret in everything:
                fail(f"the node's {secret} reached the tool")
        expect(cli(program, endpoint, "nodes", "--group", "nope"), 65, "nodes of a subscription that is not there")
        expect(cli(program, endpoint, "status", "-q"), 3, "status -q after an import")

        # The mode.
        expect(cli(program, endpoint, "mode"), 0, "mode", "Mode: Rule (rule)")
        expect(cli(program, endpoint, "mode", "global"), 0, "mode global")
        expect(cli(program, endpoint, "mode"), 0, "mode after global", "Mode: Global (global)")
        expect(cli(program, endpoint, "mode", "fast"), 64, "mode fast")

        # Selecting a node, by name; one that is not there is 65.
        expect(cli(program, endpoint, "select", "nope"), 65, "select of a node that is not there")
        expect(cli(program, endpoint, "select", "Other"), 0, "select Other", "Node: Other")
        marked = [line for line in cli(program, endpoint, "nodes")[1].splitlines() if "*" in line]
        if len(marked) != 1 or "Other" not in marked[0]:
            fail(f"nodes does not mark the selected node: {marked}")

        # The command-line role reaches its own requests only.
        for command in ("connect", "runtime_snapshot", "set_routing_mode", "set_agent_access", "set_tun_mode",
                        "runtime_control", "node_share_link", "list_nodes", "import_subscription_text",
                        "agent.status", "agent.engine", "agent.act", "session.confirm_action",
                        "cli", "cli.set_mode"):
            kind, value = ask(endpoint, "cli", command, {"mode": "direct", "text": NODE, "read": True})
            if kind != "error":
                fail(f"the command-line role was answered {command}: {value}")
        # What AI tools may read was not touched by the tool, and the tool works with it off.
        access = window(endpoint, "agent_access", {})
        if access.get("read") is not False or access.get("act") is not False:
            fail(f"access for AI tools changed: {access}")
        # The mode the refused commands tried to set is still global.
        expect(cli(program, endpoint, "mode"), 0, "mode after refused commands", "Mode: Global (global)")
    finally:
        process.terminate()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()

    expect(cli(program, endpoint, "status"), 69, "status after the daemon stopped", "not running", stream=2)
    print("anixops: the daemon answered as expected")


if __name__ == "__main__":
    main()

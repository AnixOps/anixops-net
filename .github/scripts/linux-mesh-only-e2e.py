#!/usr/bin/env python3
"""组网 with the proxy off, through the real Linux daemon (docs/architecture/mesh-client.md, Linux 只开组网).

Usage (as root: the daemon makes a TUN device, routes and an nftables table): linux-mesh-only-e2e.py <anixops-netd>

Starts the daemon on a socket and a data folder of its own, saves and joins a network with nothing else connected,
and checks what Windows' MeshOnlyTests check on its adapter, on the Linux device:

- an engine for the mesh alone answers with its `tunnel` (the page would show a network, not "joining" for ever),
- a TUN device `anxmesh*` is up, the network's subnet is routed to it and no default route (nor either half of one) is,
  and the machine's own default route is the one it was,
- the inbound guard (nftables) is in place and the page reports no `inbound_unprotected`,
- leaving the network takes the device and the guard away,
- a network subnet the machine already routes (a dummy device with the same prefix at metric 600, as NetworkManager
  would have it) is not put on the mesh device: the local route is still the one used, and the page reports `route_overlap`,
- the guard really drops what arrives on a mesh device unsolicited (a veth pair named `anxmeshv0`, a packet from a
  network namespace, the rule's counter),
- the daemon stopped with SIGTERM while joined leaves no device and no table,
- a daemon that is killed leaves no device (the descriptor closes with the process), the one that starts next brings the
  joined network up again on a new device, and one that starts with a guard left behind and nothing joined removes it.
"""

import json
import os
import re
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

NETWORK = "ci-mesh-only"
SUBNET = "10.144.144.0/24"
TABLE = "anixops_net_mesh"
# A legacy network: a managed one without the member list waits for it, builds no links and contributes no routes, and
# this test needs the subnet's route.
CONFIG = {
    "config_version": 1,
    "network": {"name": NETWORK, "secret": "ci-mesh-only-secret", "kind": "legacy"},
    "node": {"role": "access", "address": "10.144.144.5/24"},
    "peers": [{"server": "192.0.2.1", "port": 11010, "transport": "tcp"}],
}


class Failure(Exception):
    pass


def tail(path: str, lines: int = 60) -> str:
    try:
        with open(path, errors="replace") as handle:
            return "".join(handle.readlines()[-lines:])
    except OSError as error:
        return f"(the log could not be read: {error})"


class Daemon:
    def __init__(self, program: str, folder: str):
        self.program = program
        self.data = os.path.join(folder, "data")
        self.endpoint = os.path.join(folder, "core.sock")
        self.process = None
        self.last_status = "(none asked yet)"

    def start(self) -> None:
        if os.path.exists(self.endpoint):
            os.unlink(self.endpoint)
        self.process = subprocess.Popen([self.program, "--dir", self.data, "--socket", self.endpoint])
        deadline = time.monotonic() + 60
        while not os.path.exists(self.endpoint):
            if self.process.poll() is not None or time.monotonic() > deadline:
                raise self.failure("the daemon did not start listening")
            time.sleep(0.2)

    def stop(self, sig: int = signal.SIGTERM) -> None:
        if self.process is None:
            return
        self.process.send_signal(sig)
        try:
            self.process.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.process = None

    def failure(self, message: str) -> Failure:
        log = tail(os.path.join(self.data, "logs", "app.log"))
        return Failure(f"{message}\n--- last mesh_status answer:\n{self.last_status}\n--- the daemon's app.log (last lines):\n{log}")

    def ask(self, command: str, args: dict):
        """One command to the daemon as the user's window sends it."""

        def send(channel: socket.socket, message: dict) -> None:
            payload = json.dumps(message).encode()
            channel.sendall(struct.pack(">I", len(payload)) + payload)

        def receive(channel: socket.socket) -> dict:
            def exactly(count: int) -> bytes:
                data = b""
                while len(data) < count:
                    more = channel.recv(count - len(data))
                    if not more:
                        raise self.failure(f"the daemon closed the channel while {command} waited for its answer")
                    data += more
                return data

            (length,) = struct.unpack(">I", exactly(4))
            return json.loads(exactly(length))

        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as channel:
            channel.settimeout(120)
            channel.connect(self.endpoint)
            send(channel, {"type": "hello", "protocol": 1, "role": "window", "version": "0.0.0"})
            if receive(channel).get("type") != "hello":
                raise self.failure("the daemon did not introduce itself")
            send(channel, {"type": "request", "id": 1, "command": command, "args": args})
            while True:
                message = receive(channel)
                if message.get("type") == "response" and message.get("id") == 1:
                    if "error" in message:
                        raise self.failure(f"the daemon refused {command}: {message['error']}")
                    return message.get("ok")

    def status(self) -> dict:
        answer = self.ask("mesh_status_with_capabilities", {})
        self.last_status = json.dumps(answer)
        return answer.get("status") or {}

    def tunnel(self):
        tunnel = self.status().get("tunnel")
        return tunnel if isinstance(tunnel, dict) else None


def sh(*command: str) -> subprocess.CompletedProcess:
    return subprocess.run(command, capture_output=True, text=True, timeout=30)


def devices() -> list:
    """The names of the mesh devices (`anxmesh*`) the machine has."""
    listed = sh("ip", "-o", "link", "show").stdout
    names = []
    for line in listed.splitlines():
        fields = line.split(": ")
        if len(fields) > 1:
            name = fields[1].split("@")[0].strip()
            if name.startswith("anxmesh"):
                names.append(name)
    return names


def default_routes() -> str:
    return sh("ip", "route", "show", "default").stdout + sh("ip", "-6", "route", "show", "default").stdout


def guard_present() -> bool:
    return sh("nft", "list", "table", "inet", TABLE).returncode == 0


def issue_codes(daemon: "Daemon") -> list:
    return [issue.get("code") for issue in (daemon.status().get("network") or {}).get("local_dns", [])]


def guard_drops() -> int:
    """How many packets the input chain's drop rule has counted."""
    rules = sh("nft", "list", "table", "inet", TABLE).stdout
    found = re.search(r'iifname "anxmesh\*" counter packets (\d+) bytes \d+ drop', rules)
    if not found:
        raise Failure(f"the guard has no counting drop rule:\n{rules}")
    return int(found.group(1))


def poll(done, failure, timeout: float = 60.0):
    deadline = time.monotonic() + timeout
    while True:
        value = done()
        if value:
            return value
        if time.monotonic() > deadline:
            raise failure()
        time.sleep(0.25)


def run(daemon: Daemon) -> None:
    if os.geteuid() != 0:
        raise Failure("run as root: the daemon makes a TUN device, routes and an nftables table")
    for program in ("ip", "nft"):
        if sh("which", program).returncode != 0:
            raise Failure(f"{program} is not installed")
    if not os.path.exists("/dev/net/tun"):
        raise Failure("/dev/net/tun is not there")
    if devices():
        raise Failure(f"a mesh device is there before the test: {devices()}")
    if guard_present():
        raise Failure("the guard's table is there before the test")
    before = default_routes()
    if not before.strip():
        raise Failure("the machine has no default route to leave alone")

    daemon.start()
    # The proxy is off: nothing is connected and nothing runs for the mesh.
    if daemon.tunnel() is not None:
        raise daemon.failure("an engine answers before any network was saved")

    # The machine already routes the network's subnet (a dummy device, metric 600 like a Wi-Fi route under NetworkManager):
    # the mesh must not take it over, and says so.
    if sh("ip", "link", "add", "anxlan0", "type", "dummy").returncode != 0:
        raise Failure("could not make a dummy device")
    try:
        for command in (
            ("ip", "link", "set", "anxlan0", "up"),
            ("ip", "addr", "add", "203.0.113.1/32", "dev", "anxlan0"),
            ("ip", "route", "add", SUBNET, "dev", "anxlan0", "metric", "600"),
        ):
            if sh(*command).returncode != 0:
                raise Failure(f"could not run {' '.join(command)}")
        daemon.ask("save_mesh_network", {"config": CONFIG})
        poll(devices, lambda: daemon.failure("no mesh device came up beside the local route"), 60)
        name = devices()[0]
        poll(
            lambda: "route_overlap" in issue_codes(daemon),
            lambda: daemon.failure("the page does not report the route left out for overlapping the local one"),
            30,
        )
        if SUBNET in sh("ip", "route", "show", "dev", name).stdout:
            raise daemon.failure(f"{SUBNET} was put on {name} although the machine routes it already")
        chosen = sh("ip", "route", "get", "10.144.144.9").stdout
        if "anxlan0" not in chosen:
            raise daemon.failure(f"the local route is not the one used: {chosen!r}")
        daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
        poll(lambda: not devices(), lambda: daemon.failure("the device is still there after leaving"), 30)
    finally:
        sh("ip", "link", "del", "anxlan0")
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})

    # An engine runs for the mesh alone: it answers with its tunnel, its device is up with the subnet routed to it.
    tunnel = poll(daemon.tunnel, lambda: daemon.failure("no engine answers for the mesh alone"))
    if int(tunnel.get("routesVersion", 0)) < 1:
        raise daemon.failure(f"the tunnel has no routes version: {tunnel}")
    names = poll(devices, lambda: daemon.failure("no mesh device came up"), 30)
    if len(names) != 1:
        raise daemon.failure(f"expected one mesh device, found {names}")
    name = names[0]

    def routed():
        return SUBNET in sh("ip", "route", "show", "dev", name).stdout

    poll(routed, lambda: daemon.failure(f"{SUBNET} is not routed to {name}: {sh('ip', 'route', 'show', 'dev', name).stdout!r}"), 30)
    routes = sh("ip", "route", "show", "dev", name).stdout + sh("ip", "-6", "route", "show", "dev", name).stdout
    for forbidden in ("default", "0.0.0.0/1", "128.0.0.0/1", "::/1", "8000::/1"):
        if any(line.split()[:1] == [forbidden] for line in routes.splitlines()):
            raise daemon.failure(f"the mesh device carries {forbidden}: {routes!r}")
    if default_routes() != before:
        raise daemon.failure(f"the machine's default route changed:\n{before}\n->\n{default_routes()}")

    # The guard is in place, drops what the mesh sends in, and the page says nothing is wrong with it.
    if not guard_present():
        raise daemon.failure("the inbound guard is not in place")
    rules = sh("nft", "list", "table", "inet", TABLE).stdout
    if 'iifname "anxmesh*" counter packets' not in rules:
        raise daemon.failure(f"the guard does not drop what arrives on the device:\n{rules}")
    issues = issue_codes(daemon)
    if "inbound_unprotected" in issues or "route_overlap" in issues:
        raise daemon.failure(f"the page reports a problem with the device: {issues}")

    # The guard drops what arrives on a mesh device unsolicited: a packet from a network namespace over a veth pair
    # named like the mesh devices.
    dropped = guard_drops()
    try:
        for command in (
            ("ip", "netns", "add", "anxpeer"),
            ("ip", "link", "add", "anxmeshv0", "type", "veth", "peer", "name", "peerv0"),
            ("ip", "link", "set", "peerv0", "netns", "anxpeer"),
            ("ip", "addr", "add", "192.0.2.1/24", "dev", "anxmeshv0"),
            ("ip", "link", "set", "anxmeshv0", "up"),
            ("ip", "netns", "exec", "anxpeer", "ip", "addr", "add", "192.0.2.2/24", "dev", "peerv0"),
            ("ip", "netns", "exec", "anxpeer", "ip", "link", "set", "peerv0", "up"),
            (
                "ip", "netns", "exec", "anxpeer", "python3", "-c",
                "import socket;s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM);"
                "[s.sendto(b'x',('192.0.2.1',9)) for _ in range(5)]",
            ),
        ):
            done = sh(*command)
            if done.returncode != 0:
                raise Failure(f"could not run {' '.join(command)}: {done.stderr.strip()}")
        poll(
            lambda: guard_drops() > dropped,
            lambda: daemon.failure(f"the guard dropped nothing of what arrived on a mesh device ({guard_drops()} drops)"),
            15,
        )
    finally:
        sh("ip", "link", "del", "anxmeshv0")
        sh("ip", "netns", "del", "anxpeer")

    # Left: the engine stops, the device and the guard go.
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
    poll(lambda: not devices(), lambda: daemon.failure(f"the device is still there after leaving: {devices()}"), 30)
    poll(lambda: not guard_present(), lambda: daemon.failure("the guard is still there after leaving"), 30)
    if daemon.tunnel() is not None:
        raise daemon.failure("an engine still answers after leaving")
    if default_routes() != before:
        raise daemon.failure("the machine's default route changed after leaving")

    # Stopped with SIGTERM while joined: the device and the guard go with the engine.
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})
    poll(devices, lambda: daemon.failure("no mesh device came up for the SIGTERM test"), 60)
    daemon.stop()
    if devices() or guard_present():
        raise Failure(f"something is left after SIGTERM while joined: {devices()} {guard_present()}")
    daemon.start()
    poll(devices, lambda: daemon.failure("no mesh device after the daemon started again"), 60)

    # A daemon that dies leaves no device: its descriptor closes with it.
    daemon.stop(signal.SIGKILL)
    poll(lambda: not devices(), lambda: Failure(f"the device outlived the daemon: {devices()}"), 15)

    # The next daemon brings the joined network up again on a new device (the guard of the dead one is replaced).
    daemon.start()
    poll(devices, lambda: daemon.failure("no mesh device after the daemon started again"), 60)
    poll(guard_present, lambda: daemon.failure("no guard after the daemon started again"), 30)
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
    poll(lambda: not devices() and not guard_present(), lambda: daemon.failure("the device or guard is still there after leaving"), 30)

    # A guard a crash left, with nothing joined: removed when the daemon starts.
    daemon.stop()
    if sh("nft", "add", "table", "inet", TABLE).returncode != 0:
        raise Failure("could not make the leftover table")
    daemon.start()
    poll(lambda: not guard_present(), lambda: daemon.failure("a leftover guard was not removed at the start"), 30)

    daemon.ask("remove_mesh_network", {"network": NETWORK})
    daemon.stop()
    if devices() or guard_present():
        raise Failure(f"something is left after the daemon stopped: {devices()} {guard_present()}")
    if default_routes() != before:
        raise Failure("the machine's default route changed")


def main() -> None:
    if len(sys.argv) != 2:
        print("usage: linux-mesh-only-e2e.py <anixops-netd>")
        sys.exit(2)
    folder = tempfile.mkdtemp(prefix="anixops-mesh-only-e2e-")
    daemon = Daemon(sys.argv[1], folder)
    try:
        run(daemon)
    except Failure as failure:
        print(f"::error::{failure}")
        sys.exit(1)
    finally:
        daemon.stop(signal.SIGKILL)
        # Whatever failed, the machine is left as it was found.
        sh("nft", "delete", "table", "inet", TABLE)
        sh("ip", "link", "del", "anxlan0")
        sh("ip", "link", "del", "anxmeshv0")
        sh("ip", "netns", "del", "anxpeer")
    print("the mesh alone ran on its own device with the proxy off, and left nothing behind")


if __name__ == "__main__":
    main()

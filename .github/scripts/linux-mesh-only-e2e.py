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
- the node listens on its port over TCP and UDP, with the proxy off and beside the local proxy (a node that does not is
  shown by its members as "does not accept direct connections"),
- the guard really drops what arrives on a mesh device unsolicited (a veth pair named `anxmeshv0`, a packet from a
  network namespace, the rule's counter),
- the daemon stopped with SIGTERM while joined leaves no device and no table,
- a daemon that is killed leaves no device (the descriptor closes with the process), the one that starts next brings the
  joined network up again on a new device, and one that starts with a guard left behind and nothing joined removes it,
- with the local proxy connected and the network joined the mesh keeps running beside the proxy (same device, routes,
  guard; the proxy listener answers and relays a connection to a local echo server through a SOCKS5 CONNECT, so its
  traffic is not touched; the page does not say the mesh is paused),
- beside the local proxy a SOCKS5 CONNECT to an address inside the mesh's subnet leaves through the mesh device, not
  through the physical interface (the mesh engine installs no process-wide socket protector, which would pin the proxy's
  direct connections to the physical card; a loopback target never reaches the protector, so it cannot show this),
- when the route step fails (a real system condition: the same prefix and metric already routed through a device the
  daemon does not count as the machine's own) traffic to the mesh's range is rejected by the block table and its counter
  counts it, and the block goes once the route can be put on,
- a daemon killed while the block stands leaves the table, the next one adopts it and lifts it after a successful apply,
  and one that starts with a block left behind and nothing joined removes it.

The test network's range is 10.144.144.0/24: the mesh carries private ranges only, so the documentation ranges would be
left out of the routes. Nothing leaves the machine: the peer is 192.0.2.1 (documentation range), which does not answer.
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
import threading
import time

NETWORK = "ci-mesh-only"
# The mesh's range. Private 10.x is right here: the mesh only carries private ranges (anything else is left out of the
# routes), so a documentation range cannot stand in for it. Nothing leaves the machine; the only other address the test
# configures is the peer, 192.0.2.1 (documentation range), which does not answer.
SUBNET = "10.144.144.0/24"
# The longest the daemon waits before it tries a failed start again (mesh_dns::retry_wait: 5 s doubling up to 60 s).
MAX_RETRY_WAIT = 60
# How long the block may stand after its cause is gone, if the daemon is not nudged: one full retry wait for a try that
# is already running its wait out, one more for a try that fails once more while the cause is being removed, and a margin
# for the start itself.
LIFT_WAIT = 2 * MAX_RETRY_WAIT + 30
TABLE = "anixops_net_mesh"
BLOCK_TABLE = "anixops_net_mesh_block"
# An address inside the mesh's range that is not this node's: a proxied connection to it must follow the routing table
# into the mesh device.
MEMBER = "10.144.144.9"
PROBE_TABLE = "anixops_e2e_probe"
# The local proxy's default listening port.
PROXY_PORT = 7890
# A device named like the proxy's TUN devices: the daemon leaves the routes through it out of its overlap check (they are
# its own kind), while the kernel still refuses a second route with the same prefix and metric.
FAKE_TUN = "anxtunx0"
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


def block_present() -> bool:
    return sh("nft", "list", "table", "inet", BLOCK_TABLE).returncode == 0


def block_rejects() -> int:
    """How many TCP packets to the mesh's range the block table's reject rule has counted."""
    rules = sh("nft", "list", "table", "inet", BLOCK_TABLE).stdout
    found = re.search(r"tcp counter packets (\d+) bytes \d+ reject with tcp reset", rules)
    if not found:
        raise Failure(f"the block has no counting reject rule:\n{rules}")
    return int(found.group(1))


def routes_to(name: str) -> bool:
    return SUBNET in sh("ip", "route", "show", "dev", name).stdout


def proxy_answers() -> bool:
    """The local proxy's listener answers a SOCKS5 greeting."""
    try:
        with socket.create_connection(("127.0.0.1", PROXY_PORT), timeout=3) as channel:
            channel.sendall(b"\x05\x01\x00")
            return channel.recv(2) == b"\x05\x00"
    except OSError:
        return False


def proxy_relays() -> bool:
    """The local proxy carries a connection: a SOCKS5 CONNECT to a local echo server, and what is sent comes back."""
    server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    server.bind(("127.0.0.1", 0))
    server.listen(1)
    port = server.getsockname()[1]

    def echo() -> None:
        try:
            connection, _ = server.accept()
            with connection:
                connection.sendall(connection.recv(64))
        except OSError:
            pass

    thread = threading.Thread(target=echo, daemon=True)
    thread.start()
    try:
        with socket.create_connection(("127.0.0.1", PROXY_PORT), timeout=5) as channel:
            channel.sendall(b"\x05\x01\x00")
            if channel.recv(2) != b"\x05\x00":
                return False
            channel.sendall(b"\x05\x01\x00\x01" + socket.inet_aton("127.0.0.1") + struct.pack(">H", port))
            reply = channel.recv(10)
            if len(reply) < 2 or reply[1] != 0:
                return False
            channel.sendall(b"mesh-beside-proxy")
            return channel.recv(64) == b"mesh-beside-proxy"
    except OSError:
        return False
    finally:
        server.close()
        thread.join(timeout=5)


def install_probe(name: str) -> None:
    """Counts the TCP packets the machine sends to MEMBER:80, by the interface they leave through."""
    rules = (
        f"table inet {PROBE_TABLE} {{\n"
        "  chain out {\n"
        "    type filter hook output priority 0; policy accept;\n"
        f'    ip daddr {MEMBER} tcp dport 80 oifname "{name}" counter comment "mesh"\n'
        f'    ip daddr {MEMBER} tcp dport 80 oifname != "{name}" counter comment "other"\n'
        "  }\n"
        "}\n"
    )
    done = subprocess.run(["nft", "-f", "-"], input=rules, capture_output=True, text=True, timeout=30)
    if done.returncode != 0:
        raise Failure(f"the probe table could not be installed: {done.stderr.strip()}")


def probe_counts() -> dict:
    """Packets to MEMBER:80 that left through the mesh device (`mesh`) and through any other interface (`other`)."""
    listed = sh("nft", "list", "table", "inet", PROBE_TABLE).stdout
    counts = {}
    for label in ("mesh", "other"):
        found = re.search(rf'counter packets (\d+) bytes \d+ comment "{label}"', listed)
        if not found:
            raise Failure(f"the probe table has no counter {label}:\n{listed}")
        counts[label] = int(found.group(1))
    return counts


def proxy_reaches_the_mesh(daemon: "Daemon", name: str) -> None:
    """A SOCKS5 CONNECT through the local proxy to a member of the mesh's range is sent into the mesh device and not out
    of the physical interface. Nobody answers (the peer is a documentation address), so the CONNECT itself fails; what
    counts is where its first packets go."""
    install_probe(name)
    try:
        with socket.create_connection(("127.0.0.1", PROXY_PORT), timeout=5) as channel:
            channel.sendall(b"\x05\x01\x00")
            if channel.recv(2) != b"\x05\x00":
                raise daemon.failure("the local proxy does not answer the SOCKS5 greeting")
            channel.sendall(b"\x05\x01\x00\x01" + socket.inet_aton(MEMBER) + struct.pack(">H", 80))
            channel.settimeout(2)
            try:
                channel.recv(10)
            except OSError:
                pass
            poll(
                lambda: probe_counts()["mesh"] > 0 or probe_counts()["other"] > 0,
                lambda: daemon.failure(f"the CONNECT to {MEMBER} sent nothing: {probe_counts()}"),
                20,
            )
        time.sleep(2)
        counts = probe_counts()
        if counts["other"] > 0 or counts["mesh"] == 0:
            raise daemon.failure(
                f"a proxied connection to {MEMBER}, inside the mesh's range, does not follow the routing table "
                f"into {name}: {counts} (the process-wide socket protector pins it to the physical interface)"
            )
    finally:
        sh("nft", "delete", "table", "inet", PROBE_TABLE)


def fake_tun_route() -> None:
    """Routes the network's subnet through a device the daemon does not count as the machine's own."""
    for command in (
        ("ip", "link", "add", FAKE_TUN, "type", "dummy"),
        ("ip", "link", "set", FAKE_TUN, "up"),
        ("ip", "route", "add", SUBNET, "dev", FAKE_TUN, "metric", "2000"),
    ):
        done = sh(*command)
        if done.returncode != 0:
            raise Failure(f"could not run {' '.join(command)}: {done.stderr.strip()}")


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
    if block_present():
        raise Failure("the block's table is there before the test")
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
    listens(daemon, "with the proxy off")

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

    local_proxy_beside_the_mesh(daemon)
    failed_routes_are_blocked(daemon)
    block_survives_a_crash(daemon)
    block_left_with_nothing_joined(daemon)

    daemon.ask("remove_mesh_network", {"network": NETWORK})
    daemon.stop()
    if devices() or guard_present() or block_present():
        raise Failure(
            f"something is left after the daemon stopped: {devices()} {guard_present()} {block_present()}"
        )
    if default_routes() != before:
        raise Failure("the machine's default route changed")


def listens(daemon: "Daemon", when: str) -> None:
    """The node accepts direct connections: it listens on its port over TCP and over UDP. A node that does not listen is
    what a member shows as "does not accept direct connections"; the saved network has the shared default listen port
    (the test config names none), and the engine must hold it open, with the proxy off and beside the local proxy."""
    form = daemon.ask("mesh_network_form", {"network": NETWORK})
    port = form.get("listen")
    if not isinstance(port, str) or not port.isdigit():
        raise daemon.failure(f"the node does not listen {when} (the network's listen is not a port): {form}")

    def bound(kind: str) -> bool:
        return bool(sh("ss", "-H", f"-l{kind}n", "sport", "=", f":{port}").stdout.strip())

    for kind, label in (("t", "TCP"), ("u", "UDP")):
        poll(
            lambda kind=kind: bound(kind),
            lambda label=label: daemon.failure(f"nothing listens on {label} port {port} {when}, so members cannot connect directly"),
            30,
        )


def local_proxy_beside_the_mesh(daemon: Daemon) -> None:
    """The local proxy connected with the network joined: the mesh is not paused and the proxy is not touched."""
    daemon.ask("set_direct_egress", {"enabled": True})
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})
    name = poll(devices, lambda: daemon.failure("no mesh device came up"), 60)[0]
    poll(lambda: routes_to(name), lambda: daemon.failure(f"{SUBNET} is not routed to {name}"), 30)
    daemon.ask("connect", {})
    poll(proxy_answers, lambda: daemon.failure("the local proxy's listener does not answer"), 30)
    poll(proxy_relays, lambda: daemon.failure("the local proxy does not carry a connection beside the mesh"), 30)
    proxy_reaches_the_mesh(daemon, name)
    if devices() != [name]:
        raise daemon.failure(f"the proxy changed the mesh device: {devices()} instead of {[name]}")
    if not routes_to(name):
        raise daemon.failure(f"{SUBNET} is not routed to {name} while the proxy runs")
    if name not in sh("ip", "route", "get", "10.144.144.9").stdout:
        raise daemon.failure("traffic to the mesh's range does not leave through the mesh device beside the proxy")
    if not guard_present():
        raise daemon.failure("the inbound guard is gone while the proxy runs")
    if block_present():
        raise daemon.failure("a block stands although the adapter is healthy")
    if daemon.tunnel() is None:
        raise daemon.failure("no engine answers for the mesh beside the proxy")
    listens(daemon, "beside the local proxy")
    failure = (daemon.status().get("network") or {}).get("failure") or {}
    if failure.get("code") == "paused_local_proxy":
        raise daemon.failure("the page says the mesh is paused by the local proxy")
    answer = daemon.ask("mesh_status_with_capabilities", {})
    features = ((answer.get("capabilities") or {}).get("capabilities") or {}).get("mesh_features")
    if answer.get("capabilities") and "mesh_local_proxy" not in (features or []):
        raise daemon.failure(f"the capability mesh_local_proxy is not declared: {features}")
    daemon.ask("disconnect", {})
    poll(lambda: not proxy_answers(), lambda: daemon.failure("the proxy still answers after disconnecting"), 20)
    if devices() != [name] or not routes_to(name):
        raise daemon.failure("disconnecting the proxy took the mesh's device or routes")
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
    poll(lambda: not devices() and not guard_present(), lambda: daemon.failure("the device is still there after leaving"), 30)


def failed_routes_are_blocked(daemon: Daemon) -> None:
    """A route that cannot be put on: the mesh's range is rejected, not sent over the default route; then it recovers."""
    fake_tun_route()
    try:
        daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})
        poll(block_present, lambda: daemon.failure("the mesh's range is not blocked although its route failed"), 90)
        rules = sh("nft", "list", "table", "inet", BLOCK_TABLE).stdout
        if SUBNET not in rules:
            raise daemon.failure(f"the block does not name {SUBNET}:\n{rules}")
        rejected = block_rejects()
        try:
            socket.create_connection(("10.144.144.9", 80), timeout=5).close()
            raise daemon.failure("a connection to the mesh's range was made while it is blocked")
        except ConnectionRefusedError:
            pass
        except OSError as error:
            raise daemon.failure(f"traffic to the mesh's range was not rejected by the block: {error}")
        poll(
            lambda: block_rejects() > rejected,
            lambda: daemon.failure("the block's counter did not count the rejected traffic"),
            15,
        )
        poll(
            lambda: ((daemon.status().get("network") or {}).get("failure") or {}).get("code") == "route_failed",
            lambda: daemon.failure("the page does not report the route fault"),
            30,
        )
    finally:
        sh("ip", "link", "del", FAKE_TUN)
    # The route can be put on now. Joining again is the user's action that makes the daemon try a start at once, instead of
    # after the retry wait; the block is lifted after that apply. LIFT_WAIT covers a nudge that is missed.
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})
    poll(lambda: not block_present(), lambda: daemon.failure("the block was not lifted after the route went on"), LIFT_WAIT)
    name = poll(devices, lambda: daemon.failure("no mesh device after the route went on"), 60)[0]
    poll(lambda: routes_to(name), lambda: daemon.failure(f"{SUBNET} is not routed to {name} after recovering"), 30)
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
    poll(lambda: not devices() and not block_present(), lambda: daemon.failure("something is left after leaving"), 30)


def block_survives_a_crash(daemon: Daemon) -> None:
    """A daemon that dies with the block in place leaves the table; the next one adopts it and lifts it after applying."""
    fake_tun_route()
    try:
        daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": True})
        poll(block_present, lambda: daemon.failure("the mesh's range is not blocked although its route failed"), 90)
        daemon.stop(signal.SIGKILL)
        if not block_present():
            raise Failure("the block did not outlast the daemon")
    finally:
        sh("ip", "link", "del", FAKE_TUN)
    daemon.start()
    log = tail(os.path.join(daemon.data, "logs", "app.log"), 400)
    if "a block on the mesh's ranges from an earlier run stands" not in log:
        raise daemon.failure("the daemon did not adopt the block an earlier run left")
    poll(lambda: not block_present(), lambda: daemon.failure("the adopted block was not lifted after applying"), 90)
    name = poll(devices, lambda: daemon.failure("no mesh device after adopting the block"), 60)[0]
    poll(lambda: routes_to(name), lambda: daemon.failure(f"{SUBNET} is not routed to {name} after adopting"), 30)
    daemon.ask("set_mesh_joined", {"network": NETWORK, "joined": False})
    poll(lambda: not devices() and not block_present(), lambda: daemon.failure("something is left after leaving"), 30)


def block_left_with_nothing_joined(daemon: Daemon) -> None:
    """A block a crash left, with the mesh off: lifted when the daemon starts."""
    daemon.stop()
    if sh("nft", "add", "table", "inet", BLOCK_TABLE).returncode != 0:
        raise Failure("could not make the leftover block table")
    daemon.start()
    poll(lambda: not block_present(), lambda: daemon.failure("a leftover block was not lifted at the start"), 30)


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
        sh("nft", "delete", "table", "inet", BLOCK_TABLE)
        sh("ip", "link", "del", FAKE_TUN)
        sh("ip", "link", "del", "anxlan0")
        sh("ip", "link", "del", "anxmeshv0")
        sh("ip", "netns", "del", "anxpeer")
    print("the mesh alone ran on its own device with the proxy off, and left nothing behind")


if __name__ == "__main__":
    main()

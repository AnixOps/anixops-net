#!/usr/bin/env python3
"""组网 across several nodes, through the real Linux daemon (docs/architecture/mesh-client.md, 三种模式的切换 and 为其他成员转发).

Usage (as root: network namespaces, TUN devices, nftables):
    linux-mesh-paths-e2e.py <anixops-netd> <anixops-mesh>

Every machine is a network namespace, wired to its neighbours by a veth pair only (nothing is forwarded between the
underlay links, so a member reaches a member two links away only through the mesh). The node under test is the real
daemon, `anixops-netd`, in its own namespace and mount namespace; the other members are headless `anixops-mesh run`
nodes built from the kernel revision this repository pins. The test network is a legacy one with the range
10.144.144.0/24 (the mesh carries private ranges only); the underlay links use the documentation ranges and nothing
leaves the machine.

Scenario one, a chain `a (daemon) - b - d - c` where b and d relay for the others:

- in the mesh alone and in TUN proxy mode (the proxy connected with direct egress, `set_tun_mode`), from the namespace
  of the daemon, with the traceroute program: an ICMP, a UDP and a TCP SYN probe to c show the members on the way in
  order (b, then d, then c), with a measured round trip for every answer and no answer from a member that is not on the
  path;
- in both modes a member answers ping, a TCP connection to a service on c is carried and echoed, and the engine
  answers the member's internal domain name on its resolver address.

Scenario two, `p - r (daemon) - q` where r's switch for relaying (`mesh_set_relay`) is the thing under test: with the
switch off p and q are both members of r's network and cannot reach each other; switched on they can; switched off
again they cannot.

Failures print every node's log, the daemon's log, the addresses and routes of every namespace and the daemon's last
status. Windows has no namespaces: its checklist is in docs/manual-intervention.md.
"""

import json
import os
import re
import shutil
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time

NETWORK = "ci-mesh-paths"
SECRET = "ci-mesh-paths-secret"
# The mesh's range: the mesh carries private ranges only, so a documentation range cannot stand in for it.
SUBNET = "10.144.144.0/24"
ADDRESS = {
    "a": "10.144.144.1",
    "b": "10.144.144.2",
    "d": "10.144.144.3",
    "c": "10.144.144.4",
    "p": "10.144.144.5",
    "r": "10.144.144.6",
    "q": "10.144.144.7",
}
# The underlay links, one documentation range each: the first machine of a link is .1, the second .2.
LINKS = ("192.0.2", "198.51.100", "203.0.113")
LISTEN_PORT = 11010
# A TCP service on c, and the UDP ports of the traceroute program's default range that nobody listens on.
SERVICE_PORT = 55002
# What a member's internal domain name is: the host name it reports and the default suffix (core mesh-module.md, dns).
SUFFIX = "mesh.internal"
RESOLVER = "198.18.0.2"
# The longest the mesh takes to carry a first packet after the nodes start, and a window that must stay silent.
REACH = 90
SILENCE = 15
# The TUN proxy mode's devices.
TUN_PREFIX = "anxtun"

TCP_CLIENT = r"""
import socket, sys
channel = socket.create_connection((sys.argv[1], int(sys.argv[2])), timeout=5)
channel.sendall(b"mesh-member")
print(channel.recv(64).decode())
"""
TCP_SERVER = r"""
import socket, sys
server = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind(("0.0.0.0", int(sys.argv[1])))
server.listen(8)
while True:
    connection, _ = server.accept()
    with connection:
        connection.sendall(connection.recv(64))
"""
# One DNS query for an A record: prints the response code and the addresses.
DNS_CLIENT = r"""
import socket, struct, sys
name, server = sys.argv[1], sys.argv[2]
query = struct.pack(">HHHHHH", 0x1234, 0x0100, 1, 0, 0, 0)
for label in name.split("."):
    query += bytes([len(label)]) + label.encode()
query += b"\x00" + struct.pack(">HH", 1, 1)
channel = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
channel.settimeout(3)
channel.sendto(query, (server, 53))
data, _ = channel.recvfrom(2048)
rcode = data[3] & 15
answers = struct.unpack(">H", data[6:8])[0]
position = 12
while data[position] != 0:
    position += 1 + data[position]
position += 5
found = []
for _ in range(answers):
    if data[position] & 0xC0 == 0xC0:
        position += 2
    else:
        while data[position] != 0:
            position += 1 + data[position]
        position += 1
    kind, _, _, length = struct.unpack(">HHIH", data[position:position + 10])
    position += 10
    if kind == 1:
        found.append(socket.inet_ntoa(data[position:position + 4]))
    position += length
print(rcode, *found)
"""


class Failure(Exception):
    pass


def run(*command: str, timeout: float = 30, check: bool = False) -> subprocess.CompletedProcess:
    done = subprocess.run(command, capture_output=True, text=True, timeout=timeout)
    if check and done.returncode != 0:
        raise Failure(f"{' '.join(command)} exited {done.returncode}: {done.stderr.strip()}")
    return done


def poll(done, failure, timeout: float = 60.0, step: float = 0.5):
    deadline = time.monotonic() + timeout
    while True:
        value = done()
        if value:
            return value
        if time.monotonic() > deadline:
            raise failure()
        time.sleep(step)


def tail(path: str, lines: int = 80) -> str:
    try:
        with open(path, errors="replace") as handle:
            return "".join(handle.readlines()[-lines:])
    except OSError as error:
        return f"(could not be read: {error})"


class Process:
    """A program of the test in the background: its own process group, its output in files."""

    def __init__(self, label: str, command: list, folder: str):
        self.label = label
        self.out = os.path.join(folder, f"{label}.stdout")
        self.err = os.path.join(folder, f"{label}.stderr")
        with open(self.out, "w") as out, open(self.err, "w") as err:
            self.process = subprocess.Popen(command, stdout=out, stderr=err, start_new_session=True)

    def alive(self) -> bool:
        return self.process.poll() is None

    def stop(self, sig: int = signal.SIGTERM) -> None:
        if self.process.poll() is None:
            try:
                os.killpg(self.process.pid, sig)
                self.process.wait(timeout=15)
            except (ProcessLookupError, subprocess.TimeoutExpired):
                try:
                    os.killpg(self.process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                self.process.wait(timeout=10)

    def logs(self) -> str:
        return f"--- {self.label} stdout\n{tail(self.out)}\n--- {self.label} stderr\n{tail(self.err)}"


class Machine:
    """A network namespace standing for one host."""

    def __init__(self, lab: "Lab", name: str):
        self.lab = lab
        self.name = name
        self.ns = f"{lab.prefix}-{name}"
        self.links = 0
        self.run_dir = os.path.join(lab.folder, f"run-{name}")
        os.mkdir(self.run_dir, 0o755)
        os.chmod(self.run_dir, 0o755)
        run("ip", "netns", "add", self.ns, check=True)
        self.exec("ip", "link", "set", "lo", "up", check=True)

    def exec(self, *command: str, timeout: float = 30, check: bool = False) -> subprocess.CompletedProcess:
        return run("ip", "netns", "exec", self.ns, *command, timeout=timeout, check=check)

    def background(self, label: str, command: list) -> Process:
        process = Process(f"{self.name}-{label}", ["ip", "netns", "exec", self.ns, *command], self.lab.folder)
        self.lab.processes.append(process)
        return process

    def private_mount(self, label: str, script: str, command: list) -> Process:
        """`command` in this namespace and a mount namespace of its own: `script` runs first (with this machine's own
        directory as $1), as a real host has its own /run."""
        return self.background(
            label,
            ["unshare", "--mount", "--propagation", "private", "sh", "-c", script, "sh", self.run_dir, *command],
        )

    def ping(self, address: str, wait: int = 1) -> bool:
        return self.exec("ping", "-n", "-q", "-c", "1", "-W", str(wait), address, timeout=wait + 10).returncode == 0

    def reach(self, address: str, timeout: float, what: str) -> None:
        poll(lambda: self.ping(address), lambda: self.lab.failure(f"{what}: {self.name} cannot reach {address}"), timeout)

    def silent(self, address: str, window: float, what: str) -> None:
        deadline = time.monotonic() + window
        while time.monotonic() < deadline:
            if self.ping(address):
                raise self.lab.failure(f"{what}: {self.name} reached {address}, which must stay unreachable")
            time.sleep(0.5)

    def devices(self, prefix: str) -> list:
        names = []
        for line in self.exec("ip", "-o", "link", "show").stdout.splitlines():
            fields = line.split(": ")
            if len(fields) > 1 and fields[1].split("@")[0].strip().startswith(prefix):
                names.append(fields[1].split("@")[0].strip())
        return names

    def route_device(self, address: str) -> str:
        found = re.search(r"\bdev (\S+)", self.exec("ip", "route", "get", address).stdout)
        return found.group(1) if found else ""


class Lab:
    def __init__(self, daemon_program: str, node_program: str):
        self.daemon_program = os.path.abspath(daemon_program)
        self.node_program = os.path.abspath(node_program)
        self.prefix = f"mp{os.getpid() % 100000}"
        self.folder = tempfile.mkdtemp(prefix="anixops-mesh-paths-e2e-")
        self.machines = {}
        self.processes = []
        self.veths = 0
        self.daemon = None

    def machine(self, name: str) -> Machine:
        machine = Machine(self, name)
        self.machines[name] = machine
        return machine

    def link(self, first: Machine, second: Machine, base: str) -> tuple:
        """A veth pair between two machines on `base`.0/24: the first is .1, the second .2. Returns their addresses."""
        self.veths += 1
        outer, inner = f"{self.prefix}v{self.veths}a", f"{self.prefix}v{self.veths}b"
        run("ip", "link", "add", outer, "type", "veth", "peer", "name", inner, check=True)
        run("ip", "link", "set", outer, "netns", first.ns, check=True)
        run("ip", "link", "set", inner, "netns", second.ns, check=True)
        for machine, device, host in ((first, outer, 1), (second, inner, 2)):
            machine.links += 1
            name = f"e{machine.links}"
            machine.exec("ip", "link", "set", device, "name", name, check=True)
            machine.exec("ip", "addr", "add", f"{base}.{host}/24", "dev", name, check=True)
            machine.exec("ip", "link", "set", name, "up", check=True)
        return f"{base}.1", f"{base}.2"

    def node(self, machine: Machine, name: str, peers: list, relay: bool = True) -> Process:
        """A headless member: `anixops-mesh run` on a TUN device with the member's address."""
        path = os.path.join(self.folder, f"{name}.json")
        with open(path, "w") as handle:
            json.dump(config(name, peers, relay), handle, indent=2)
        os.chmod(path, 0o600)
        return machine.private_mount(
            f"node-{name}",
            'mount --bind "$1" /run && shift && exec "$@"',
            [self.node_program, "run", "--config", path, "--interface", "anixmesh0"],
        )

    def start_daemon(self, machine: Machine) -> "Daemon":
        # The mesh's names are split off the machine's DNS by systemd-resolved, which is the host's and knows nothing of this
        # namespace; without it the page says the names cannot be split off and nothing is installed (not a fault), and
        # the engine still answers its resolver address, which is what this test asks.
        script = 'if [ -d /run/systemd ]; then mount -t tmpfs tmpfs /run/systemd; fi; shift; exec "$@"'
        self.daemon = Daemon(self, machine, script)
        self.daemon.start()
        return self.daemon

    def failure(self, message: str) -> Failure:
        parts = [message]
        for process in self.processes:
            parts.append(process.logs())
        if self.daemon is not None:
            parts.append(f"--- the daemon's last mesh_status answer\n{self.daemon.last_status}")
            parts.append(f"--- the daemon's app.log\n{tail(os.path.join(self.daemon.data, 'logs', 'app.log'), 120)}")
        for machine in self.machines.values():
            parts.append(
                f"--- {machine.name}: addresses\n{machine.exec('ip', '-br', 'addr').stdout}"
                f"--- {machine.name}: routes\n{machine.exec('ip', 'route').stdout}"
            )
        if "a" in self.machines:
            parts.append(f"--- a: nft\n{self.machines['a'].exec('nft', 'list', 'ruleset').stdout}")
        return Failure("\n".join(parts))

    def close(self) -> None:
        for process in reversed(self.processes):
            process.stop(signal.SIGKILL)
        for machine in self.machines.values():
            run("ip", "netns", "del", machine.ns)
        shutil.rmtree(self.folder, ignore_errors=True)


def config(name: str, peers: list, relay: bool) -> dict:
    """A full node of the legacy test network: it listens, relays or not, and reports its name as its host name."""
    return {
        "config_version": 1,
        "network": {"name": NETWORK, "secret": SECRET, "kind": "legacy"},
        "node": {
            "address": f"{ADDRESS[name]}/24",
            "role": "full",
            "hostname": name,
            "relay": relay,
            "listen": [
                {"transport": "tcp", "port": LISTEN_PORT},
                {"transport": "udp", "port": LISTEN_PORT},
            ],
        },
        "peers": [{"server": peer, "port": LISTEN_PORT, "transport": "tcp"} for peer in peers],
        "dns": {"enabled": True},
    }


class Daemon:
    """`anixops-netd` in a machine of the lab, spoken to as the user's window speaks to it."""

    def __init__(self, lab: Lab, machine: Machine, script: str):
        self.lab = lab
        self.machine = machine
        self.script = script
        self.data = os.path.join(lab.folder, f"data-{machine.name}")
        self.endpoint = os.path.join(lab.folder, f"{machine.name}.sock")
        self.process = None
        self.last_status = "(none asked yet)"

    def start(self) -> None:
        self.process = self.machine.private_mount(
            "daemon",
            self.script,
            [self.lab.daemon_program, "--dir", self.data, "--socket", self.endpoint],
        )
        poll(
            lambda: os.path.exists(self.endpoint) or not self.process.alive(),
            lambda: self.lab.failure("the daemon did not start listening"),
            60,
            0.2,
        )
        if not self.process.alive():
            raise self.lab.failure("the daemon exited at the start")

    def ask(self, command: str, args: dict, refused_ok: bool = False):
        def send(channel: socket.socket, message: dict) -> None:
            payload = json.dumps(message).encode()
            channel.sendall(struct.pack(">I", len(payload)) + payload)

        def receive(channel: socket.socket) -> dict:
            def exactly(count: int) -> bytes:
                data = b""
                while len(data) < count:
                    more = channel.recv(count - len(data))
                    if not more:
                        raise self.lab.failure(f"the daemon closed the channel while {command} waited for its answer")
                    data += more
                return data

            (length,) = struct.unpack(">I", exactly(4))
            return json.loads(exactly(length))

        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as channel:
            channel.settimeout(120)
            channel.connect(self.endpoint)
            send(channel, {"type": "hello", "protocol": 1, "role": "window", "version": "0.0.0"})
            if receive(channel).get("type") != "hello":
                raise self.lab.failure("the daemon did not introduce itself")
            send(channel, {"type": "request", "id": 1, "command": command, "args": args})
            while True:
                message = receive(channel)
                if message.get("type") == "response" and message.get("id") == 1:
                    if "error" in message and not refused_ok:
                        raise self.lab.failure(f"the daemon refused {command}: {message['error']}")
                    return message.get("ok") if "error" not in message else message["error"]

    def status(self) -> dict:
        answer = self.ask("mesh_status_with_capabilities", {})
        self.last_status = json.dumps(answer)
        return answer.get("status") or {}


# -- what is asked of the node in the lab ---------------------------------------------------------------------------


def hops(output: str) -> list:
    """The traceroute program's lines as (address or None, round trip in ms or None), one per hop."""
    found = []
    for line in output.splitlines():
        match = re.match(r"^\s*(\d+)\s+(.*)$", line)
        if not match:
            continue
        address = re.search(r"\b(\d{1,3}(?:\.\d{1,3}){3})\b", match.group(2))
        trip = re.search(r"(\d+(?:\.\d+)?)\s*ms", match.group(2))
        found.append((address.group(1) if address else None, float(trip.group(1)) if trip else None))
    return found


def trace(lab: Lab, a: Machine, method: str, target: str, expected: list, mode: str) -> None:
    """One kind of probe to `target`: the members on the way answer in order, the last one is the target, and each
    answer carries a measured round trip. The path takes a moment to be known to the engine, so a probe that gets no
    answer is repeated a few times; what ever shows up has to be right."""
    flags = {"icmp": ["-I"], "udp": [], "tcp": ["-T", "-p", str(SERVICE_PORT)]}[method]
    seen = []
    for _ in range(4):
        done = a.exec(
            "traceroute", "-n", "-q", "1", "-N", "1", "-w", "5", "-m", str(len(expected) + 2), *flags, target, timeout=120
        )
        found = hops(done.stdout)
        seen.append(done.stdout.strip())
        if [address for address, _ in found] == expected:
            for address, trip in found:
                if trip is None or trip <= 0:
                    raise lab.failure(f"[{mode}] {method} probe: the answer of {address} has no measured round trip:\n{done.stdout}")
            print(f"[{mode}] {method} probe to {target}: {' -> '.join(expected)}")
            return
        for address, _ in found:
            if address is not None and address not in expected:
                raise lab.failure(
                    f"[{mode}] {method} probe: {address} answered, which is not on the path {expected}:\n{done.stdout}"
                )
        time.sleep(2)
    raise lab.failure(
        f"[{mode}] {method} probe to {target}: expected the members {expected} in order, got:\n" + "\n----\n".join(seen)
    )


def member_checks(lab: Lab, a: Machine, daemon: Daemon, mode: str) -> None:
    """Ping, a TCP connection and the internal domain name of the member c, from the machine with the daemon."""
    target = ADDRESS["c"]
    a.reach(target, REACH, f"[{mode}] ping")
    done = a.exec("python3", "-I", "-c", TCP_CLIENT, target, str(SERVICE_PORT), timeout=30)
    if done.stdout.strip() != "mesh-member":
        raise lab.failure(f"[{mode}] a TCP connection to {target}:{SERVICE_PORT} was not carried: {done.stdout!r} {done.stderr!r}")
    print(f"[{mode}] ping and a TCP connection to {target}")
    name = f"c.{SUFFIX}"

    def answered():
        found = a.exec("python3", "-I", "-c", DNS_CLIENT, name, RESOLVER, timeout=30)
        return found.stdout.split() if found.returncode == 0 else None

    answer = poll(answered, lambda: lab.failure(f"[{mode}] the engine does not answer {name} on {RESOLVER}"), 45)
    if answer[0] != "0" or target not in answer[1:]:
        raise lab.failure(f"[{mode}] {name} is answered {answer}, not with {target}")
    print(f"[{mode}] {name} -> {target}")


def probes(lab: Lab, a: Machine, daemon: Daemon, mode: str) -> None:
    on_the_way = [ADDRESS["b"], ADDRESS["d"], ADDRESS["c"]]
    member_checks(lab, a, daemon, mode)
    for method in ("icmp", "udp", "tcp"):
        trace(lab, a, method, ADDRESS["c"], on_the_way, mode)
    # The nearer member is a path of one hop: b answers as the target, and nothing else does.
    trace(lab, a, "icmp", ADDRESS["b"], [ADDRESS["b"]], mode)


def chain(lab: Lab) -> None:
    a, b, d, c = (lab.machine(name) for name in "abdc")
    _, b_for_a = lab.link(a, b, LINKS[0])
    b_for_d, d_for_b = lab.link(b, d, LINKS[1])
    d_for_c, _ = lab.link(d, c, LINKS[2])
    lab.node(b, "b", [])
    lab.node(d, "d", [b_for_d])
    lab.node(c, "c", [d_for_c])
    c.background("service", ["python3", "-I", "-c", TCP_SERVER, str(SERVICE_PORT)])
    daemon = lab.start_daemon(a)
    mesh = config("a", [b_for_a], relay=False)
    daemon.ask("save_mesh_network", {"config": mesh})

    # The mesh alone: the daemon's device with the subnet routed to it.
    poll(lambda: a.devices("anxmesh"), lambda: lab.failure("no mesh device came up"), 60)
    device = a.devices("anxmesh")[0]
    # The device exists before the engine has joined the network and installed the subnet's route, so the route is awaited.
    poll(
        lambda: a.route_device(ADDRESS["c"]) == device,
        lambda: lab.failure(f"{ADDRESS['c']} is not routed to {device}: {a.route_device(ADDRESS['c'])}"),
        60,
    )
    probes(lab, a, daemon, "mesh only")

    # The TUN proxy mode: the proxy connected with direct egress carries the joined network on its own device. Turning it
    # on needs a default route (the engine binds its sockets to the interface that carries it, and refuses with
    # "no default route" without one); the lab's host a has only its link to b, so b stands as its gateway.
    a.exec("ip", "route", "add", "default", "via", b_for_a, check=True)
    daemon.ask("set_direct_egress", {"enabled": True})
    daemon.ask("connect", {})
    daemon.ask("set_tun_mode", {"enabled": True})
    poll(lambda: a.devices(TUN_PREFIX), lambda: lab.failure("no TUN device came up"), 60)
    poll(
        lambda: a.route_device(ADDRESS["c"]).startswith(TUN_PREFIX),
        lambda: lab.failure(f"the mesh's range is not routed into the TUN device: {a.route_device(ADDRESS['c'])}"),
        60,
    )
    failure = (daemon.status().get("network") or {}).get("failure") or {}
    if failure.get("code") == "paused_local_proxy":
        raise lab.failure("the page says the mesh is paused by the proxy")
    probes(lab, a, daemon, "TUN proxy")
    daemon.ask("set_tun_mode", {"enabled": False})
    daemon.ask("disconnect", {})
    daemon.ask("remove_mesh_network", {"network": NETWORK})


def relay_switch(lab: Lab) -> None:
    p, r, q = (lab.machine(name) for name in "prq")
    _, r_for_p = lab.link(p, r, LINKS[0])
    r_for_q, _ = lab.link(r, q, LINKS[1])
    lab.node(p, "p", [r_for_p], relay=False)
    lab.node(q, "q", [r_for_q], relay=False)
    daemon = lab.start_daemon(r)
    daemon.ask("save_mesh_network", {"config": config("r", [], relay=False)})

    def members_known():
        text = json.dumps(daemon.status())
        return ADDRESS["p"] in text and ADDRESS["q"] in text

    poll(members_known, lambda: lab.failure("the daemon's network does not list both members"), REACH)

    def switch(enabled: bool) -> None:
        answer = daemon.ask(
            "runtime_control", {"request": {"cmd": "mesh_set_relay", "network": NETWORK, "enabled": enabled}}
        )
        if isinstance(answer, dict) and answer.get("ok") is False:
            raise lab.failure(f"mesh_set_relay {enabled} was refused: {answer}")

    # Off (the desktop default): both members are there and cannot reach each other through r.
    p.silent(ADDRESS["q"], SILENCE, "relaying off")
    q.silent(ADDRESS["p"], 5, "relaying off")
    print("relaying off: p and q, members of the daemon's network, do not reach each other")
    switch(True)
    p.reach(ADDRESS["q"], REACH, "relaying on")
    q.reach(ADDRESS["p"], REACH, "relaying on")
    print("relaying on: p and q reach each other through the daemon")
    switch(False)

    def cut():
        # A few misses in a row: a packet already on its way may still arrive.
        return all(not p.ping(ADDRESS["q"]) for _ in range(4))

    poll(cut, lambda: lab.failure("p still reaches q after relaying was switched off"), REACH, 1)
    p.silent(ADDRESS["q"], SILENCE, "relaying off again")
    print("relaying off again: p and q do not reach each other")


def main() -> None:
    if len(sys.argv) != 3:
        print("usage: linux-mesh-paths-e2e.py <anixops-netd> <anixops-mesh>")
        sys.exit(2)
    if os.geteuid() != 0:
        print("::error::run as root: network namespaces, TUN devices and nftables")
        sys.exit(1)
    for program in ("ip", "nft", "traceroute", "unshare"):
        if shutil.which(program) is None:
            print(f"::error::{program} is not installed")
            sys.exit(1)
    if not os.path.exists("/dev/net/tun"):
        print("::error::/dev/net/tun is not there")
        sys.exit(1)
    for scenario in (chain, relay_switch):
        lab = Lab(sys.argv[1], sys.argv[2])
        try:
            scenario(lab)
        except Failure as failure:
            print(f"::error::{scenario.__name__}\n{failure}")
            sys.exit(1)
        finally:
            lab.close()
    print("the members on the way are shown in order in both modes, and the relay switch carries and stops traffic")


if __name__ == "__main__":
    main()

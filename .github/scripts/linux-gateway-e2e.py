#!/usr/bin/env python3
"""Gateway mode (网关模式) through the real Linux daemon, with a device in a network namespace as its client.

Usage (as root: the daemon makes a TUN device, writes sysctl settings and an nftables table): linux-gateway-e2e.py <anixops-netd>

The namespace `anxgwdev` is the device on the local network: a veth pair (`gwlan0` on the host, 192.168.77.1/24, `gwdev0` in the
namespace, 192.168.77.2/24) with the host as its default gateway. The daemon connects in TUN mode, and the test checks:

- before the gateway is on the status says available, the device gets no answer from the tunnel's DNS (198.18.0.2), and
  nothing of the gateway is on the machine (no table, forwarding off on `gwlan0`);
- on: forwarding is on for `gwlan0` and the TUN device only (the global `ip_forward` is as it was), strict reverse path
  filtering is loose, the table `ip anixops_net_gateway` has the private-source rule and no address translation, the restore
  file names what was changed, and the device's DNS question to 198.18.0.2 is answered by the engine: its packets reach the
  engine through the TUN device (a forwarded packet the engine's stack refused would stay unanswered);
- a packet from a public source address on the local network's interface is dropped by the filter (its counter counts);
- off: every setting is as it was, the table and the restore file are gone;
- on and then disconnecting turns it off by itself;
- a forward chain that drops (the distribution's firewall) makes the status say `may_block` with a command to copy, and the
  program changes nothing of it;
- a daemon killed while the gateway is on leaves the restore file, and the next one puts everything back;
- the filter is a kill switch: traffic from the device to a second namespace reached through the host (a Docker-like
  interface with forwarding on, not the TUN device) is dropped and counted, and after the daemon (the owner of the TUN
  device) is killed with the gateway on, nothing from the device is forwarded out of any other interface;
- positive control: before the gateway is on (forwarding switched on by hand for the device's interface, no filter) the
  second namespace IS reachable from the device, so that the drops asserted later are the filter's doing;
- LAN to LAN: a packet the device sends to another address on its own local network, through the host (hairpin), is
  dropped and counted by the same kill switch, and (where a third namespace on the LAN can be made) never arrives;
- the TUN device has its inbound guard (`inet anixops_net_tun`, dropping what arrives on `anxtun*` unless it answers this
  machine; the DNS answers through the forward chain prove forwarded answers still pass), it is removed on disconnect, and a
  killed daemon's leftover is removed by the next start;
- the TUN device deleted while the daemon is alive: the device's traffic to another interface is dropped, and within
  seconds the gateway ends by itself and forwarding, the table and the restore file are put back.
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

NS = "anxgwdev"
HOST_IF, DEV_IF = "gwlan0", "gwdev0"
HOST_IP, DEV_IP = "192.168.77.1", "192.168.77.2"
# A second namespace behind the host (what Docker, a VPN or the uplink are for the gateway): not the TUN device.
NS2 = "anxgwoth"
OTH_HOST_IF, OTH_IF = "gwoth0", "gwoth1"
OTH_HOST_IP, OTH_IP = "10.99.0.1", "10.99.0.2"
OTH_PORT = 9099
# A third namespace on the device's own local network (a macvlan on the device's veth): the target of a hairpin.
NS3 = "anxgwlan2"
LAN2_IF, LAN2_IP = "gwdev0m", "192.168.77.3"
SPOOF_IP = "8.8.4.4"
TABLE = "anixops_net_gateway"
# The inbound guard of the proxy's TUN device (the joined networks reach it through the device), docs/architecture/mesh-client.md.
TUN_GUARD = "anixops_net_tun"
PROC = "/proc/sys/net/ipv4"


class Failure(Exception):
    pass


# Commands the user was told to run for the host's own firewall (`iptables -I FORWARD ...`), undone with `-D`.
firewall_rules: list = []


def undo_firewall() -> None:
    while firewall_rules:
        hint = firewall_rules.pop()
        sh("sh", "-c", hint.replace("iptables -I FORWARD", "iptables -D FORWARD"))


def allow_other_path() -> None:
    """Where the host's own firewall drops forwarded packets (a runner with Docker), lets the device's packets towards the
    second namespace through it, so that only the gateway's filter can be what stops them."""
    if shutil.which("iptables") is None:
        return
    rule = f"iptables -I FORWARD -i {HOST_IF} -o {OTH_HOST_IF} -j ACCEPT"
    if sh("sh", "-c", rule).returncode == 0:
        firewall_rules.append(rule)


def sh(*command: str, check: bool = False, timeout: int = 30) -> subprocess.CompletedProcess:
    done = subprocess.run(command, capture_output=True, text=True, timeout=timeout)
    if check and done.returncode != 0:
        raise Failure(f"{' '.join(command)}: {done.stderr.strip()}")
    return done


def read(path: str) -> str:
    with open(path) as handle:
        return handle.read().strip()


def tail(path: str, lines: int = 60) -> str:
    try:
        with open(path, errors="replace") as handle:
            return "".join(handle.readlines()[-lines:])
    except OSError as error:
        return f"(could not be read: {error})"


class Daemon:
    def __init__(self, program: str, folder: str):
        self.program = program
        self.data = os.path.join(folder, "data")
        self.endpoint = os.path.join(folder, "core.sock")
        self.process = None

    def start(self) -> None:
        if os.path.exists(self.endpoint):
            os.unlink(self.endpoint)
        # The test's veth is not a physical device, which the daemon otherwise requires of the local network.
        env = dict(os.environ, ANIXOPS_GATEWAY_EXTRA_LANS=HOST_IF)
        self.process = subprocess.Popen([self.program, "--dir", self.data, "--socket", self.endpoint], env=env)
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
        return Failure(f"{message}\n--- the daemon's app.log (last lines):\n{log}")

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
                        raise self.failure(f"the daemon closed the channel while {command} waited")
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
                        if refused_ok:
                            return {"error": message["error"]}
                        raise self.failure(f"the daemon refused {command}: {message['error']}")
                    return message.get("ok")

    def gateway(self) -> dict:
        return self.ask("gateway_status", {})


def poll(done, failure, timeout: float = 60.0):
    deadline = time.monotonic() + timeout
    while True:
        value = done()
        if value:
            return value
        if time.monotonic() > deadline:
            raise failure()
        time.sleep(0.25)


def tun_devices() -> list:
    names = []
    for line in sh("ip", "-o", "link", "show").stdout.splitlines():
        fields = line.split(": ")
        if len(fields) > 1 and fields[1].split("@")[0].startswith("anxtun"):
            names.append(fields[1].split("@")[0])
    return names


def table_present() -> bool:
    return sh("nft", "list", "table", "ip", TABLE).returncode == 0


def tun_guard_present() -> bool:
    return sh("nft", "list", "table", "inet", TUN_GUARD).returncode == 0


def dns_answered(source: str = "", wait: float = 3.0) -> bool:
    """A DNS question from the namespace to the tunnel's DNS address; whether anything answered it."""
    program = (
        "import socket,struct,sys\n"
        "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
        "s.settimeout(float(sys.argv[2]))\n"
        "if sys.argv[1]: s.bind((sys.argv[1],0))\n"
        "q=struct.pack('>HHHHHH',0x4e43,0x0100,1,0,0,0)+b'\\x07example\\x03com\\x00'+struct.pack('>HH',1,1)\n"
        "s.sendto(q,('198.18.0.2',53))\n"
        "try:\n"
        "  d,_=s.recvfrom(2048); print('answered' if d[:2]==b'\\x4e\\x43' else 'other')\n"
        "except socket.timeout: print('silent')\n"
    )
    done = sh("ip", "netns", "exec", NS, "python3", "-c", program, source, str(wait), timeout=30)
    return done.stdout.strip() == "answered"


def drop_counter(kill_switch: bool = False) -> int:
    """The packets counted by a counting drop rule of the filter.

    By default the rule that drops what the LAN sends into the tunnel (LAN interface(s) in, tunnel out) after the
    private-source accept; with `kill_switch` the rule that drops what the LAN sends anywhere but the tunnel.
    nft prints a single name bare and several in braces."""
    rules = sh("nft", "list", "table", "ip", TABLE).stdout
    negation = "!= " if kill_switch else ""
    found = re.search(
        r'iifname (?:\{[^}]*\}|"[^"]*") oifname ' + negation + r'(?:\{ )?"anxtun\d+"(?: \})? counter packets (\d+) bytes \d+ drop',
        rules,
    )
    if not found:
        raise Failure(f"the filter has no counting {'kill switch' if kill_switch else 'tunnel'} drop rule:\n{rules}")
    return int(found.group(1))


def path_report(tun: str) -> str:
    """What decides whether a forwarded packet reaches the TUN device and comes back: for the failure message."""
    lines = [f"--- the packet path (tun={tun})"]
    for name in ("all", "default", HOST_IF, tun):
        for key in ("forwarding", "rp_filter"):
            try:
                lines.append(f"conf/{name}/{key} = {read(f'{PROC}/conf/{name}/{key}')}")
            except OSError as error:
                lines.append(f"conf/{name}/{key}: {error}")
    lines.append(f"ip_forward = {read(f'{PROC}/ip_forward')}")
    for command in (
        ("ip", "-s", "-o", "link", "show"),
        ("ip", "-o", "addr", "show"),
        ("ip", "route", "show", "table", "all"),
        ("ip", "netns", "exec", NS, "ip", "route", "get", "198.18.0.2", "from", DEV_IP, "iif", DEV_IF),
        ("ip", "route", "get", "198.18.0.2", "from", DEV_IP, "iif", HOST_IF),
        ("nft", "list", "ruleset"),
    ):
        done = sh(*command)
        lines.append(f"$ {' '.join(command)}\n{(done.stdout + done.stderr).strip()}")
    return "\n".join(lines)


def reaches_other(wait: float = 3.0) -> bool:
    """A UDP datagram from the device to the second namespace (through the host, not the TUN device); whether it arrived."""
    listener = subprocess.Popen(
        ["ip", "netns", "exec", NS2, "python3", "-c",
         "import socket,sys\n"
         "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
         f"s.bind(('{OTH_IP}',{OTH_PORT}))\n"
         "s.settimeout(float(sys.argv[1]))\n"
         "print('ready',flush=True)\n"
         "try:\n"
         "  s.recvfrom(64); print('got')\n"
         "except socket.timeout: print('none')\n",
         str(wait)],
        stdout=subprocess.PIPE, text=True)
    try:
        if listener.stdout.readline().strip() != "ready":
            raise Failure("the listener in the second namespace did not start")
        sh("ip", "netns", "exec", NS, "python3", "-c",
           "import socket\n"
           "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
           f"s.bind(('{DEV_IP}',0))\n"
           f"for _ in range(3): s.sendto(b'x',('{OTH_IP}',{OTH_PORT}))\n", timeout=10)
        return listener.stdout.readline().strip() == "got"
    finally:
        listener.kill()
        listener.wait()


def lan_neighbour_made() -> bool:
    """Makes a third namespace on the device's local network (the target of a hairpin); whether it could be made."""
    sh("ip", "netns", "add", NS3)
    made = sh("ip", "netns", "exec", NS, "ip", "link", "add", "link", DEV_IF, "name", LAN2_IF, "type", "macvlan", "mode", "private")
    if made.returncode != 0:
        print(f"[gateway] no macvlan here ({made.stderr.strip()}): the hairpin is checked by the filter's counter only")
        return False
    for command in (
        ("ip", "link", "set", LAN2_IF, "netns", NS3),
    ):
        if sh("ip", "netns", "exec", NS, *command).returncode != 0:
            return False
    for command in (
        ("ip", "addr", "add", f"{LAN2_IP}/24", "dev", LAN2_IF),
        ("ip", "link", "set", LAN2_IF, "up"),
        ("ip", "link", "set", "lo", "up"),
    ):
        if sh("ip", "netns", "exec", NS3, *command).returncode != 0:
            return False
    # The device reaches that address through the host (the hairpin), not directly on the link.
    return sh("ip", "netns", "exec", NS, "ip", "route", "add", f"{LAN2_IP}/32", "via", HOST_IP, "dev", DEV_IF).returncode == 0


def reaches_neighbour(wait: float = 3.0) -> bool:
    """A UDP datagram from the device to the third namespace on its own local network, through the host; whether it arrived."""
    listener = subprocess.Popen(
        ["ip", "netns", "exec", NS3, "python3", "-c",
         "import socket,sys\n"
         "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
         f"s.bind(('{LAN2_IP}',{OTH_PORT}))\n"
         "s.settimeout(float(sys.argv[1]))\n"
         "print('ready',flush=True)\n"
         "try:\n"
         "  s.recvfrom(64); print('got')\n"
         "except socket.timeout: print('none')\n",
         str(wait)],
        stdout=subprocess.PIPE, text=True)
    try:
        if listener.stdout.readline().strip() != "ready":
            raise Failure("the listener in the third namespace did not start")
        sh("ip", "netns", "exec", NS, "python3", "-c",
           "import socket\n"
           "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
           f"s.bind(('{DEV_IP}',0))\n"
           f"for _ in range(3): s.sendto(b'x',('{LAN2_IP}',{OTH_PORT}))\n", timeout=10)
        return listener.stdout.readline().strip() == "got"
    finally:
        listener.kill()
        listener.wait()


def hairpin_firewall() -> None:
    """Where the host's own firewall drops forwarded packets, lets the hairpin through it (as allow_other_path does)."""
    if shutil.which("iptables") is None:
        return
    rule = f"iptables -I FORWARD -i {HOST_IF} -o {HOST_IF} -j ACCEPT"
    if sh("sh", "-c", rule).returncode == 0:
        firewall_rules.append(rule)


def run(daemon: Daemon) -> None:
    if os.geteuid() != 0:
        raise Failure("run as root")
    for program in ("ip", "nft", "python3"):
        if sh("which", program).returncode != 0:
            raise Failure(f"{program} is not installed")
    if not os.path.exists("/dev/net/tun"):
        raise Failure("/dev/net/tun is not there")
    if tun_devices() or table_present():
        raise Failure("a TUN device or the gateway's table is there before the test")

    global_forward = read(f"{PROC}/ip_forward")

    # The device on the local network.
    sh("ip", "netns", "add", NS, check=True)
    sh("ip", "link", "add", HOST_IF, "type", "veth", "peer", "name", DEV_IF, check=True)
    sh("ip", "link", "set", DEV_IF, "netns", NS, check=True)
    sh("ip", "addr", "add", f"{HOST_IP}/24", "dev", HOST_IF, check=True)
    sh("ip", "link", "set", HOST_IF, "up", check=True)
    for command in (
        ("ip", "addr", "add", f"{DEV_IP}/24", "dev", DEV_IF),
        ("ip", "addr", "add", f"{SPOOF_IP}/32", "dev", DEV_IF),
        ("ip", "link", "set", DEV_IF, "up"),
        ("ip", "link", "set", "lo", "up"),
        ("ip", "route", "add", "default", "via", HOST_IP),
    ):
        sh("ip", "netns", "exec", NS, *command, check=True)
    # The second namespace behind the host, on an interface that forwards (as Docker's or a VPN's would).
    sh("ip", "netns", "add", NS2, check=True)
    sh("ip", "link", "add", OTH_HOST_IF, "type", "veth", "peer", "name", OTH_IF, check=True)
    sh("ip", "link", "set", OTH_IF, "netns", NS2, check=True)
    sh("ip", "addr", "add", f"{OTH_HOST_IP}/24", "dev", OTH_HOST_IF, check=True)
    sh("ip", "link", "set", OTH_HOST_IF, "up", check=True)
    for command in (
        ("ip", "addr", "add", f"{OTH_IP}/24", "dev", OTH_IF),
        ("ip", "link", "set", OTH_IF, "up"),
        ("ip", "link", "set", "lo", "up"),
        ("ip", "route", "add", "default", "via", OTH_HOST_IP),
    ):
        sh("ip", "netns", "exec", NS2, *command, check=True)
    with open(f"{PROC}/conf/{OTH_HOST_IF}/forwarding", "w") as handle:
        handle.write("1")
    neighbour = lan_neighbour_made()
    fwd_path = f"{PROC}/conf/{HOST_IF}/forwarding"
    rp_path = f"{PROC}/conf/{HOST_IF}/rp_filter"
    # A strict filter, as many distributions have it, to see it made loose and put back.
    with open(rp_path, "w") as handle:
        handle.write("1")
    # A new interface takes its forwarding from the global switch, which a runner may have on (containers, other jobs).
    # The device starts as a plain local interface: forwarding off for it alone, the global switch untouched.
    with open(fwd_path, "w") as handle:
        handle.write("0")
    forward_before, rp_before = read(fwd_path), read(rp_path)
    if forward_before != "0":
        raise Failure(f"forwarding is on for {HOST_IF} before the test: {forward_before}")

    daemon.start()
    daemon.ask("set_direct_egress", {"enabled": True})
    daemon.ask("connect", {})
    daemon.ask("set_tun_mode", {"enabled": True})
    poll(lambda: tun_devices(), lambda: daemon.failure("no TUN device came up"))
    tun = tun_devices()[0]
    if not tun_guard_present():
        raise Failure("the TUN device came up without its inbound guard")
    rules = sh("nft", "list", "table", "inet", TUN_GUARD).stdout
    if 'iifname "anxtun*" counter packets' not in rules or "anxmesh" in rules:
        raise Failure(f"the TUN guard does not drop what arrives on the device:\n{rules}")
    print("[gateway] the TUN device has the inbound guard")
    poll(lambda: daemon.gateway().get("available"), lambda: daemon.failure(f"the gateway is not available: {daemon.gateway()}"))
    status = daemon.gateway()
    if status["on"] or status["reason"] is not None or status["dns"] != "198.18.0.2":
        raise Failure(f"unexpected status before: {status}")
    if DEV_IP[:-2] not in "".join(status["lanAddresses"]) and HOST_IP not in status["lanAddresses"]:
        raise Failure(f"the local address is not offered: {status['lanAddresses']}")
    if dns_answered(wait=2):
        raise Failure("the device got an answer before the gateway was on")
    if table_present() or read(fwd_path) != "0":
        raise Failure("something of the gateway is there before it is on")
    print("[gateway] off: available, nothing forwarded, nothing changed")

    # Positive control: with forwarding switched on by hand for the device's interface and no filter (the gateway is
    # off), the second namespace (and the third, on the device's own network) IS reachable from the device. The drops
    # asserted below are then the filter's doing, not a network that never worked.
    allow_other_path()
    with open(fwd_path, "w") as handle:
        handle.write("1")
    try:
        if not reaches_other():
            raise Failure("positive control: the second namespace is not reachable from the device even without the gateway")
        if neighbour:
            hairpin_firewall()
            if not reaches_neighbour():
                raise Failure("positive control: the third namespace on the device's network is not reachable through the host without the gateway")
    finally:
        with open(fwd_path, "w") as handle:
            handle.write(forward_before)
        undo_firewall()
    if read(fwd_path) != "0" or table_present():
        raise Failure("the positive control left something behind")
    print("[gateway] without the gateway the other namespaces are reachable from the device (the drops below are the filter's)")

    # On.
    status = daemon.ask("set_gateway", {"enabled": True})
    if not status["on"] or status["forwarding"] != "on":
        raise Failure(f"the gateway did not come on: {status}")
    if read(fwd_path) != "1" or read(f"{PROC}/conf/{tun}/forwarding") != "1":
        raise Failure("per-interface forwarding is not on for the local interface and the TUN device")
    if read(rp_path) != "2":
        raise Failure(f"reverse path filtering was not made loose: {read(rp_path)}")
    if read(f"{PROC}/ip_forward") != global_forward:
        raise Failure("the global ip_forward was changed")
    rules = sh("nft", "list", "table", "ip", TABLE).stdout
    for needle in ("192.168.0.0/16", "172.16.0.0/12", "10.0.0.0/8", HOST_IF, tun):
        if needle not in rules:
            raise Failure(f"the filter lacks {needle}:\n{rules}")
    if re.search(r"masquerade|snat|dnat", rules):
        raise Failure(f"the filter translates addresses:\n{rules}")
    restore = json.load(open(os.path.join(daemon.data, "gateway-restore.json")))
    if not any(change["target"].endswith(f"{HOST_IF}/forwarding") and change["before"] == "0" for change in restore["changes"]):
        raise Failure(f"the restore file does not say what was changed: {restore}")
    # The machine's own firewall: a runner with Docker has a forward policy of drop, which no rule of another table can
    # override (an accept in one base chain does not end the hook), so the first forwarded packet is dropped there. That is
    # what a real gateway on such a host meets, and the program only reports it with a command to copy (checked below).
    # The test does what the user is told to do: it must see the report and then run the command it names.
    status = daemon.gateway()
    if status["firewall"] == "may_block":
        hint = status["firewallHint"] or ""
        # The hint covers every interface the gateway serves (the device's gwlan0 here, not only the runner's uplink), both ways.
        for needle in (f"-i {HOST_IF} -o {tun}", f"-i {tun} -o {HOST_IF}"):
            if needle not in hint:
                raise Failure(f"the firewall hint does not allow {needle!r}: {hint!r}")
        print(f"[gateway] the host's firewall drops forwarded packets; running the reported command: {hint}")
        done = subprocess.run(["sh", "-c", hint], capture_output=True, text=True, timeout=30)
        if done.returncode != 0:
            raise Failure(f"the reported firewall command failed: {done.stderr.strip()}")
        firewall_rules.append(hint)
    if not dns_answered(wait=8):
        raise daemon.failure(
            "the tunnel's DNS did not answer the device: its packets did not reach the engine through the TUN device\n"
            + path_report(tun)
        )
    print("[gateway] on: per-interface forwarding, loose rp_filter, private-source table, the engine answers the device's DNS")

    # A public source address on the local network's interface is dropped by the filter.
    before = drop_counter()
    if dns_answered(source=SPOOF_IP, wait=2):
        raise Failure("a DNS question from a public source address was answered")
    if drop_counter() <= before:
        raise Failure("a packet from a public source address was not dropped by the filter")
    print("[gateway] a public source address is dropped and not answered")

    # Kill switch: what the device sends to anything but the TUN device (here a second namespace behind an interface that
    # forwards, as Docker's would) is dropped by the filter, not routed.
    allow_other_path()
    before = drop_counter(kill_switch=True)
    if reaches_other():
        raise Failure("traffic from the device reached the second namespace through the host: it was forwarded to another interface")
    if drop_counter(kill_switch=True) <= before:
        raise Failure("the filter's kill switch did not count the device's packets to another interface")
    print("[gateway] traffic from the device to another interface is dropped")

    # LAN to LAN: the device's packet for another address on its own network goes in and out of the same local
    # interface (a hairpin); only the TUN device is a way out, so it is dropped and counted by the same kill switch.
    hairpin_firewall()
    before = drop_counter(kill_switch=True)
    if neighbour:
        if reaches_neighbour():
            raise Failure("a packet from the device reached another device on the local network through the host (hairpin)")
    else:
        sh("ip", "netns", "exec", NS, "python3", "-c",
           "import socket\n"
           "s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)\n"
           f"for _ in range(3): s.sendto(b'x',('{LAN2_IP}',{OTH_PORT}))\n", timeout=10)
    if drop_counter(kill_switch=True) <= before:
        raise Failure("the filter did not count the device's hairpin packets (LAN to LAN)")
    print("[gateway] LAN to LAN through the host is dropped")

    undo_firewall()

    # Off.
    status = daemon.ask("set_gateway", {"enabled": False})
    if status["on"] or read(fwd_path) != forward_before or read(rp_path) != rp_before:
        raise Failure("turning it off did not put the settings back")
    if table_present() or os.path.exists(os.path.join(daemon.data, "gateway-restore.json")):
        raise Failure("the table or the restore file is left after turning it off")
    if read(f"{PROC}/ip_forward") != global_forward:
        raise Failure("the global ip_forward changed")
    print("[gateway] off: every setting is back, table and restore file are gone")

    # On, then the connection ends.
    daemon.ask("set_gateway", {"enabled": True})
    daemon.ask("disconnect", {})
    poll(lambda: not table_present() and read(fwd_path) == forward_before,
         lambda: daemon.failure("disconnecting did not turn the gateway off"), timeout=20)
    print("[gateway] a disconnect turns it off")
    poll(lambda: not tun_guard_present(), lambda: daemon.failure("the TUN guard is left after the disconnect"), timeout=20)
    refused = daemon.ask("set_gateway", {"enabled": True}, refused_ok=True)
    if "error.gateway_not_connected" not in str(refused):
        raise Failure(f"turning it on while disconnected was not refused with its code: {refused}")

    # A forward chain of the distribution that drops: reported with a command, never changed.
    daemon.ask("connect", {})
    poll(lambda: tun_devices(), lambda: daemon.failure("no TUN device came up again"))
    poll(lambda: daemon.gateway().get("available"), lambda: daemon.failure("not available again"))
    daemon.ask("set_gateway", {"enabled": True})
    sh("nft", "add", "table", "ip", "gwtestfw", check=True)
    sh("nft", "add", "chain", "ip", "gwtestfw", "user_forward", "{ type filter hook forward priority 0 ; policy drop ; }", check=True)
    try:
        status = poll(lambda: (lambda s: s if s["firewall"] == "may_block" else None)(daemon.gateway()),
                      lambda: daemon.failure(f"a dropping forward chain was not reported: {daemon.gateway()}"), timeout=15)
        hint = status["firewallHint"] or ""
        if HOST_IF not in hint or tun not in hint:
            raise Failure(f"the hint does not name the interface and the TUN device: {hint}")
        if "gwtestfw" not in sh("nft", "list", "ruleset").stdout:
            raise Failure("the user's table was changed")
    finally:
        sh("nft", "delete", "table", "ip", "gwtestfw")
    print("[gateway] a dropping forward chain is reported with a command to copy and left alone")

    # A daemon that dies while the gateway is on.
    daemon.stop(signal.SIGKILL)
    if not os.path.exists(os.path.join(daemon.data, "gateway-restore.json")) or read(fwd_path) != "1":
        raise Failure("the kill left no restore file or the settings were already back")
    # The TUN device went with the daemon (or is removed here if it stayed), and the gateway was not undone: only the
    # filter stands between the device and the machine's other interfaces, and it must not let anything out of them.
    for _ in range(20):
        if not tun_devices():
            break
        time.sleep(0.25)
    for device in tun_devices():
        sh("ip", "link", "del", device, check=True)
    if read(fwd_path) != "1" or not table_present():
        raise Failure("the gateway's settings or table were undone before the check of the kill switch")
    allow_other_path()
    before = drop_counter(kill_switch=True)
    if reaches_other():
        raise Failure("with the TUN device gone, traffic from the device was forwarded out of another interface")
    if drop_counter(kill_switch=True) <= before:
        raise Failure("with the TUN device gone, the filter did not drop the device's packets to another interface")
    print("[gateway] with the TUN device gone nothing from the device leaves through another interface")
    if not tun_guard_present():
        raise Failure("the kill took the TUN guard away; only the next start removes it")
    daemon.start()
    poll(lambda: read(fwd_path) == forward_before and read(rp_path) == rp_before and not table_present() and not tun_guard_present(),
         lambda: daemon.failure("the next daemon did not put the settings back and remove the TUN guard"), timeout=20)
    if os.path.exists(os.path.join(daemon.data, "gateway-restore.json")):
        raise Failure("the restore file is left after recovery")
    print("[gateway] a killed daemon is recovered by the next one")

    # The TUN device deleted while the daemon is alive: the filter holds at once, and the gateway ends by itself.
    daemon.ask("set_direct_egress", {"enabled": True})
    daemon.ask("connect", {})
    daemon.ask("set_tun_mode", {"enabled": True})
    poll(lambda: tun_devices(), lambda: daemon.failure("no TUN device came up for the deletion check"))
    poll(lambda: daemon.gateway().get("available"), lambda: daemon.failure("not available for the deletion check"))
    daemon.ask("set_gateway", {"enabled": True})
    if not table_present() or read(fwd_path) != "1":
        raise Failure("the gateway did not come on for the deletion check")
    allow_other_path()
    before = drop_counter(kill_switch=True)
    for device in tun_devices():
        sh("ip", "link", "del", device, check=True)
    delivered = reaches_other()
    # The daemon notices within a couple of seconds and takes the filter away with the gateway, so the counter is read
    # only while the table is still there; the datagram must not have arrived either way.
    if delivered:
        raise Failure("with the TUN device deleted under a running daemon, traffic from the device was forwarded out of another interface")
    if table_present() and drop_counter(kill_switch=True) <= before:
        raise Failure("with the TUN device deleted, the filter did not count the device's packets to another interface")
    poll(lambda: not daemon.gateway()["on"] and read(fwd_path) == forward_before and read(rp_path) == rp_before and not table_present(),
         lambda: daemon.failure(f"the gateway did not end and put everything back after the TUN device was deleted: {daemon.gateway()}"), timeout=15)
    if os.path.exists(os.path.join(daemon.data, "gateway-restore.json")):
        raise Failure("the restore file is left after the TUN device was deleted")
    undo_firewall()
    print("[gateway] a TUN device deleted under a running daemon: dropped, then the gateway ends and everything is back")


def main() -> int:
    if len(sys.argv) != 2:
        print("usage: linux-gateway-e2e.py <anixops-netd>")
        return 64
    folder = tempfile.mkdtemp(prefix="anx-gateway-")
    daemon = Daemon(os.path.abspath(sys.argv[1]), folder)
    try:
        run(daemon)
        print("gateway e2e ok")
        return 0
    except Failure as failure:
        print(f"FAILED: {failure}")
        return 1
    finally:
        undo_firewall()
        try:
            daemon.stop()
        except Exception:  # noqa: BLE001
            pass
        sh("ip", "link", "del", HOST_IF)
        sh("ip", "link", "del", OTH_HOST_IF)
        sh("ip", "netns", "del", NS)
        sh("ip", "netns", "del", NS2)
        sh("ip", "netns", "del", NS3)
        sh("nft", "delete", "table", "ip", "gwtestfw")
        sh("nft", "delete", "table", "ip", TABLE)
        sh("nft", "delete", "table", "inet", TUN_GUARD)
        for device in tun_devices():
            sh("ip", "link", "del", device)


if __name__ == "__main__":
    sys.exit(main())

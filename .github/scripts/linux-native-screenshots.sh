#!/usr/bin/env bash
# Draws the native Linux window into PNG files, one per page, language and theme, and checks what came out.
# Run inside a display and a session bus:
#
#   xvfb-run -a --server-args="-screen 0 2400x1900x24" dbus-run-session -- \
#     linux-native-screenshots.sh <anixops-net> <output directory> [<anixops-netd>]
#
# The mesh page is drawn in demo mode (`--demo-mesh`): the CI core has the mesh closed, so the demo snapshot stands in
# for its status, but the shared `view.mesh_*` questions are the daemon's, so that picture needs the daemon
# (the third argument). Without it the mesh pictures are left out.
#
# The window draws itself with its own renderer (`--screenshot`), so the files show what GTK lays out, not
# what a screen grabber happens to catch.
set -euo pipefail

binary=$1
out=$2
daemon=${3:-}
mkdir -p "${out}"

# No GPU on the runner: the Cairo renderer draws the same on every machine.
export GSK_RENDERER=cairo
export GTK_A11Y=none

# The height of the window of the mesh page with its demo members (the others are 720): tall enough for every group
# to its last row and the page margin below it (the content ends at 932px, with about 36px margin: 968px, 24px spare).
MESH_HEIGHT=1000
# With the monitor group under the members (its heading, and its row when unfolded, and the gap above it) the content
# is about 80px longer than the members' alone: 1100px keeps the group's last corners and the margin below on the picture.
MESH_MONITORS_HEIGHT=1100
# The subnets segment: the same page above the table, and the demo's few subnets (folded) under its names of columns,
# so the content ends well above the members' (about 900px).
MESH_SUBNETS_HEIGHT=1000
# Leave room for the fallback notice and all four two-line custom paths in both themes.
MESH_PATHS_HEIGHT=1400
# The details at the side of a member that is a gateway: the page is as wide as the pane needs to stand beside the
# table (the breakpoint is 900sp), and as tall as the pane's sections are (the heading and title 96px, then about six
# sections of a heading and two to four rows each: 1100px with the margin).
MESH_DETAIL_WIDTH=1600
MESH_DETAIL_HEIGHT=1280
# The segment of this device: the page above it (about 330px), then the identity (3 rows), the region (1 to 3 rows),
# the roles (2 switch rows), the advertised subnets (2 or 3 rows) and how it runs (4 rows), each with its heading and
# 24px between them: about 1300px with the margin. The pictures of the requested region are the same page.
MESH_OWN_HEIGHT=1500
# 添加网络 is as high as its groups (about 800px with its header and its footer), taller than the usual window leaves
# it room for; the window is 900px so that nothing of it is cut off.
MESH_ADD_HEIGHT=900
# The activity page is five sections (the session, the capture, the saved sessions, the traffic statistics and the log) of
# about 1300px with the margin: a window of the usual height cuts it at the bottom, where the status bar is.
ACTIVITY_HEIGHT=1500
# The connected activity page: the path latency section now has a row for each hop (about 300px more than the sentence
# it shows while not connected) and stands under the statistics. Whether the daemon has counted any traffic by then is a
# matter of timing, and with it the statistics grow by the hour chart and the hosts (about 190px): the window is tall
# enough for both, so that the log never ends under the status bar. The display of this script is 1900 high.
ACTIVITY_LATENCY_HEIGHT=1800
# The rules page with its demo rules: the header, the tabs, the table of seven rules, and the nine busiest rules under it.
RULES_HEIGHT=1100
export ACTIVITY_HEIGHT ACTIVITY_LATENCY_HEIGHT RULES_HEIGHT MESH_HEIGHT MESH_MONITORS_HEIGHT MESH_SUBNETS_HEIGHT MESH_PATHS_HEIGHT MESH_DETAIL_WIDTH MESH_DETAIL_HEIGHT MESH_OWN_HEIGHT MESH_ADD_HEIGHT
pages=(overview proxies rules extensions activity requests)
# Settings is a window of its own with six tabs, not a page: a picture of each tab, as its window (640 wide).
settings_tabs=(general network appearance notifications privacy advanced)
languages=(zh zh-Hant en)
themes=(light dark)

shoot() {
  local file=$1
  shift
  local status=0
  timeout 60 "${binary}" --screenshot "${file}" "$@" || status=$?
  if [[ "${status}" -ne 0 ]]; then
    # 124 is the time limit, 134 an abort, 139 a crash: which of them says where to look.
    echo "::error::no screenshot for: $* (exit status ${status}, picture $([[ -s "${file}" ]] && echo made || echo missing))"
    exit 1
  fi
  [[ -s "${file}" ]] || { echo "::error::${file} is missing or empty"; exit 1; }
}

for language in "${languages[@]}"; do
  for theme in "${themes[@]}"; do
    for page in "${pages[@]}"; do
      extra=()
      [[ "${page}" == activity ]] && extra=(--size "1080x${ACTIVITY_HEIGHT}")
      shoot "${out}/${page}-${language}-${theme}.png" --language "${language}" --theme "${theme}" --page "${page}" ${extra[@]+"${extra[@]}"}
    done
  done
done

# The mesh page in demo mode, against a daemon of its own: the pictures' names are `mesh-members-<theme>` and, for the
# loading state, `mesh-members-loading-<theme>`.
if [[ -n "${daemon}" ]]; then
  core=$(mktemp -d)
  "${daemon}" --dir "${core}/data" --socket "${core}/run/core.sock" &
  core_pid=$!
  trap 'kill "${core_pid}" 2>/dev/null || true; rm -rf "${core}"' EXIT
  for _ in $(seq 1 50); do
    [[ -S "${core}/run/core.sock" ]] && break
    sleep 0.2
  done
  [[ -S "${core}/run/core.sock" ]] || { echo "::error::the daemon did not come up"; exit 1; }
  # The settings window against the daemon, so that its switches are on offer and say what the daemon holds.
  for language in "${languages[@]}"; do
    for theme in "${themes[@]}"; do
      for tab in "${settings_tabs[@]}"; do
        shoot "${out}/settings-${tab}-${language}-${theme}.png" --language "${language}" --theme "${theme}" --page settings --settings-tab "${tab}" --socket "${core}/run/core.sock"
      done
    done
  done
  for theme in "${themes[@]}"; do
    # Taller than the usual window: the demo's five members, under the header card, the notice and the toolbar, are
    # more than 720 px, and a group that runs on past the picture's bottom has no bottom to measure.
    shoot "${out}/mesh-members-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --size "1080x${MESH_HEIGHT}" --socket "${core}/run/core.sock"
  done
  # The group 「监测节点」 (one monitor instance among the members), folded as it opens and unfolded: `mesh-monitors-<theme>`
  # and `mesh-monitors-open-<theme>`. The window is a little taller than the members' picture.
  for theme in "${themes[@]}"; do
    shoot "${out}/mesh-monitors-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant monitors --size "1080x${MESH_MONITORS_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-monitors-open-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant monitors-open --size "1080x${MESH_MONITORS_HEIGHT}" --socket "${core}/run/core.sock"
  done
  # The segments of the subnets and the paths, and the details of a member at the side (a gateway: it has VMs and
  # advertised subnets). The wider window keeps the pane beside the table instead of over it.
  for theme in "${themes[@]}"; do
    shoot "${out}/mesh-subnets-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-view subnets --size "1080x${MESH_SUBNETS_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-paths-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant paths --mesh-view paths --size "1080x${MESH_PATHS_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-detail-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-select ams-gw --size "${MESH_DETAIL_WIDTH}x${MESH_DETAIL_HEIGHT}" --socket "${core}/run/core.sock"
  done
  # The segment of this device, with the region as it is, as a request that waits and as one that was refused, and the
  # forms the page opens (settings, adding or editing a network, editing a custom path, and removing a network).
  for theme in "${themes[@]}"; do
    shoot "${out}/mesh-own-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-view own --size "1080x${MESH_OWN_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-own-rejected-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant rejected --mesh-view own --size "1080x${MESH_OWN_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-own-pending-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant pending --mesh-view own --size "1080x${MESH_OWN_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-settings-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-dialog settings --socket "${core}/run/core.sock"
    shoot "${out}/mesh-add-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-dialog add --size "1080x${MESH_ADD_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-edit-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant edit --mesh-dialog edit --size "1080x${MESH_ADD_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-path-edit-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant paths --mesh-view paths --mesh-dialog path-edit --socket "${core}/run/core.sock"
    # The bidirectional paths (one in effect, one that fell back: 双向不可用), the setting 「作为双向途经点」 with its two
    # grants on the page of this device (scrolled to the setting, so that the page keeps the standard height), the same with
    # no grant (variant `bidirectional-empty`), and the form that adds a grant (demo variant `bidirectional`).
    shoot "${out}/mesh-bidirectional-paths-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant bidirectional --mesh-view paths --size "1080x${MESH_PATHS_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-bidirectional-own-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant bidirectional --mesh-view own --mesh-scroll mesh-own-waypoint-part --size "1080x${MESH_OWN_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-bidirectional-empty-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant bidirectional-empty --mesh-view own --mesh-scroll mesh-own-waypoint-part --size "1080x${MESH_OWN_HEIGHT}" --socket "${core}/run/core.sock"
    shoot "${out}/mesh-grant-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant bidirectional --mesh-view own --mesh-dialog grant --socket "${core}/run/core.sock"
    shoot "${out}/mesh-remove-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-dialog remove --socket "${core}/run/core.sock"
  done
  # 受管接入 in the states of the shared samples: not enrolled (the form), enrolled with the native protocol switch off,
  # pending, on, and failed (`mesh-managed-<state>-<theme>`).
  for theme in "${themes[@]}"; do
    for state in join off pending active failed; do
      shoot "${out}/mesh-managed-${state}-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant "managed-${state}" --mesh-dialog managed --size "1080x${MESH_ADD_HEIGHT}" --socket "${core}/run/core.sock"
    done
  done
  # 英文标准模式不显示端口，窄窗显示端口错误和保存按钮。
  shoot "${out}/mesh-edit-hidden-en-light.png" --language en --theme light --page mesh --demo-mesh --mesh-variant edit-hidden --mesh-dialog edit --size "1080x${MESH_ADD_HEIGHT}" --socket "${core}/run/core.sock"
  shoot "${out}/narrow-mesh-edit-error-zh-dark.png" --language zh --theme dark --page mesh --demo-mesh --mesh-variant edit-error --mesh-dialog edit --size 420x720 --socket "${core}/run/core.sock"
  # The same page while the network is being joined and has no members yet: skeleton rows in place of the table.
  for theme in "${themes[@]}"; do
    shoot "${out}/mesh-members-loading-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant joining --socket "${core}/run/core.sock"
    shoot "${out}/mesh-acquiring-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant acquiring --socket "${core}/run/core.sock"
    shoot "${out}/mesh-offline-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant offline --socket "${core}/run/core.sock"
  done
  # What only a connected daemon shows: `activity-latency-<language>-<theme>` (the path latency section with its hops)
  # and `connections-decision-<language>-<theme>` (the open connections, the first one's route decision opened).
  # Last, because it connects the daemon.
  scripts=$(cd "$(dirname "$0")" && pwd)
  PYTHONDONTWRITEBYTECODE=1 python3 "${scripts}/linux_native_connected_shots.py" "${binary}" "${core}/run/core.sock" \
    "${scripts}/../../crates/client-strings/catalogue.json" "${out}" "1080x${ACTIVITY_LATENCY_HEIGHT}"
fi

# The rules page with made-up rules, hits and rule sets (`--demo-rules`: the CI core has no engine running): each tab, in
# both themes. The names are `rules-demo-<tab>-<theme>`.
for theme in "${themes[@]}"; do
  shoot "${out}/rules-demo-mine-${theme}.png" --language zh --theme "${theme}" --page rules --demo-rules --size "1080x${RULES_HEIGHT}"
  for tab in sets data dns; do
    shoot "${out}/rules-demo-${tab}-${theme}.png" --language zh --theme "${theme}" --page rules --demo-rules --rules-tab "${tab}"
  done
done
shoot "${out}/rules-demo-mine-en-light.png" --language en --theme light --page rules --demo-rules --size "1080x${RULES_HEIGHT}"

# A narrow window shows one column: the page, with a way back to the sidebar.
shoot "${out}/narrow-rules-en-light.png" --language en --theme light --page rules --size 420x720
# Twice the pixels for the same layout.
GDK_SCALE=2 shoot "${out}/scale2-overview-en-light.png" --language en --theme light --page overview

python3 - "${out}" <<'PY'
import hashlib
import json
import os
import struct
import sys
from pathlib import Path

out = Path(sys.argv[1])


def size(path: Path) -> tuple[int, int]:
    data = path.read_bytes()
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        sys.exit(f"{path.name} is not a PNG")
    return struct.unpack(">II", data[16:24])


files = sorted(out.glob("*.png"))
# Six pages in three languages and two themes, the narrow and the doubled picture, and the demo mesh page in two themes,
# each as the table and as the loading state, and the segments of the subnets and the paths and the pane of a
# member's details, the segment of this device (as it is, with a request that waits and with one that was refused) and
# the five forms over the page, and the page while no engine runs, and the bidirectional paths, the waypoint setting and
# the empty list of grants and the form of a grant, and the states of 受管接入 (each in two themes).
mesh = [
    f"mesh-{kind}-{theme}.png"
    for kind in (
        "members", "members-loading", "monitors", "monitors-open", "subnets", "paths", "detail",
        "own", "own-rejected", "own-pending", "settings", "add", "edit", "path-edit", "remove", "acquiring", "offline",
        "bidirectional-paths", "bidirectional-own", "bidirectional-empty", "grant",
        "managed-join", "managed-off", "managed-pending", "managed-active", "managed-failed",
    )
    for theme in ("light", "dark")
    if (out / f"mesh-{kind}-{theme}.png").exists()
]
if mesh:
    mesh.extend(["mesh-edit-hidden-en-light.png", "narrow-mesh-edit-error-zh-dark.png"])
    for name in mesh:
        if not (out / name).is_file():
            sys.exit(f"missing {name}")
settings = [path for path in files if path.name.startswith("settings-")]
# The pictures of the connected daemon (linux_native_connected_shots.py): there with the daemon's other pictures.
connected = [
    f"{kind}-{shown}.png"
    for kind in ("activity-latency", "connections-decision")
    for shown in ("zh-light", "en-dark")
    if mesh
]
for name in connected:
    if not (out / name).is_file():
        sys.exit(f"missing {name}")
# The rules page in demo mode: four tabs in two themes, and the table in English.
expected = 6 * 3 * 2 + 2 + 9 + len(mesh) + len(settings) + len(connected)
if len(files) != expected or len(mesh) not in (0, 54) or len(settings) not in (0, 6 * 3 * 2):
    sys.exit(f"expected {expected} screenshots, found {len(files)}")
if mesh:
    required = [
        ("192.0.2.0/24", "待确认", "由 ams-gw 通告 · 本机 → fra-border → 192.0.2.0/24"),
        ("lon-host", "仅保证第一跳", "本机 → fra-border → lon-host · fra-border 不支持按此路径转发"),
        ("198.51.100.0/24", "已回落", "由 ams-gw 通告 · 本机 → fra-border → lon-host → 198.51.100.0/24 · 跳数超出上限"),
        ("203.0.113.0/24", "生效", "由 ams-gw 通告 · 本机 → lon-host → 203.0.113.0/24"),
    ]
    for theme in ("light", "dark"):
        layout = out / f"mesh-paths-{theme}.layout.json"
        nodes = json.loads(layout.read_text(encoding="utf-8"))["nodes"]
        visible = {node["name"]: node for node in nodes if node["role"] == "text" and "visibleFrame" not in node}
        for index, labels in enumerate(required, 1):
            name = f"mesh-custom-p-{index}"
            for part, label in zip(("target", "state", "secondary"), labels):
                shown = visible.get(f"{name}-{part}", {}).get("label", "")
                if part == "state":
                    shown = shown.removeprefix("● ")
                if shown != label:
                    sys.exit(f"{layout.name}: missing or clipped {name}-{part}: {label}")
            target, state, secondary = (visible[f"{name}-{part}"] for part in ("target", "state", "secondary"))
            if secondary["baselinePx"] <= max(target["baselinePx"], state["baselinePx"]):
                sys.exit(f"{layout.name}: {name} secondary text is not below the target and state")
digests = {}
sizes = {}
for path in files:
    sizes[path.name] = size(path)
    # Every page, language and theme draws something of its own: two equal files mean an option was not
    # applied (or nothing was drawn at all).
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    if digest in digests:
        sys.exit(f"{path.name} is the same picture as {digests[digest]}")
    digests[digest] = path.name
    print(f"{path.name}: {sizes[path.name][0]}x{sizes[path.name][1]}, {path.stat().st_size} bytes")

# The window is asked for 1080x720 (420x720 when narrow). What it gets differs by a few pixels with the
# window's own frame, so the pictures are checked against each other and against a small margin.
MARGIN = 24
# What each demo picture is asked to be (width, height): the members', the subnets', the paths' and the details'.
asked = {
    "activity-latency-": (1080, int(os.environ["ACTIVITY_LATENCY_HEIGHT"])),
    "activity-": (1080, int(os.environ["ACTIVITY_HEIGHT"])),
    "mesh-members-": (1080, int(os.environ["MESH_HEIGHT"])),
    "mesh-monitors-": (1080, int(os.environ["MESH_MONITORS_HEIGHT"])),
    "mesh-subnets-": (1080, int(os.environ["MESH_SUBNETS_HEIGHT"])),
    "mesh-paths-": (1080, int(os.environ["MESH_PATHS_HEIGHT"])),
    "mesh-own-": (1080, int(os.environ["MESH_OWN_HEIGHT"])),
    "mesh-bidirectional-paths-": (1080, int(os.environ["MESH_PATHS_HEIGHT"])),
    "mesh-bidirectional-own-": (1080, int(os.environ["MESH_OWN_HEIGHT"])),
    "mesh-bidirectional-empty-": (1080, int(os.environ["MESH_OWN_HEIGHT"])),
    "mesh-add-": (1080, int(os.environ["MESH_ADD_HEIGHT"])),
    "mesh-managed-": (1080, int(os.environ["MESH_ADD_HEIGHT"])),
    "mesh-edit-": (1080, int(os.environ["MESH_ADD_HEIGHT"])),
    "mesh-detail-": (int(os.environ["MESH_DETAIL_WIDTH"]), int(os.environ["MESH_DETAIL_HEIGHT"])),
    "rules-demo-mine-": (1080, int(os.environ["RULES_HEIGHT"])),
}
tall = {
    name: size
    for name, size in sizes.items()
    if name.startswith(tuple(asked)) and "-loading-" not in name
}
usual = {size for name, size in sizes.items() if not name.startswith(("narrow-", "scale2-", "settings-")) and name not in tall}
if len(usual) != 1:
    sys.exit(f"the pages were drawn at different sizes: {sorted(usual)}")
width, height = usual.pop()
if not (1080 - MARGIN <= width <= 1080 and 720 - MARGIN <= height <= 720):
    sys.exit(f"the pages are {width}x{height}, expected about 1080x720")
# The demo pictures are as wide and as tall as asked for (the same margin): nothing of the page is cut at the bottom.
for name, (got_width, got) in tall.items():
    want_width, want = next(size for prefix, size in asked.items() if name.startswith(prefix))
    if not (want_width - MARGIN <= got_width <= want_width) or not (want - MARGIN <= got <= want):
        sys.exit(f"{name} is {got_width}x{got}, expected about {want_width}x{want}")
# The settings window is 640 wide, and as high as the tab it shows.
for path in settings:
    if not (640 - MARGIN <= sizes[path.name][0] <= 640 + 2 * MARGIN):
        sys.exit(f"{path.name} is {sizes[path.name][0]} wide, expected about 640")
narrow = sizes["narrow-rules-en-light.png"]
if not (420 - MARGIN <= narrow[0] <= 420 and narrow[1] == height):
    sys.exit(f"the narrow window is {narrow[0]}x{narrow[1]}, expected about 420 wide and {height} high")
if mesh and sizes["narrow-mesh-edit-error-zh-dark.png"] != narrow:
    sys.exit("the narrow mesh editor does not fit the narrow window")
doubled = sizes["scale2-overview-en-light.png"]
if doubled != (2 * width, 2 * height):
    sys.exit(f"at twice the scale the picture is {doubled[0]}x{doubled[1]}, expected {2 * width}x{2 * height}")
# The macOS-like style is reviewed on the overview and the proxies page, in both themes (the proxies page with its
# nodes is drawn against the daemon by linux-native-a11y.py as core-proxies-zh-<theme>).
for page in ("overview", "proxies"):
    for theme in ("light", "dark"):
        name = f"{page}-zh-{theme}.png"
        if name not in sizes:
            sys.exit(f"{name} is missing: the style is reviewed on the overview and the proxies page in both themes")
print(f"{len(files)} screenshots, all different")
PY

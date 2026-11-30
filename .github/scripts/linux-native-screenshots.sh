#!/usr/bin/env bash
# Draws the native Linux window into PNG files, one per page, language and theme, and checks what came out.
# Run inside a display and a session bus:
#
#   xvfb-run -a --server-args="-screen 0 2400x1600x24" dbus-run-session -- \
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
export MESH_HEIGHT
pages=(overview proxies rules extensions activity settings)
languages=(zh zh-Hant en)
themes=(light dark)

shoot() {
  local file=$1
  shift
  if ! timeout 60 "${binary}" --screenshot "${file}" "$@"; then
    echo "::error::no screenshot for: $*"
    exit 1
  fi
  [[ -s "${file}" ]] || { echo "::error::${file} is missing or empty"; exit 1; }
}

for language in "${languages[@]}"; do
  for theme in "${themes[@]}"; do
    for page in "${pages[@]}"; do
      shoot "${out}/${page}-${language}-${theme}.png" --language "${language}" --theme "${theme}" --page "${page}"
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
  for theme in "${themes[@]}"; do
    # Taller than the usual window: the demo's five members, under the header card, the notice and the toolbar, are
    # more than 720 px, and a group that runs on past the picture's bottom has no bottom to measure.
    shoot "${out}/mesh-members-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --size "1080x${MESH_HEIGHT}" --socket "${core}/run/core.sock"
  done
  # The same page while the network is being joined and has no members yet: skeleton rows in place of the table.
  for theme in "${themes[@]}"; do
    shoot "${out}/mesh-members-loading-${theme}.png" --language zh --theme "${theme}" --page mesh --demo-mesh --mesh-variant joining --socket "${core}/run/core.sock"
  done
fi

# A narrow window shows one column: the page, with a way back to the sidebar.
shoot "${out}/narrow-rules-en-light.png" --language en --theme light --page rules --size 420x720
# Twice the pixels for the same layout.
GDK_SCALE=2 shoot "${out}/scale2-overview-en-light.png" --language en --theme light --page overview

python3 - "${out}" <<'PY'
import hashlib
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
# each as the table and as the loading state.
mesh = [
    name
    for name in (
        "mesh-members-light.png",
        "mesh-members-dark.png",
        "mesh-members-loading-light.png",
        "mesh-members-loading-dark.png",
    )
    if (out / name).exists()
]
expected = 6 * 3 * 2 + 2 + len(mesh)
if len(files) != expected or len(mesh) not in (0, 4):
    sys.exit(f"expected {expected} screenshots, found {len(files)}")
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
tall = {name: size for name, size in sizes.items() if name.startswith("mesh-members-") and "-loading-" not in name}
usual = {size for name, size in sizes.items() if not name.startswith(("narrow-", "scale2-")) and name not in tall}
if len(usual) != 1:
    sys.exit(f"the pages were drawn at different sizes: {sorted(usual)}")
width, height = usual.pop()
if not (1080 - MARGIN <= width <= 1080 and 720 - MARGIN <= height <= 720):
    sys.exit(f"the pages are {width}x{height}, expected about 1080x720")
# The demo members' pictures are as wide as the others and as tall as asked for (the same margin).
tall_height = int(os.environ["MESH_HEIGHT"])
for name, (tall_width, got) in tall.items():
    if tall_width != width or not (tall_height - MARGIN <= got <= tall_height):
        sys.exit(f"{name} is {tall_width}x{got}, expected {width} wide and about {tall_height} high")
narrow = sizes["narrow-rules-en-light.png"]
if not (420 - MARGIN <= narrow[0] <= 420 and narrow[1] == height):
    sys.exit(f"the narrow window is {narrow[0]}x{narrow[1]}, expected about 420 wide and {height} high")
doubled = sizes["scale2-overview-en-light.png"]
if doubled != (2 * width, 2 * height):
    sys.exit(f"at twice the scale the picture is {doubled[0]}x{doubled[1]}, expected {2 * width}x{2 * height}")
print(f"{len(files)} screenshots, all different")
PY

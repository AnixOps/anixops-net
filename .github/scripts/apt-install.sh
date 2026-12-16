#!/usr/bin/env bash
# Installs Ubuntu packages on a GitHub-hosted runner, without hanging on a broken mirror.
# apt gets short timeouts and retries; when the runner's default mirrors (azure/archive/security.ubuntu.com)
# cannot be reached, the sources switch to the kernel.org Ubuntu mirror and the install is tried again.
#
# Only Ubuntu's own archives are used: the runner image also ships third-party sources (e.g.
# packages.microsoft.com), which none of our packages come from and which can break `apt-get update` for
# everyone when the vendor changes them (2026-12-16: "repository is no longer signed", HTTP 403, exit 100).
# Those sources are moved out of /etc/apt/sources.list.d before the first update.
#
# Usage: apt-install.sh <package>...
set -euo pipefail

disabled=/etc/apt/sources.list.d.disabled
for file in /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
  [ -f "${file}" ] || continue
  # Disable a file when it names any http(s) repository outside Ubuntu's archives (or the fallback mirror below,
  # which a previous call in the same job may have switched to). Other URI forms are kept: the runner's own
  # ubuntu.sources points at `mirror+file:/etc/apt/apt-mirrors.txt`, a list of Ubuntu mirrors.
  if grep -E '^[[:space:]]*(deb|deb-src|URIs:)[[:space:]]' "${file}" | grep -oE 'https?://[^/[:space:]]+' |
      grep -Eqv '^https?://([a-z0-9-]+\.)*ubuntu\.com$|^https?://mirrors\.edge\.kernel\.org$'; then
    echo "Disabling third-party apt source ${file}"
    sudo mkdir -p "${disabled}"
    sudo mv "${file}" "${disabled}/"
  fi
done

apt_opts=(-o Acquire::Retries=3 -o Acquire::http::Timeout=20 -o Acquire::https::Timeout=20)
fallback=http://mirrors.edge.kernel.org/ubuntu

attempt() {
  timeout 600 sudo apt-get "${apt_opts[@]}" update &&
    timeout 900 sudo apt-get "${apt_opts[@]}" install -y --no-install-recommends "$@"
}

if attempt "$@"; then
  exit 0
fi

echo "::warning::Ubuntu mirrors unreachable, switching to ${fallback}"
for file in /etc/apt/sources.list /etc/apt/sources.list.d/*.list /etc/apt/sources.list.d/*.sources; do
  [ -f "${file}" ] || continue
  sudo sed -i -E "s#https?://([a-z0-9.-]+\.)?(archive|security)\.ubuntu\.com/ubuntu/?#${fallback}#g" "${file}"
done
attempt "$@"

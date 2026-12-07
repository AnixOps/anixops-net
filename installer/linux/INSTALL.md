# AnixOps Net for Linux

The desktop client requires GTK 4.14 and libadwaita 1.5. The core runs as a systemd service.
On Debian-based systems, use the DEB to let the package manager manage the service.

For a manual installation, extract the archive into a directory you control, verify its
checksum against the release, then run these commands from the extracted directory:

```sh
sudo install -m 0755 bin/anixops-netd /usr/bin/anixops-netd
sudo install -Dm0644 lib/systemd/system/anixops-netd.service /etc/systemd/system/anixops-netd.service
sudo install -Dm0644 share/polkit-1/actions/io.anixops.net.gateway.policy /usr/share/polkit-1/actions/io.anixops.net.gateway.policy
sudo systemctl daemon-reload
sudo systemctl enable --now anixops-netd.service
```

The command-line tool `anixops` (`anixops status`, `anixops connect`, `anixops --help`) is in `bin/`. The DEB
puts it in `/usr/bin`; for a manual installation, link it into your PATH:

```sh
sudo ln -sf "$PWD/bin/anixops" /usr/local/bin/anixops
```

Start `bin/anixops-net` as your desktop user. For upgrades of the manual installation,
repeat the file installation and run `sudo systemctl restart anixops-netd.service`.

To remove a manual installation, stop and disable the service, remove the unit and
daemon installed above, reload systemd and delete the extracted directory.
Subscriptions and settings are kept under `/var/lib/anixops-net`.

When upgrading from the former desktop client, its user configuration remains
under `${XDG_CONFIG_HOME:-$HOME/.config}/anixops-net`. The system service uses
its own data directory. Import your subscriptions in the native app.

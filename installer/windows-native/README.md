# AnixOps Net for Windows: installer

`Package.wxs` is the WiX 5 source of the per-machine MSI of the native Windows client
(`docs/architecture/desktop-native.md`). CI builds it in the "Windows native app" job from the published
window (`apps/windows-native`, self-contained) and the core service (`apps/windows-service`), then installs,
upgrades and removes it on the runner (`.github/scripts/native-msi-lifecycle.ps1`).

It installs beside the web client (AnixOps NetworkCore): its own upgrade code, its own folder
(`Program Files\AnixOps\Net`), its own service and its own data folder.

What it does:

- Shows an installer wizard in English (WiX UI extension, `WixToolset.UI.wixext`): welcome, install folder,
  ready, progress, finish; the last page offers to start AnixOps Net (ticked by default, new installations
  only). Started again on an installed machine it offers Repair and Remove. There is no licence page: the
  client asks for consent to `TERMS.md` itself on first run. Silent installs (`/qn`) show nothing.

- Installs the window `AnixOpsNet.exe` with its runtime and a Start menu shortcut. The window runs as the
  signed-in user and never asks for administrator rights.
- Installs `anixops-net-service.exe` as the service `AnixOpsNetCore`: LocalSystem, starts with Windows, and is
  started at the end of the installation.
- Upgrade: the old version is removed first (service stopped and deleted, open windows closed), then the new
  one is installed and its service started. The users' login entries and the client's data stay.
- Removal: the service is stopped and deleted, open windows are closed, the files and the shortcut are
  removed, and the entry that starts the window after login and the HTTPS decryption root are taken out
  of every signed-in user's settings. A user who is not signed in at that moment keeps a login entry that points at nothing; Windows
  ignores it.
- The client's data under `%ProgramData%\AnixOps\Net` (subscriptions, settings, logs) is kept on removal. It
  is closed to ordinary users.

While the service stops it has the open window put the user's proxy settings back; only then are the windows
closed (`apps/windows-service/src/cleanup.rs`).

Machine-wide WinHTTP proxy: the native client never writes it. An earlier (older desktop) client may have left it on a
local address such as `127.0.0.1:7890`, which cuts off every program that reads WinHTTP (Windows Update, games).
The service looks at it when it starts and `anixops-net-service --purge` does on removal: a value the earlier
client recorded is put back as recorded, and a local address that nothing listens on is reset to direct (at service start only after the machine has been
up 5 minutes and two looks a minute apart agree, so a proxy tool that starts late is not mistaken for a leftover;
removal and the user's "restore network settings" act at once). A proxy
elsewhere, or one with a listener, is never touched.

TUN mode: `wintun.dll` (WireGuard's signed build, unchanged, with `wintun-LICENSE.txt`) is installed beside
the service, which loads it by that path. Wintun installs its driver the first time an adapter is made; on
removal `anixops-net-service --purge` has Wintun delete the driver again, which Wintun does only when no
adapter of any program still uses it.

HTTPS decryption: the installer trusts no certificate. When a user asks for it, that user's window adds
the client's root to the user's own certificate store (Windows asks to confirm), and the service notes its
thumbprint in `trusted-roots.txt` in its data folder. On removal `anixops-net-service --purge` takes the
noted roots out of the signed-in users' stores again.

Two gates keep the wizard and the install honest: `.github/scripts/check-msi-ui.ps1` fails a built MSI without
the wizard dialogs (or with the licence page), in CI and in the release; `.github/scripts/msi-install-smoke.ps1`
installs the released MSI silently in the release workflow, checks the service runs and the files and shortcut
are there, then removes it.

The release workflow builds this MSI and a portable ZIP, with checksums and GitHub build attestations.
Both include the licence and third-party notices. The MSI uses the AnixOps Net app icon.
The portable ZIP runs the core in the foreground as described in `PORTABLE-README.txt`.
The MSI ships without Authenticode signing.

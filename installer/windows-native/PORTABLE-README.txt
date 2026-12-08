AnixOps Net for Windows (portable)

Verify the ZIP against the release checksum and extract it to a local folder
that only administrators can modify. The foreground core needs administrator
rights to secure its data folder and to run TUN. Open PowerShell as an
administrator in the extracted folder and run:

    .\anixops-net-service.exe --console --dir "$env:ProgramData\AnixOps\Net-Portable" --pipe '\\.\pipe\AnixOpsNetPortable'

Leave that window open. From a separate PowerShell window in the same folder,
start the desktop app as your signed-in user:

    .\AnixOpsNet.exe --pipe AnixOpsNetPortable

The command-line tool anixops.exe is in the same folder and is not added to PATH; run it from here, for example
`.\anixops.exe status --socket '\\.\pipe\AnixOpsNetPortable'`, or add the folder to your PATH yourself.

If the app shows a notice that the core service version differs from the app, the window reached another core: an installed
service of an older version answers on the default pipe. Start the core above and the app with the same --pipe name, or
install the MSI of this version to update the installed service.

Use the MSI if you need an installed service with persistent startup and system
integration.

Before leaving, disconnect in the app and close it, then stop the core with
Ctrl+C. To remove the portable app, delete the extracted folder. Your
subscriptions and settings stay in %ProgramData%\AnixOps\Net-Portable.

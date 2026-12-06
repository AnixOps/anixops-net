# Checks a built Windows MSI carries the installer wizard. An MSI without dialogs flashes and does nothing
# visible when double-clicked, and started again on an installed machine it gives no Repair or Remove choice.
# The Dialog table must hold the wizard pages and the maintenance pages, the first pages must be in the
# InstallUISequence, the licence page must not be there (the client asks for consent to TERMS.md itself, and
# the licence text of WixUI is a placeholder), and the finish page must offer to start the client.
param(
    [Parameter(Mandatory = $true)][string]$Msi
)

$ErrorActionPreference = "Stop"

function Get-MsiRows([object]$Database, [string]$Query, [int]$Columns) {
    $view = $Database.GetType().InvokeMember("OpenView", "InvokeMethod", $null, $Database, @($Query))
    $view.GetType().InvokeMember("Execute", "InvokeMethod", $null, $view, $null) | Out-Null
    $rows = @()
    while ($true) {
        $record = $view.GetType().InvokeMember("Fetch", "InvokeMethod", $null, $view, $null)
        if ($null -eq $record) { break }
        $row = @()
        for ($i = 1; $i -le $Columns; $i++) {
            $row += $record.GetType().InvokeMember("StringData", "GetProperty", $null, $record, @($i))
        }
        $rows += , $row
    }
    $view.GetType().InvokeMember("Close", "InvokeMethod", $null, $view, $null) | Out-Null
    return , $rows
}

$installer = New-Object -ComObject WindowsInstaller.Installer
$database = $installer.GetType().InvokeMember("OpenDatabase", "InvokeMethod", $null, $installer, @((Resolve-Path $Msi).Path, 0))
try {
    # A missing table makes OpenView throw: that is the MSI without a wizard.
    try {
        $dialogs = @((Get-MsiRows $database "SELECT ``Dialog`` FROM ``Dialog``" 1) | ForEach-Object { $_[0] })
    } catch {
        throw "$Msi has no Dialog table: it has no installer wizard."
    }
    try {
        $sequence = @((Get-MsiRows $database "SELECT ``Action`` FROM ``InstallUISequence``" 1) | ForEach-Object { $_[0] })
    } catch {
        throw "$Msi has no InstallUISequence table: it has no installer wizard."
    }
    foreach ($dialog in @("WelcomeDlg", "InstallDirDlg", "VerifyReadyDlg", "ProgressDlg", "ExitDialog", "MaintenanceWelcomeDlg", "MaintenanceTypeDlg")) {
        if ($dialogs -notcontains $dialog) { throw "$Msi has no $dialog in its Dialog table." }
    }
    foreach ($action in @("WelcomeDlg", "MaintenanceWelcomeDlg")) {
        if ($sequence -notcontains $action) { throw "$Msi does not show $action in its InstallUISequence." }
    }
    if ($dialogs -contains "LicenseAgreementDlg") {
        throw "$Msi has a LicenseAgreementDlg: the licence text of WixUI is a placeholder and must never be shown."
    }
    $exitText = Get-MsiRows $database "SELECT ``Value`` FROM ``Property`` WHERE ``Property`` = 'WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT'" 1
    if ($exitText.Count -ne 1) { throw "$Msi has no WIXUI_EXITDIALOGOPTIONALCHECKBOXTEXT: the finish page does not offer to start the client." }
} finally {
    [System.Runtime.InteropServices.Marshal]::ReleaseComObject($database) | Out-Null
}
Write-Host "$Msi`: installer wizard present ($($dialogs.Count) dialogs, no licence page, finish page offers to start the client)."

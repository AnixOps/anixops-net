# Installs the given MSI silently on this machine, checks the client is there and the service runs, then
# removes it and checks nothing is left. The release builds the MSI and this proves the file that is released
# installs and removes, not only that an administrative image of it can be made. Run elevated, as CI does.
param(
    [Parameter(Mandatory = $true)][string]$Msi
)

$ErrorActionPreference = "Stop"

$serviceName = "AnixOpsNetCore"
$installDir = Join-Path $env:ProgramFiles "AnixOps\Net"
$window = Join-Path $installDir "AnixOpsNet.exe"
$shortcut = Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\AnixOps Net.lnk"
$dataDir = Join-Path $env:ProgramData "AnixOps\Net"
$logDir = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
$msiPath = (Resolve-Path $Msi).Path

function Invoke-Msi {
    param([string[]]$Arguments, [string]$Operation)
    $log = Join-Path $logDir "anixops-net-smoke-$Operation.log"
    Remove-Item -Force $log -ErrorAction SilentlyContinue
    $all = $Arguments + @("/qn", "/norestart", "/l*v", "`"$log`"")
    $process = Start-Process -FilePath "msiexec.exe" -ArgumentList $all -PassThru
    if (-not $process.WaitForExit(300000)) {
        Stop-Process -Id $process.Id -Force -ErrorAction SilentlyContinue
        if (Test-Path $log) { Get-Content $log -Tail 200 }
        throw "The $Operation took more than 300 seconds."
    }
    # 3010 would mean something is only gone after a restart, which is a leftover until then.
    if ($process.ExitCode -ne 0) {
        if (Test-Path $log) { Get-Content $log -Tail 200 }
        throw "The $Operation ended with exit code $($process.ExitCode)."
    }
    Write-Host "${Operation}: ok (log: $log)"
    return $log
}

function Show-LogTail([string]$Log) {
    if ($Log -and (Test-Path $Log)) { Get-Content $Log -Tail 200 }
}

if ($null -ne (Get-Service -Name $serviceName -ErrorAction SilentlyContinue)) { throw "The service is registered before the smoke test." }

$installLog = Invoke-Msi -Arguments @("/i", "`"$msiPath`"") -Operation "install"
try {
    $running = $false
    for ($i = 0; $i -lt 30; $i++) {
        $service = Get-Service -Name $serviceName -ErrorAction SilentlyContinue
        if ($null -ne $service -and $service.Status -eq "Running") { $running = $true; break }
        Start-Sleep -Seconds 1
    }
    if (-not $running) { throw "The service $serviceName is not running 30 seconds after the installation." }
    if (-not (Test-Path $window -PathType Leaf)) { throw "$window is not there." }
    if (-not (Test-Path $shortcut -PathType Leaf)) { throw "The Start menu shortcut $shortcut is not there." }
    Write-Host "installed: service running, $window and the Start menu shortcut in place"
} catch {
    Show-LogTail $installLog
    throw
}

$removeLog = Invoke-Msi -Arguments @("/x", "`"$msiPath`"") -Operation "uninstall"
try {
    if ($null -ne (Get-Service -Name $serviceName -ErrorAction SilentlyContinue)) { throw "The removal left the service $serviceName registered." }
    if (Test-Path $installDir) { throw "The removal left $installDir." }
    if (Test-Path $shortcut) { throw "The removal left the Start menu shortcut." }
} catch {
    Show-LogTail $removeLog
    throw
}
# The client's data is the user's and is kept on removal on purpose; the runner has no use for it.
Remove-Item -Path $dataDir -Recurse -Force -ErrorAction SilentlyContinue
Write-Host "removed: no service, no files, no shortcut"

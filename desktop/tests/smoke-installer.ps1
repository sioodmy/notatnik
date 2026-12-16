param([Parameter(Mandatory)][string]$Installer)

$ErrorActionPreference = 'Stop'
$appDir = Join-Path $env:LOCALAPPDATA 'Programs\Sputnik'
$dataDir = Join-Path $env:LOCALAPPDATA 'Notatnik\data'
$library = Join-Path $dataDir 'library.v1'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'

function Invoke-Setup([string]$Path) {
    $process = Start-Process -FilePath $Path -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -PassThru
    # Wait for the installer itself. Its child sync service stays running.
    if (!$process.WaitForExit(120000) -or $process.ExitCode -ne 0) {
        throw "Setup failed: $Path (exit $($process.ExitCode))"
    }
}

function Wait-ForSync {
    $endpoint = Join-Path $dataDir 'sync-endpoint.v1'
    for ($i = 0; $i -lt 100; $i++) {
        if ((Test-Path $endpoint) -and (Get-Process sputnik-sync -ErrorAction SilentlyContinue)) {
            return
        }
        Start-Sleep -Milliseconds 100
    }
    throw 'The installed sync service did not start'
}

Invoke-Setup (Resolve-Path $Installer).Path
Wait-ForSync
$before = (Get-FileHash $library).Hash
$firstPid = (Get-Process sputnik-sync).Id
$daemon = Join-Path $appDir 'sputnik-sync.exe'
if ((Get-ItemPropertyValue $runKey -Name SputnikSync) -ne ('"' + $daemon + '"')) {
    throw 'Missing per-user sync autostart'
}

# Exercise upgrade while the sync process holds the library open.
Invoke-Setup (Resolve-Path $Installer).Path
Wait-ForSync
if ((Get-Process sputnik-sync).Id -contains $firstPid) {
    throw 'Setup did not stop the old sync process'
}

Invoke-Setup (Join-Path $appDir 'unins000.exe')
if ((Get-Process sputnik-sync -ErrorAction SilentlyContinue) -or
    (Get-ItemProperty $runKey -Name SputnikSync -ErrorAction SilentlyContinue) -or
    (Test-Path $daemon)) {
    throw 'Uninstall left the sync service installed or running'
}
if ((Get-FileHash $library).Hash -ne $before) {
    throw 'Uninstall changed the user library'
}

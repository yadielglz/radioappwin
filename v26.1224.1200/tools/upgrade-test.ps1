# Installs the released v26.1125.1210, uses it, upgrades it with the new MSI and checks that settings
# and library survive. Installs for the whole machine and uses the real data folder, so run it only on
# a throwaway machine such as a CI runner.
param([Parameter(Mandatory)][string]$OldMsi, [Parameter(Mandatory)][string]$NewMsi)
$ErrorActionPreference = 'Stop'
if (-not $env:CI) { throw 'This test changes the installed app and its data. It only runs on a CI machine.' }

$exe  = Join-Path $env:ProgramFiles 'RadioApp\RadioApp.exe'
$data = Join-Path $env:APPDATA 'RadioApp'

function Msi([string]$verb, [string]$msi) {
  $p = Start-Process msiexec.exe -ArgumentList $verb, "`"$(Resolve-Path $msi)`"", '/qn', '/norestart' -Wait -PassThru
  if ($p.ExitCode -notin 0, 3010) { throw "msiexec $verb $msi failed with $($p.ExitCode)" }
}
function RunBriefly([int]$seconds) {
  $p = Start-Process $exe -PassThru
  Start-Sleep $seconds
  $p.Refresh()
  if ($p.HasExited) { throw "The app exited by itself with $($p.ExitCode)" }
  if ($p.MainWindowHandle -eq 0) { throw 'The app shows no window' }
  "  window: $($p.MainWindowTitle)"
  $p.CloseMainWindow() | Out-Null
  if (-not $p.WaitForExit(30000)) { $p.Kill(); $p.WaitForExit() }
  Start-Sleep 3
}
function Version { (Get-Item $exe).VersionInfo.FileVersion }

Msi '/i' $OldMsi
"old version installed: $(Version)"
RunBriefly 15
if (Get-Process RadioApp -ErrorAction SilentlyContinue) { Stop-Process -Name RadioApp -Force; Start-Sleep 2 }

# Give the old version something worth keeping.
# (It writes settings.json only after the first change, so the file may not exist yet.)
'{ "StreamStationName": "Upgrade Test FM", "CloseToTray": false, "AutoConnectStreamOnStartup": false }' | Set-Content "$data\settings.json" -Encoding utf8
if (-not (Test-Path "$data\radioapp.db")) { throw 'The old version did not create a library' }
RunBriefly 10

Msi '/i' $NewMsi
"new version installed: $(Version)"
if ((Version) -notlike '26.1224.1200*') { throw 'The new version is not in place' }
RunBriefly 20
if (Get-Process RadioApp -ErrorAction SilentlyContinue) { throw 'The app or its guard is still running after closing' }

$after = Get-Content "$data\settings.json" -Raw | ConvertFrom-Json
if ($after.StreamStationName -ne 'Upgrade Test FM') { throw "Settings were lost: '$($after.StreamStationName)'" }
if (-not (Test-Path "$data\radioapp.db")) { throw 'The library is gone' }
$bad = Select-String -Path "$data\logs\*.log" -Pattern '\[Fatal\]'
if ($bad) { $bad; throw 'Unhandled errors in the log' }

Msi '/x' $NewMsi
if (Test-Path $exe) { throw 'Uninstall left the app behind' }
if (-not (Test-Path "$data\radioapp.db")) { throw 'Uninstall removed the library' }
'UPGRADE TEST PASSED'

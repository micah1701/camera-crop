#Requires -RunAsAdministrator
<#
  Installs the Camera Crop virtual camera DLL so Windows can load it.

  - Copies target\<build>\camera_crop_vcam.dll to C:\ProgramData\CameraCrop\bin
    (somewhere the Frame Server service account can read).
  - Lets the Frame Server (LOCAL SERVICE) write its log, and normal users write config.json.
  - Registers the COM class under HKEY_LOCAL_MACHINE (regsvr32).

  Stops the Windows Frame Server service first, which closes any camera currently
  in use (e.g. in a meeting). It starts again automatically when an app opens a camera.
  Re-run after every rebuild of the vcam crate.
#>
param([ValidateSet('release', 'debug')][string]$Build = 'release')
$ErrorActionPreference = 'Stop'

$root = Split-Path $PSScriptRoot -Parent
$src = Join-Path $root "target\$Build\camera_crop_vcam.dll"
if (-not (Test-Path $src)) { throw "Not built yet. Run: cargo build --$Build -p vcam" }

$dir = Join-Path $env:ProgramData 'CameraCrop'
$bin = Join-Path $dir 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
# S-1-5-19 = LOCAL SERVICE (Frame Server), S-1-5-32-545 = Users
icacls $dir /grant '*S-1-5-19:(OI)(CI)M' '*S-1-5-32-545:(OI)(CI)M' | Out-Null

foreach ($name in 'FrameServer', 'FrameServerMonitor') {
    $svc = Get-Service $name -ErrorAction SilentlyContinue
    if ($svc -and $svc.Status -eq 'Running') {
        Write-Host "Stopping $name so the DLL can be replaced..."
        Stop-Service $name -Force
    }
}

$dst = Join-Path $bin 'camera_crop_vcam.dll'
Copy-Item $src $dst -Force
$p = Start-Process regsvr32.exe -ArgumentList '/s', "`"$dst`"" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "regsvr32 failed (exit code $($p.ExitCode))" }
Write-Host "Installed and registered $dst"
Write-Host "Now run the Camera Crop app and click 'Start virtual camera'."

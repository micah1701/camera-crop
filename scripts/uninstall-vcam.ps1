#Requires -RunAsAdministrator
# Unregisters the Camera Crop virtual camera and removes the installed DLL.
# Your crop settings (C:\ProgramData\CameraCrop\config.json) and log are kept.
$ErrorActionPreference = 'Stop'
$dst = Join-Path $env:ProgramData 'CameraCrop\bin\camera_crop_vcam.dll'
if (Test-Path $dst) {
    Start-Process regsvr32.exe -ArgumentList '/u', '/s', "`"$dst`"" -Wait | Out-Null
    foreach ($name in 'FrameServer', 'FrameServerMonitor') {
        $svc = Get-Service $name -ErrorAction SilentlyContinue
        if ($svc -and $svc.Status -eq 'Running') { Stop-Service $name -Force }
    }
    Remove-Item $dst -Force
    Write-Host 'Camera Crop virtual camera removed.'
} else {
    Write-Host 'Not installed.'
}

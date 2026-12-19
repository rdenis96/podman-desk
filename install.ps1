# Adds Start menu and Desktop shortcuts for the podman-desk.exe that sits next to this script.
# Nothing is copied: keep the folder where it is. Remove the shortcuts to uninstall.
$exe = Join-Path $PSScriptRoot 'podman-desk.exe'
if (-not (Test-Path $exe)) { Write-Error "podman-desk.exe not found next to install.ps1"; exit 1 }
$shell = New-Object -ComObject WScript.Shell
$targets = @(
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'Podman Desk.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'Podman Desk.lnk')
)
foreach ($t in $targets) {
    $l = $shell.CreateShortcut($t)
    $l.TargetPath = $exe
    $l.WorkingDirectory = $PSScriptRoot
    $l.IconLocation = "$exe,0"
    $l.Save()
    Write-Host "Created $t"
}

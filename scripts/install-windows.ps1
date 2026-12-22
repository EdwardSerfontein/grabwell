# Installs a built Reelstow into %LOCALAPPDATA%\Programs\Reelstow and adds
# Desktop and Start menu shortcuts.
#   powershell -ExecutionPolicy Bypass -File scripts\install-windows.ps1 [-Source <folder>]
param(
    [string]$Source = (Join-Path $PSScriptRoot '..\build\windows\x64\runner\Release')
)
$ErrorActionPreference = 'Stop'

$Source = (Resolve-Path $Source).Path
if (-not (Test-Path (Join-Path $Source 'reelstow.exe'))) {
    throw "reelstow.exe not found in $Source. Build first: flutter build windows --release"
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\Reelstow'
$exe = Join-Path $dest 'reelstow.exe'

$running = Get-Process reelstow -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -eq $exe }
if ($running) {
    throw 'Reelstow is running from the install folder. Close it and run this again.'
}

New-Item -ItemType Directory -Force $dest | Out-Null
Copy-Item (Join-Path $Source '*') $dest -Recurse -Force
Write-Host "Installed to $dest"

$shell = New-Object -ComObject WScript.Shell
$places = @(
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) '')
)
foreach ($dir in $places) {
    $lnk = $shell.CreateShortcut((Join-Path $dir 'Reelstow.lnk'))
    $lnk.TargetPath = $exe
    $lnk.WorkingDirectory = $dest
    $lnk.IconLocation = "$exe,0"
    $lnk.Description = 'Reelstow video and audio downloader'
    $lnk.Save()
    Write-Host "Shortcut: $(Join-Path $dir 'Reelstow.lnk')"
}
# The app used to be called Grabwell: remove its shortcuts and program folder.
# (Its downloads, history and tools move to Reelstow on first start.)
foreach ($dir in $places) {
    $old = Join-Path $dir 'Grabwell.lnk'
    if (Test-Path $old) {
        Remove-Item $old -Force
        Write-Host "Removed old shortcut: $old"
    }
}
$oldDir = Join-Path $env:LOCALAPPDATA 'Programs\Grabwell'
if (Test-Path $oldDir) {
    if (Get-Process grabwell -ErrorAction SilentlyContinue) {
        Write-Host "Grabwell is still open. Close it, then delete $oldDir (or run this again)."
    } else {
        Remove-Item $oldDir -Recurse -Force
        Write-Host "Removed old program folder: $oldDir"
    }
}
Write-Host 'Done. Open Reelstow from the Desktop or the Start menu.'

# Setu Windows Installer
# Installs `setu.exe` into %LOCALAPPDATA%\Setu\bin and adds it to User PATH.
$ErrorActionPreference = "Stop"

Write-Host "Building Setu compiler (release)..." -ForegroundColor Cyan
cargo build --release

$installDir = Join-Path $env:LOCALAPPDATA "Setu\bin"
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
Copy-Item "target\release\setu.exe" (Join-Path $installDir "setu.exe") -Force

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$installDir*") {
    $newPath = if ([string]::IsNullOrWhiteSpace($userPath)) { $installDir } else { "$userPath;$installDir" }
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    Write-Host "Added $installDir to your User PATH (restart your terminal to use 'setu' everywhere)." -ForegroundColor Yellow
}

Write-Host "Installed setu.exe -> $installDir\setu.exe" -ForegroundColor Green
Write-Host "Try: setu new hello_ai" -ForegroundColor Green

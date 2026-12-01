# Construit dist\FastFPS-<version>-windows-x64.zip
# Usage : .\scripts\build-windows.ps1   (depuis PowerShell, pas Git Bash)
param([string]$Version = "")

$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

if (-not $Version) {
    $Version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
}

cargo build --release -p fastfps
if ($LASTEXITCODE -ne 0) { throw "La compilation a echoue" }

$out = "dist\FastFPS"
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null
Copy-Item target\release\fastfps.exe "$out\FastFPS.exe"
Copy-Item packaging\LISEZMOI.txt "$out\LISEZMOI.txt"

$zip = "dist\FastFPS-$Version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip }
Compress-Archive -Path $out -DestinationPath $zip
Write-Host "OK : $zip"

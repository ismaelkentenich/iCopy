$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
& "$root\puente\build.ps1"
cargo build --release --manifest-path "$root\icopia\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$dest = "$env:LOCALAPPDATA\Programs\icopia"
New-Item -ItemType Directory -Force $dest | Out-Null
Get-Process icopia-bandeja, icopia-login, puente-icloud -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like "$dest\*" } | Stop-Process -Force
Start-Sleep -Milliseconds 500
Copy-Item "$root\icopia\target\release\icopia.exe", "$root\icopia\target\release\icopia-bandeja.exe", "$root\icopia\target\release\icopia-login.exe", "$root\puente\dist\puente-icloud.exe" $dest -Force
Set-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "icopia" -Value "`"$dest\icopia-bandeja.exe`""
Start-Process "$dest\icopia-bandeja.exe"
Write-Host "Installed to $dest (starts with Windows)."

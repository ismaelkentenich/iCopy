# Builds the bridge and release binaries and generates dist\iCopy-Setup-<version>.exe (unsigned).
$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
$version = (Select-String -Path "$root\icopia\Cargo.toml" -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
& "$root\puente\build.ps1"
cargo build --release --manifest-path "$root\icopia\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
foreach ($c in "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe") {
    if (-not $iscc -and (Test-Path $c)) { $iscc = $c }
}
if (-not $iscc) { throw "Inno Setup 6 not found (winget install JRSoftware.InnoSetup)" }
& $iscc "/DVersion=$version" "$root\instalador\icopy.iss"
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed" }
Write-Host "Done: dist\iCopy-Setup-$version.exe"

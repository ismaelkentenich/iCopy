$ErrorActionPreference = "Stop"
$root = $PSScriptRoot
& "$root\puente\build.ps1"
cargo build --release --manifest-path "$root\icopia\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$dest = "$env:LOCALAPPDATA\Programs\icopia"
New-Item -ItemType Directory -Force $dest | Out-Null
$destPrefix = [System.IO.Path]::GetFullPath($dest).TrimEnd('\', '/') + [System.IO.Path]::DirectorySeparatorChar
$processNames = @('icopia-bandeja', 'icopia-login', 'puente-icloud')
$installedProcesses = @(
    Get-Process -Name $processNames -ErrorAction SilentlyContinue | Where-Object {
        try {
            $exe = [System.IO.Path]::GetFullPath($_.Path)
            $exe.StartsWith($destPrefix, [System.StringComparison]::OrdinalIgnoreCase)
        } catch {
            $false
        }
    }
)
if ($installedProcesses.Count -gt 0) {
    $installedProcesses | Stop-Process -Force
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        Start-Sleep -Milliseconds 250
        $remaining = @(
            Get-Process -Name $processNames -ErrorAction SilentlyContinue | Where-Object {
                try {
                    $exe = [System.IO.Path]::GetFullPath($_.Path)
                    $exe.StartsWith($destPrefix, [System.StringComparison]::OrdinalIgnoreCase)
                } catch {
                    $false
                }
            }
        )
    } while ($remaining.Count -gt 0 -and [DateTime]::UtcNow -lt $deadline)
    if ($remaining.Count -gt 0) {
        $names = ($remaining | ForEach-Object { "$($_.ProcessName) (PID $($_.Id))" }) -join ', '
        throw "Could not stop installed iCopy processes within 15 seconds: $names. Close iCopy and run the installer again."
    }
}
Copy-Item "$root\icopia\target\release\icopia.exe", "$root\icopia\target\release\icopia-bandeja.exe", "$root\icopia\target\release\icopia-login.exe", "$root\puente\dist\puente-icloud.exe" $dest -Force
Set-ItemProperty -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run" -Name "icopia" -Value "`"$dest\icopia-bandeja.exe`""
Start-Process "$dest\icopia-bandeja.exe"
Write-Host "Installed to $dest (starts with Windows)."

$ErrorActionPreference = "Stop"
$here = $PSScriptRoot
& "$here\.venv\Scripts\python.exe" -m PyInstaller --noconfirm --onefile --name puente-icloud `
    --collect-submodules pyicloud_ipd --collect-submodules foundation --collect-submodules icloudpd `
    --collect-data certifi --collect-data tzdata `
    --distpath "$here\dist" --workpath "$here\build" --specpath "$here\build" `
    "$here\icloud_bridge.py"
if ($LASTEXITCODE -ne 0) { throw "PyInstaller failed" }

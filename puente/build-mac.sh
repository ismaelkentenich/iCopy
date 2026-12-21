#!/bin/bash
# Packages the bridge for macOS (Apple Silicon) with PyInstaller -> puente/dist/puente-icloud,
# signed with hardened runtime (required for notarization) and smoke-tested at the end.
#
# - With ICOPY_MAC_IDENTITY (a "Developer ID Application" keychain identity): PyInstaller also signs
#   internal libraries (Python.framework, .so) with our identity so they share the Team ID and macOS
#   loads them without exceptions.
# - Without it (development): ad-hoc signing and the disable-library-validation entitlement; without
#   it macOS refuses to load Python.framework ("different Team IDs"). Verified on Mac mini 2026-11-08.
#
# Usage: puente/build-mac.sh   (with puente/.venv created: python3 -m venv puente/.venv && pip install -r ...)
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(dirname "$here")"

args=(--noconfirm --onefile --name puente-icloud --target-arch arm64
      --collect-submodules pyicloud_ipd --collect-submodules foundation --collect-submodules icloudpd
      --collect-data certifi --collect-data tzdata
      --distpath "$here/dist" --workpath "$here/build" --specpath "$here/build")
if [ -n "${ICOPY_MAC_IDENTITY:-}" ]; then
    args+=(--codesign-identity "$ICOPY_MAC_IDENTITY")
    entitlements="$root/instalador/macos/puente.entitlements"
    identity="$ICOPY_MAC_IDENTITY"
    timestamp="--timestamp"
else
    entitlements="$root/instalador/macos/puente-desarrollo.entitlements"
    identity="-"
    timestamp="--timestamp=none"
fi

"$here/.venv/bin/python" -m PyInstaller "${args[@]}" "$here/icloud_bridge.py"
bin="$here/dist/puente-icloud"
codesign --force --options runtime "$timestamp" --entitlements "$entitlements" --sign "$identity" "$bin"

# Offline smoke test: must load Python and respond to an unknown command.
tmp="$(mktemp -d)"
response="$(printf '{"cmd":"test"}\n' | "$bin" --cookies "$tmp/c" --apple-id me@example.com 2>"$tmp/err" || true)"
case "$response" in
    *"unknown command"*)
        rm -rf "$tmp"
        echo "Bridge ready: $bin" ;;
    *)
        echo "Signed bridge failed to start:" >&2
        tail -5 "$tmp/err" >&2
        rm -rf "$tmp"
        exit 1 ;;
esac

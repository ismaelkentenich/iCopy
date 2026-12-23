#!/bin/bash
# Packages iCopy for macOS (Apple Silicon) in dist/:
#   iCopy.app, iCopy-<version>-macos-arm64.zip (for the updater), and iCopy-<version>-macos-arm64.dmg.
#
# Usage: ./empaquetar-mac.sh [--firmar] [--notarizar]
#   no flags       ad-hoc signing (development; macOS will warn when opened after downloading).
#   --firmar       signs with "Developer ID Application". Identity comes from:
#                    ICOPY_MAC_P12 + ICOPY_MAC_P12_PASS  → temporary keychain (CI, or local via SSH), or
#                    ICOPY_MAC_IDENTIDAD                 → an identity already available in the keychains.
#   --notarizar    (implies --firmar) notarizes and staples with the App Store Connect API:
#                    ICOPY_NOTARIO_P8 (path to .p8), ICOPY_NOTARIO_KEY_ID, ICOPY_NOTARIO_ISSUER.
#
# The temporary keychain is added to the user's search list only for the duration of the script (required
# by PyInstaller); the original list is ALWAYS restored on exit and verified.
set -euo pipefail
root="$(cd "$(dirname "$0")" && pwd)"
cd "$root"

sign=0
notarize=0
for a in "$@"; do
    case "$a" in
        --firmar) sign=1 ;;
        --notarizar) sign=1; notarize=1 ;;
        *) echo "Unknown option: $a" >&2; exit 2 ;;
    esac
done

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' icopia/Cargo.toml | head -1)"
dist="$root/dist"
app="$dist/iCopy.app"
base="iCopy-$version-macos-arm64"
tmp="$(mktemp -d)"
keychain=""
original_list=()

cleanup() {
    if [ -n "$keychain" ]; then
        if [ ${#original_list[@]} -gt 0 ]; then
            security list-keychains -d user -s "${original_list[@]}"
        fi
        security delete-keychain "$keychain" 2>/dev/null || true
    fi
    rm -rf "$tmp"
}
trap cleanup EXIT

# --- Signing identity ---
if [ "$sign" = 1 ] && [ -n "${ICOPY_MAC_P12:-}" ]; then
    keychain="$tmp/icopy.keychain-db"
    keychain_pass="$(openssl rand -hex 16)"
    security create-keychain -p "$keychain_pass" "$keychain"
    security set-keychain-settings -lut 3600 "$keychain"
    security unlock-keychain -p "$keychain_pass" "$keychain"
    security import "$ICOPY_MAC_P12" -k "$keychain" -P "${ICOPY_MAC_P12_PASS:?missing ICOPY_MAC_P12_PASS}" -T /usr/bin/codesign >/dev/null
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_pass" "$keychain" >/dev/null
    while IFS= read -r line; do
        line="${line#*\"}"
        original_list+=("${line%\"}")
    done < <(security list-keychains -d user)
    security list-keychains -d user -s "$keychain" "${original_list[@]}"
    ICOPY_MAC_IDENTIDAD="$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ {print $2; exit}')"
fi
if [ "$sign" = 1 ]; then
    : "${ICOPY_MAC_IDENTIDAD:?No Developer ID Application identity found (ICOPY_MAC_P12 or ICOPY_MAC_IDENTIDAD)}"
    export ICOPY_MAC_IDENTIDAD
    identity="$ICOPY_MAC_IDENTIDAD"
    timestamp="--timestamp"
else
    unset ICOPY_MAC_IDENTIDAD
    identity="-"
    timestamp="--timestamp=none"
fi

# --- Build ---
echo "== Bridge"
puente/build-mac.sh
echo "== Rust"
cargo build --release --manifest-path icopia/Cargo.toml

# --- Icon (.icns): 824 px content centered in 1024, matching macOS icon guidelines ---
echo "== Icon"
cargo run -q --release --manifest-path icopia/Cargo.toml --example generate_icon -- --png 824 "$tmp/base.png"
sips -p 1024 1024 "$tmp/base.png" --out "$tmp/1024.png" >/dev/null
mkdir -p "$tmp/icopia.iconset"
for n in 16 32 128 256 512; do
    sips -z "$n" "$n" "$tmp/1024.png" --out "$tmp/icopia.iconset/icon_${n}x${n}.png" >/dev/null
    sips -z $((n * 2)) $((n * 2)) "$tmp/1024.png" --out "$tmp/icopia.iconset/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/icopia.iconset" -o "$tmp/icopia.icns"

# --- Bundle ---
echo "== iCopy.app $version"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
for b in icopia-bandeja icopia-login icopia; do
    cp "icopia/target/release/$b" "$app/Contents/MacOS/"
done
cp puente/dist/puente-icloud "$app/Contents/MacOS/"
cp "$tmp/icopia.icns" "$app/Contents/Resources/"
sed "s/__VERSION__/$version/g" instalador/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist" >/dev/null

# --- Signing, inside-out (the bridge is already signed by build-mac.sh with its entitlements) ---
for b in icopia icopia-login icopia-bandeja; do
    codesign --force --options runtime "$timestamp" --sign "$identity" "$app/Contents/MacOS/$b"
done
codesign --force --options runtime "$timestamp" --sign "$identity" "$app"
codesign --verify --deep --strict --verbose=1 "$app"

notarize_file() {
    echo "== Notarizing $(basename "$1")"
    local output
    output="$(xcrun notarytool submit "$1" --key "${ICOPY_NOTARIO_P8:?}" --key-id "${ICOPY_NOTARIO_KEY_ID:?}" \
        --issuer "${ICOPY_NOTARIO_ISSUER:?}" --wait --timeout 2h 2>&1)" || true
    echo "$output" | grep -E "id:|status:" | head -3
    if ! echo "$output" | grep -q "status: Accepted"; then
        local id
        id="$(echo "$output" | awk '/ id:/ {print $2; exit}')"
        [ -n "$id" ] && xcrun notarytool log "$id" --key "$ICOPY_NOTARIO_P8" --key-id "$ICOPY_NOTARIO_KEY_ID" --issuer "$ICOPY_NOTARIO_ISSUER" >&2 || true
        echo "Notarization rejected or incomplete" >&2
        exit 1
    fi
}

if [ "$notarize" = 1 ]; then
    ditto -c -k --keepParent "$app" "$tmp/notarize.zip"
    notarize_file "$tmp/notarize.zip"
    xcrun stapler staple "$app"
    spctl --assess --type execute -vv "$app"
fi

# --- Zip for the updater (from the stapled app) ---
rm -f "$dist/$base.zip" "$dist/$base.dmg"
ditto -c -k --keepParent "$app" "$dist/$base.zip"

# --- DMG for manual installation: drag to Applications ---
mkdir -p "$tmp/dmg"
cp -R "$app" "$tmp/dmg/"
ln -s /Applications "$tmp/dmg/Applications"
hdiutil create -volname "iCopy" -srcfolder "$tmp/dmg" -ov -format UDZO "$dist/$base.dmg" >/dev/null
if [ "$sign" = 1 ]; then
    codesign --force "$timestamp" --sign "$identity" "$dist/$base.dmg"
fi
if [ "$notarize" = 1 ]; then
    notarize_file "$dist/$base.dmg"
    xcrun stapler staple "$dist/$base.dmg"
fi

echo "Done: $app"
echo "      $dist/$base.zip"
echo "      $dist/$base.dmg"

#!/bin/bash
# Build and verify a macOS package without touching the installed app.
set -euo pipefail
cd "$(dirname "$0")/.."
build=$(awk '/^build = / {print $3; exit}' Cargo.toml)
[[ "$build" =~ ^[1-9][0-9]*$ ]]
version=$(awk -F'"' '/^version = / { print $2; exit }' Cargo.toml)
arch=$(uname -m)
name="Space-Debris-$version-$arch"
identity="${SPACE_DEBRIS_SIGN_IDENTITY:-}"
if [[ -n "$identity" ]]; then
    [[ "$identity" =~ ^[0-9a-fA-F]{40}$ ]] || { echo "Expected a Developer ID Application certificate fingerprint." >&2; exit 1; }
    name="$name-developer-id"
fi
out="${1:-target/packages}"
mkdir -p "$out"
out=$(cd "$out" && pwd -P)
zip="$out/$name.zip"
if [[ -e "$zip" || -e "$zip.sha256" ]]; then
    echo "Archive exists. Choose another output directory." >&2
    exit 1
fi
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/stage/Space Debris.app"
cli=Contents/Helpers/space-debris
menu=Contents/MacOS/SpaceDebrisMenu
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$work/home/Developer" "$work/home/coding"
cargo build --locked --release --target-dir target
install -m 755 target/release/space-debris "$app/$cli"
swiftc -target "$arch-apple-macos14.0" -swift-version 5 -D BUNDLED_SCANNER -O tray/main.swift -o "$app/$menu"
minimum=$(xcrun vtool -show-build "$app/$menu" | awk '/minos/ {print $2; exit}')
test -n "$minimum"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SpaceDebrisMenu</string>
<key>CFBundleIdentifier</key><string>local.space-scout.menu</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleName</key><string>Space Debris</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>LSMinimumSystemVersion</key><string>$minimum</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
if [[ -n "$identity" ]]; then
    for binary in "$app/$cli" "$app"; do
        codesign --force --sign "$identity" --options runtime --timestamp "$binary"
        details=$(codesign -dvvv "$binary" 2>&1)
        grep -q '^Authority=Developer ID Application:' <<< "$details"
        grep -q '^Timestamp=' <<< "$details"
        grep -q 'flags=.*runtime' <<< "$details"
    done
    echo 'Developer ID candidate · Requires notarization before distribution.' > "$work/stage/INSTALL.txt"
else
    codesign --force --sign - "$app/$cli"
    codesign --force --sign - "$app"
    echo 'Ad-hoc test build · For local testing only.' > "$work/stage/INSTALL.txt"
fi
cat tray/INSTALL.txt >> "$work/stage/INSTALL.txt"
ditto -c -k --norsrc "$work/stage" "$work/package.zip"
ditto -x -k "$work/package.zip" "$work/check"
app="$work/check/Space Debris.app"
codesign --verify --deep --strict "$app"
for binary in "$app/$cli" "$app/$menu"; do
    lipo -verify_arch "$arch" "$binary"
done
HOME="$work/home" "$app/$menu" --verify-scanner > "$work/help"
grep -q 'space-debris scan' "$work/help"
HOME="$work/home" "$app/$cli" scan report > "$work/scan"
report="$work/home/Library/Application Support/space-scout/latest.json"
test "$(plutil -extract mode raw "$report")" = report
test "$(plutil -extract items raw "$report")" = 0
cp "$work/package.zip" "$zip"
(cd "$out" && shasum -a 256 "$name.zip" > "$name.zip.sha256" && shasum -a 256 -c "$name.zip.sha256")
echo "Verified $zip (macOS $minimum or later, $arch)"

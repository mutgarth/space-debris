#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
build=$(awk '/^build = / {print $3; exit}' Cargo.toml)
[[ "$build" =~ ^[1-9][0-9]*$ ]]
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
cargo build --locked --release
swiftc -swift-version 5 -O tray/main.swift -o target/SpaceDebrisMenu
app="$HOME/Applications/Space Debris.app"
label=local.space-scout.menu
domain="gui/$(id -u)"
job="$HOME/Library/LaunchAgents/$label.plist"
mkdir -p "$HOME/.local/bin" "$HOME/Library/LaunchAgents"
if [[ -e "$app" ]] && [[ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" != "$label" ]]; then
    echo 'A different application uses this path.' >&2
    exit 1
fi
if launchctl print "$domain/$label" >/dev/null 2>&1; then
    launchctl bootout --wait "$domain/$label"
fi
install -m 755 target/release/space-debris "$HOME/.local/bin/space-debris"
for legacy in "$HOME/Applications/Orbital Sweep.app" "$HOME/Applications/Space Scout.app"; do
    if [[ ! -e "$app" && -d "$legacy" ]] && [[ "$(plutil -extract CFBundleIdentifier raw "$legacy/Contents/Info.plist")" == "$label" ]]; then
        old_menu=$(plutil -extract CFBundleExecutable raw "$legacy/Contents/Info.plist")
        case "$old_menu" in
            OrbitalSweepMenu|SpaceScoutMenu) ;;
            *) echo 'Unknown previous menu executable.' >&2; exit 1 ;;
        esac
        mv "$legacy" "$app"
        mv "$app/Contents/MacOS/$old_menu" "$app/Contents/MacOS/SpaceDebrisMenu"
        break
    fi
done
for name in orbital-sweep space-scout; do
    if [[ ! -e "$HOME/.local/bin/$name" && ! -L "$HOME/.local/bin/$name" ]]; then
        ln -s space-debris "$HOME/.local/bin/$name"
    fi
done
mkdir -p "$app/Contents/MacOS"
install -m 755 target/SpaceDebrisMenu "$app/Contents/MacOS/SpaceDebrisMenu"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>SpaceDebrisMenu</string>
<key>CFBundleIdentifier</key><string>$label</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleName</key><string>Space Debris</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>LSUIElement</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
temp=$(mktemp)
trap 'rm -f "$temp"' EXIT
plutil -create xml1 "$temp"
plutil -insert Label -string "$label" "$temp"
plutil -insert ProgramArguments -array "$temp"
plutil -insert ProgramArguments.0 -string "$app/Contents/MacOS/SpaceDebrisMenu" "$temp"
plutil -insert RunAtLoad -bool true "$temp"
install -m 600 "$temp" "$job"
launchctl bootstrap "$domain" "$job"

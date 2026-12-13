#!/bin/bash
# Only operate on trusted, locally built archives. No submission in check or finish.
set -euo pipefail
usage() {
    echo "usage: $0 check ZIP | submit-to-apple ZIP KEYCHAIN_PROFILE | finish ZIP NEW_DIRECTORY" >&2
    exit 2
}
[[ $# -ge 2 ]] || usage
case "$1" in
    check) [[ $# -eq 2 ]] || usage ;;
    submit-to-apple|finish) [[ $# -eq 3 && -n "$3" ]] || usage ;;
    *) usage ;;
esac
zip=$(cd "$(dirname "$2")" && pwd -P)/$(basename "$2")
name=$(basename "$zip")
[[ "$name" =~ ^Space-Debris-([0-9]+\.[0-9]+\.[0-9]+)-(arm64|x86_64)-developer-id\.zip$ ]] || usage
version=${BASH_REMATCH[1]}
arch=${BASH_REMATCH[2]}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$zip" "$work/$name"
(cd "$work" && shasum -a 256 "$name") | cmp - "$zip.sha256"
ditto -x -k "$work/$name" "$work/input"
app="$work/input/Space Debris.app"
cli=Contents/Helpers/space-debris
menu=Contents/MacOS/SpaceDebrisMenu
info="$app/Contents/Info.plist"
test "$(plutil -extract CFBundleIdentifier raw "$info")" = local.space-scout.menu
test "$(plutil -extract CFBundleShortVersionString raw "$info")" = "$version"
test "$(plutil -extract CFBundleExecutable raw "$info")" = SpaceDebrisMenu
codesign --verify --strict --deep "$app"
team=
for binary in "$app/$menu" "$app/$cli"; do
    lipo -verify_arch "$arch" "$binary"
    details=$(codesign -dvvv "$binary" 2>&1)
    grep -q '^Authority=Developer ID Application:' <<< "$details"
    grep -q '^Timestamp=' <<< "$details"
    grep -q 'flags=.*runtime' <<< "$details"
    actual=$(sed -n 's/^TeamIdentifier=//p' <<< "$details")
    [[ "$actual" =~ ^[A-Z0-9]{10}$ && "$actual" = "${team:-$actual}" ]]
    team=$actual
done
echo "Verified checksum, architecture, Developer ID team, hardened runtime and timestamps."
case "$1" in
    check) exit 0 ;;
    submit-to-apple)
        # Submit only the signed app, never logs, user files or the repository.
        ditto -c -k --keepParent "$app" "$work/submission.zip"
        xcrun notarytool submit "$work/submission.zip" --keychain-profile "$3" --wait --timeout 20m --output-format json > "$work/result.json" || {
            cat "$work/result.json" >&2
            exit 1
        }
        cat "$work/result.json"
        test "$(plutil -extract status raw "$work/result.json")" = Accepted
        ;;
    finish)
        # Apple issues tickets for signed code. Staple the exact original app.
        xcrun stapler staple "$app"
        xcrun stapler validate "$app"
        codesign --verify --deep --strict "$app"
        spctl --assess --type execute --verbose=2 "$app"
        mkdir "$work/release"
        mv "$app" "$work/release/"
        tail -n +2 "$work/input/INSTALL.txt" > "$work/release/INSTALL.txt"
        final="Space-Debris-$version-$arch.zip"
        ditto -c -k "$work/release" "$work/$final"
        ditto -x -k "$work/$final" "$work/unpacked"
        result="$work/unpacked/Space Debris.app"
        xcrun stapler validate "$result"
        codesign --verify --strict --deep "$result"
        spctl --assess --type execute --verbose=2 "$result"
        syspolicy_check distribution "$result"
        mkdir "$3"
        cp "$work/$final" "$3/"
        (cd "$3" && shasum -a 256 "$final" > "$final.sha256" && shasum -a 256 -c "$final.sha256")
        ;;
esac

# Space Debris 0.1.1 · macOS distribution

**Signed candidate, pending Apple notarization.** Build 2 for Apple Silicon targets macOS 14 or newer. Tests ran on macOS 27.0.1. The scanner remains bundled. Ollama and the local model remain separate prerequisites. This release changes packaging and adds an installation test. It does not change model or cleanup policy.

## Verified on 13 December 2026

- Developer ID Application signatures, matching team, hardened runtime and secure timestamps on the menu and nested Rust scanner. Deep strict signature verification passed on extraction. The signed ZIP is 905,043 bytes. Its SHA-256 is `78ee5c2d55ff8553633ce9b1d4330fe6d880e945a5c0aac3d48cc9a674dd5f89`. A new timestamped build will have a different digest.
- The fresh 0.1.1 app invoked its own scanner and wrote an empty report. A separate home exercised 0.1.0 build 1 → 0.1.1 build 2, rollback and removal. Before rescan, reports, feedback, configuration, scan roots, a stale source-install job and a decoy CLI survived replacement byte for byte. Rescanning generated a fresh report. The decoy CLI never ran.
- The test harness rejected equal versions, a downgrade and corrupted archive bytes. Finder itself does not enforce this test harness's version checks. The sidecar detects changes relative to the recorded checksum. Run these scripts only with trusted packages.
- A disposable offline Cargo build triggered the build lock veto. An unavailable model and unexpected text file blocked the cache. Local Qwen approved the idle fixture in report mode. All 37 Rust tests, formatting and Clippy passed. The existing app, CLI, two launch agent files and original archive retained their checksums.
- The tests used temporary homes and inert job files. They do not verify login, real Trash recovery, Gatekeeper on a quarantined download, a separate user account or new hardware. No public download has been published.

## Reproduce locally

Work from the repository root on macOS with full Xcode. Use the SHA-1 identity fingerprint reported by `security find-identity -v -p codesigning` for the intended Developer ID Application identity. Never put a password or private key in the repository. The signed build requests Apple's secure timestamp. Leaving the environment variable unset produces the internal ad-hoc build.

```sh
out=$(mktemp -d)
SPACE_DEBRIS_SIGN_IDENTITY="$IDENTITY_SHA1" bash tray/package.sh "$out"
candidate="$out/Space-Debris-0.1.1-arm64-developer-id.zip"
old=target/packages/Space-Debris-0.1.0-arm64.zip
bash tray/notarize.sh check "$candidate"
python3 -B tray/verify-install.py "$old" "$candidate"
ditto -x -k "$candidate" "$out/check"
python3 -B tray/verify-cargo.py "$out/check/Space Debris.app/Contents/Helpers/space-debris"
```

The archived candidate can also be selected with `candidate=target/packages/0.1.1/Space-Debris-0.1.1-arm64-developer-id.zip`. Do not rebuild a candidate after submitting it.

## External submission and release

Only after authorization, submit the signed app to Apple's notary service. Supply a previously configured notarytool Keychain profile name. Record the submission ID, preserve the exact signed ZIP and confirm an Accepted result. If the wait times out, query that submission with `xcrun notarytool info` before retrying. Review rejections using `xcrun notarytool log`. See [Apple's signing requirements](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution) and [notarization workflow](https://developer.apple.com/documentation/security/customizing-the-notarization-workflow).

```sh
bash tray/notarize.sh submit-to-apple "$candidate" "$NOTARY_PROFILE"
```

After acceptance, staple the ticket to a temporary copy, validate it, check Gatekeeper and package a fresh archive. The output directory must be new. The finish command checks the extracted final app again and never publishes it.

```sh
bash tray/notarize.sh finish "$candidate" target/packages/0.1.1/public
python3 -B tray/verify-install.py "$old" target/packages/0.1.1/public/*.zip
```

Before publication test the downloaded archive on a second Mac or disposable login. Confirm Finder launch, login scheduling, pause, report-only defaults, recovery of a disposable item from Trash and removal of the test job. Keep the rollback archive, publish the final ZIP's own digest alongside it and require separate publication approval.

## Upgrade and rollback

Follow [the package instructions](../tray/INSTALL.txt). Pause scans before quitting the old menu. If the menu was installed from source, an existing login job can still launch the previous path. Preserve the old app and job configuration. Use a single menu at a time and restart in report mode from the intended installation. A new app copy does not rewrite existing schedules, including YOLO. For rollback pause scans, quit, restore the complete previous bundle, reopen it and verify the scanner path before restarting any schedule. Remove only the app during uninstall if you want to keep local history.

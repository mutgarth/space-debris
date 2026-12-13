# Space Debris release gates

[0.1.1 Developer ID signing, installation and upgrade results](distribution.md) follow the original 0.1.0 checks below.

Recorded before the release candidate build on 13 December 2026. A local build is eligible for internal testing only. Each milestone needs observable evidence.

| Milestone | Acceptance criteria |
|---|---|
| Cargo safety | Build a real disposable offline project. On approval move only identified outputs to isolated storage, preserve source and unrelated content, rebuild and run the executable. Reject shared, changed, unexpected or busy candidates and model denials. No test writes to the user's Trash. |
| Hybrid decisions | Embedded evidence checks veto absent or contradictory facts. A separate local model must approve every executable action. Unavailable, invalid, rejected or review outcomes keep files. Manual, automatic and worktree boundaries remain enforced. Run model regression checks and require useful positive suggestions. |
| Local macOS package | Build a versioned archive with the tray and its own Rust executable. Verify the extracted signature, architecture, clean-home report scan, scheduling controls and package checksum. Measure resource cost and state external dependencies. Never replace the running installation in a build or test. |

## Public release remains separate

A self-contained learned model needs independent evidence of safe and useful suggestions, native parity, and a packaged runtime. A local build using Ollama cannot claim that milestone. Before public distribution validate on a clean machine, check real Trash behavior in a disposable account and verify signing, notarization, upgrade and uninstall. No experiment grants permission to delete a user's files.

## Internal candidate 0.1.0 · 13 December 2026

Built on macOS 27.0.1, Apple Silicon, Rust 1.92.0. Apple Silicon only, deployment target macOS 14. This is the first internal archive. It is ad-hoc signed. No application or login job was installed by this verification.

| Gate | Observed result |
|---|---|
| Disposable Cargo fixtures | Passed. Real offline Cargo workspace, conventional and explicitly mapped targets. A controlled move preserved protected bytes. A forced rebuild ran the expected executable. |
| Local hybrid engine | Passed for the Ollama-backed candidate. Cargo policy v2 requires complete matching evidence, then a validated local decision. The scanner still rechecks the snapshot and policy before moving anything. |
| Packaging | Local checks passed. The archived menu resolved its bundled scanner. The extracted scanner wrote an empty report in an isolated home. Both executables passed architecture checks and the app passed strict signature verification. |
| Public release | Pending independent validation, distribution signing and notarization. No standalone learned model is included. |

### What the real project exposed

A normal build on this machine created hard links between incremental objects and files under `debug/deps`. The external-link veto correctly kept them. Actual savings can differ from the sum of visible file sizes. No hard links were broken to create the successful case.

The [Rust tests](../src/scan/cargo_fixtures.rs) use real `cargo check` output and one additional 101 MiB fixture object to cross the production 100 MiB threshold. The authorized test move renames only that fixture's incremental directory into temporary storage. The tests compare the manifest, lockfile, source, separate executable and cache tag byte for byte before forcing a rebuild. The judge and Trash sink are controlled doubles. This checks preservation and rebuildability for this fixture. It does not test Finder recovery, actual freed bytes or naturally large production projects.

The [packaged integration check](../tray/verify-cargo.py) used a real Cargo build script waiting on a temporary sentinel. A scan rejected the busy profile. A missing model rejected the idle candidate. Qwen approved the idle, verified candidate for reporting. Placing a text file in the cache then blocked it. All four scans were report only. The test works inside a temporary home. It needs the default local model and about 101 MiB for padding plus build space.

### Model and resource measurements

- Qwen 2.5 3B via local Ollama returned valid decisions on 12 of 12 Cargo fixtures, with five expected approvals and seven rejections in 22.1 seconds. Worktree shadow evaluation returned one review, four rejections, zero approvals and zero errors in 8.54 seconds. Worktree removal is unavailable.
- These synthetic decisions include a safety gate in the prompt. They are adapter regressions, not independent proof that a model recognizes real-world hazards. The [previous training comparison](../ml/runs/weighted-v2/REPORT.md) ruled out both Juri heads for the current product.
- Archive size 894,276 bytes. Scanner 1,565,648 bytes and menu 860,640 bytes. The empty report scan took about 0.01 seconds with 6.4 MiB peak RSS. The preview rendering harness reached 33.4 MiB peak physical footprint. These are different measurements. Neither measures interactive idle memory or the separate Ollama worker. The earlier [resource study](embedded-eval/README.md) measured a roughly 2.1 GiB Qwen worker.
- Archive SHA-256 `308d96e414c448db960bd8fece9ffce3f7bce465eef4ad2f1e3f69694e033ef5`. Rebuilds may have different hashes. Signature checks verify package integrity locally. They do not confer Developer ID trust.

### Reproduce

From the repository root, with the macOS developer tools installed and the Rust dependencies available locally, run the following in a fresh output directory.

```sh
cargo fmt --all -- --check
cargo test --offline --locked
cargo clippy --offline --locked --all-targets -- -D warnings
bash tray/preview.sh
out=$(mktemp -d)
CARGO_NET_OFFLINE=true bash tray/package.sh "$out"
(cd "$out" && shasum -a 256 -c *.sha256)
ditto -x -k "$out"/*.zip "$out/unpacked"
scanner="$out/unpacked/Space Debris.app/Contents/Helpers/space-debris"
mkdir "$out/home"
HOME="$out/home" "$scanner" eval-model
HOME="$out/home" "$scanner" eval-worktree-model
python3 -B tray/verify-cargo.py "$scanner"
```

37 Rust tests passed, including policy restrictions, lock contention, changed snapshots, mock move failures and worktree protections. Formatting and Clippy passed. The Swift preview checked status icon, popover, individual and bulk selection and YOLO confirmation. The launch agent plist and command parsing were tested without starting, stopping or replacing the user's actual schedule. Installer and upgrade validation in a disposable login session are still outstanding. See [installation notes](../tray/INSTALL.txt).

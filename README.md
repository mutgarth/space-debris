# Space Debris

A small macOS service that finds build caches and explains whether they are candidates for moving to the Trash. It runs locally, needs no account, and defaults to reporting only.

## macOS packages

[0.1.1 distribution and upgrade checks](docs/distribution.md) cover the signed candidate. Apple notarization and public release are pending.

### Internal builds

Run `bash tray/package.sh` to build a local, ad-hoc signed ZIP in `target/packages`. Supply a fresh directory argument for a second build. The package bundles the Rust scanner with the menu. The packaged app requires local Ollama with the configured model. See [install and uninstall instructions](tray/INSTALL.txt) and the [release checks and measurements](docs/release-readiness.md).

From the menu's ellipsis control, choose **Start background scans (report only)** or **Pause background scans**. Place the packaged app in Applications before scheduling. Quitting the menu leaves the scanner schedule running.

## Build and use

With Rust and the macOS Swift compiler installed, run `bash tray/install.sh` from the project root. This installs the Rust executable in `~/.local/bin` and a SwiftUI companion in `~/Applications/Space Debris.app`. The menu starts at login through `local.space-scout.menu`. The scanner has its own independent schedule. Run `space-debris start` for a new installation. The legacy commands `orbital-sweep` and `space-scout` remain available as aliases.

```sh
space-debris scan                     # one report; never moves anything
space-debris report                   # show the latest completed report
space-debris eval-model               # synthetic Cargo evaluation
space-debris eval-worktree-model     # synthetic Git evaluation
space-debris start                    # report every 30 minutes
space-debris start 60 report          # choose an interval in minutes
space-debris start 60 ask             # ask before each eligible move
space-debris start 60 yolo            # move eligible caches without asking
space-debris stop                     # remove the launch agent
space-debris --help
```

`start` installs a per-user launchd agent and replaces any existing Space Debris schedule. It runs at load and then at the specified interval (1–10080 minutes), subject to macOS scheduling and the user's login session. `scan ask` and `scan yolo` run the same modes once. `ask` uses a macOS dialog, defaults to keeping the cache, and fails closed if the dialog is unavailable or times out. The dialog may not be visible in an unattended session.

## Decisions and safeguards

Two built-in policies define their own evidence, model instructions and permissions. The registry in `src/policy.rs` records each policy's origin and version. Model answers cannot grant permissions. This version does not learn or promote new policies automatically.

| Policy | Manual cleanup | YOLO |
| --- | --- | --- |
| Cargo cache | Fresh approval required | Only eligible conventional incremental caches |
| Git worktree | Never | Never |

### Cargo caches

Space Debris applies the 100 MiB minimum to each incremental cache and each group of verified dependency files. A group belongs to one project, target directory and build profile. Two verified files of 54 MiB and 48 MiB in the same profile qualify for one model decision. It checks ownership, filesystem boundaries, Cargo markers, the build lock and the file layout. A failed check blocks cleanup even if a model would approve it. Recent use is evidence for the model when suggesting manual cleanup. The next build may take longer.

- **Clean** can move a recognized incremental cache or a group of verified dependency files. This includes explicitly mapped Cargo targets and allowed Git worktrees. Individual files must have a hashed Cargo library name, an archive or Rust metadata header, and a matching output line in Cargo's dependency information. The service skips executables, symlinks and files shared outside the selected cache. It never moves an entire dependency folder.
- **YOLO** only moves approved, low-risk incremental caches in conventional targets that have been unchanged for at least seven days. Newer caches, custom targets, linked worktrees and dependency groups require a manual click. Enabling YOLO does not grant permission to move them.
- **Clean All** applies to the suggestions you see, including manual-only items. Each item still needs a fresh check.

Space Debris checks Cargo's lock before consulting the model, releases it during inference and reacquires it for remeasurement and the move. The service keeps a changed cache or one whose lock is unavailable. A compact fingerprint binds the approved group to the displayed scan. Changed membership or a changed file invalidates the selection. Under the lock, the service rechecks each verified file immediately before moving it to macOS Trash. If a move fails midway, the service stops that group and reports how many files already moved. Files already in Trash stay there. A process ignoring Cargo's lock can still change files after the last check.

### Git worktrees

Open **… → Scan details → Worktrees** to inspect reviews. The main list and Clean All exclude worktree reviews. A protected checkout can still contain rebuildable files that qualify under the Cargo policy.

Space Debris checks the Git lock, local changes, untracked and ignored files, commits absent from the main checkout’s current HEAD and the last commit date. A lock, local data, unique commits or incomplete evidence protects the checkout. Configured Git filters make local data status uncertain. Eligible checkouts can receive a read-only model assessment. A commit date cannot establish when a worktree was last used. Open editors, running agents and submodule contents are outside this review. No worktree can be removed. The report stores worktree evidence separately from cache measurements. The service skips worktree inference during manual cleanup.

### Local model

The embedded Cargo evidence check rejects missing or empty entry counts, contradictory rebuild types, unavailable locks, unverified layouts, shared files and unresolved issues. Passing this check only permits a model request. Every eligible cache needs an explicit approval from a decision model. The production adapter uses Ollama on `127.0.0.1:11434`; it rejects cloud model names and models advertised as remote. The request contains only the category, allocated size, age, factual safety checks and bounded activity signals. It includes no project paths or file contents. The response has a versioned structured contract: decision (`approve`, `reject` or `review`), reason, risk and whether human review is required. Contradictory, malformed, unavailable, rejected and review responses keep the cache. Deterministic checks run first and cannot be overridden by the model. The legacy `--ollama` option remains accepted.

Optional `~/.config/space-scout/config.toml` settings, shown with defaults:

```toml
[model]
provider = "ollama"
name = "qwen2.5:3b"
temperature = 0.0
timeout_seconds = 30
```

Only the Ollama provider is implemented. Temperature must be between 0 and 2, and timeout between 1 and 120 seconds. Invalid configuration stops the scan. Ollama must already be running with the local model installed; the scanner does not start it or download models. `eval-worktree-model` evaluates clean and protected worktrees separately. `eval-model` sends synthetic Cargo examples to the local model and reports unsafe approvals, correct approvals and rejections, false rejections, response validity and latency. It never scans or cleans files. The command fails if responses are invalid or unavailable, if the model approves an unsafe example, or if it approves no positive controls. This evaluation tests the model separately; the deterministic safety gate still applies to actual scans.

## Offline decision model research

[Cargo dataset v2](datasets/cleanup-v2/README.md) · [How to keep the next evaluation separate](docs/cargo-v2-evaluation.md) · [Full training results](ml/runs/full-duration-v1/REPORT.md)

[Train the Juri decision head](ml/README.md) · [First experiment and Core ML measurements](ml/runs/cargo-v1-seed42/REPORT.md). The first head missed all 48 safe synthetic challenge cases. Longer training recovered 29 but also suggested 13 uncertain cases. Both heads remain outside the service.

## Compare the embedded classifier with Qwen

Run `space-debris shadow-report` for the latest scan, rolling totals and disagreements. Run `space-debris shadow-replay` to score the local decision history again without changing the live totals. Both commands work offline. Every new scan compares eligible Cargo decisions after the main report is saved. Only the configured primary model can supply the required approval.

See [how shadow comparisons work](docs/shadow-comparisons.md) for the first results, local data retention and how to investigate a disagreement.

## Review real decisions

[AI-labeled and synthetic datasets](datasets/cleanup-v1/README.md) describes the offline experiments, reviewer instructions and reproduction steps. These datasets stay separate from human feedback.

The menu shows the cleanup type automatically from the scanner's classification. For example, a group of compiled Rust dependencies appears as **Build cache** with a file count. Hover over the suggestion for its path and build profile. Open **… → Review saved cases** to label pinned evidence without seeing the original decision. Run `space-debris eval-compare qwen2.5:3b` for coverage and metrics. Add a second installed model name to check for regressions. See [Evaluating local cleanup decisions](docs/evaluations.md) for the review workflow, gate requirements and offline threshold experiments.

These commands inspect saved reports and traces; capture and labeling do not scan, ask the model or clean anything. Review shows local paths so you can identify candidates. Pin the current report before it rotates, then label the pinned cases at your own pace:

```sh
space-debris eval-review
space-debris eval-capture <report-id>                 # pin every candidate in the latest report
space-debris eval-capture <report-id> <candidate-id>  # or pin one
space-debris eval-review                              # pinned evidence survives report rotation
space-debris eval-label <report-id> <candidate-id> safe missed-opportunity
space-debris eval-label <report-id> <candidate-id> unsafe active-build
space-debris eval-label <report-id> <candidate-id> uncertain insufficient-evidence
space-debris eval-replay                              # explicit local model calls; no scan or cleanup
```

A label is the reviewer's judgment, not a policy or model outcome. Choose `safe`, `unsafe`, or `uncertain` and one category: `none`, `unsafe-approval`, `missed-opportunity`, `active-build`, `shared-files`, `unknown-layout`, `recent`, `high-rebuild-cost`, `insufficient-evidence`, or `other`. The category describes the reason or suspected failure. Relabeling a pinned case replaces its previous label. IDs must match exactly; capture rejects a stale report, a missing or ambiguous trace, or an unknown candidate. If a report has more rows than the retained trace limit, capture individual available rows. Unlabeled cases are not scored.

In the menu bar, open **… → Scan details** and choose **Give feedback** on a candidate, select a judgment and reason, and save it. The row shows saved feedback and offers **Edit**. This pins the matching evidence when needed and is for evaluation only; it never changes cleanup decisions. If the report has rotated or its decision trace is unavailable, scan again and review the new row. Pinned cases remain editable in **Review saved cases** after a new scan. Older reports without candidate IDs cannot be labeled from the tray.

Pinned cases are stored independently in private `eval-cases.json` under `~/Library/Application Support/space-scout` and survive rotation of `latest.json` and `decisions.json`. They contain bounded evidence, original policy and model outcomes, and human labels; they do not contain paths, model reasons or file contents. Older traces may have fewer facts. For a candidate sent to the model, capture preserves its actual recorded input when available; otherwise it reconstructs a shadow input from recorded facts. If measurement failed, no input is invented and the case is counted as unavailable for replay. Cases blocked or skipped by production policy can be evaluated in shadow without changing that policy. Data from untrusted or modified case files is checked against a fixed vocabulary before model use.

Replay uses the configured local model and prints a dataset fingerprint, evaluation/prompt/schema versions, model settings and counts for unsafe approvals, approved and missed safe examples with allocated-size estimates, uncertain labels and approvals, reviews, errors, and unavailable contexts. A model review counts as a missed safe opportunity for this metric; invalid responses are counted separately. These estimates are allocated bytes represented in MiB, not actual free-space gains, and can overlap or reflect shared APFS storage. A nonzero exit indicates no replayable labeled cases, invalid/unavailable responses, or unsafe approvals. Compare runs only when their dataset fingerprints match. The fingerprint identifies the serialized dataset, not a cryptographic integrity check.

Evidence distinguishes a lock held or unavailable from a lock not checked; a successful probe is only a momentary observation. Where a conventional Cargo project is known, the newest observed `Cargo.toml` or `Cargo.lock` modification age is a limited activity signal, not proof that a project is inactive. Linked worktree discovery can be confirmed; other worktree status is unknown. Entry count and allocated size indicate scale, not rebuild time. Rebuild cost and actual recoverable free space remain unknown. Model answers in shadow evaluation are measurements only and never authorize cleanup, including in `ask`, `yolo`, or manual Clean.

## Menu bar

The menu bar shows a count when there are cleanup suggestions. The tray checks the saved report about once a minute while closed. Click the planet to see the latest results. The main list shows approved Rust build caches and individual library or metadata files. Hover over a suggestion for its path and explanation. **Clean** rechecks one suggestion and moves it to Trash in one click. **Clean All** asks for confirmation. The displayed size estimates the contents of the caches. Empty Trash separately to reclaim space.

Each action uses the original scan ID and row. The service checks for changes, requires fresh local model approval and checks the build lock again before moving files. Use **… → Scan details** to inspect skipped caches and optional feedback.

**Scan now** performs a report-only scan. Turning **YOLO** on requires confirmation and schedules an immediate automatic pass followed by regular scans at the existing interval (30 minutes if previously stopped). Turning it off switches the schedule to report mode. Quitting the menu leaves the scanner unchanged. To remove the login item, run `launchctl bootout "gui/$(id -u)/local.space-scout.menu"` and remove `~/Library/LaunchAgents/local.space-scout.menu.plist`. Stop the scanner separately with `space-debris stop`.

Run `bash tray/preview.sh` to test the panel actions and render previews with synthetic approval and feedback. Pass `--current` to show the latest local report instead. Add `--worktrees` for the read-only worktree list or `--saved` for historical feedback. The preview does not move files or change settings.

## Discovery and reports

By default Space Debris searches projects under `~/Developer` and `~/coding`, up to four directory levels, plus selected Go and Xcode cache locations. To change the project roots, create `~/.config/space-scout/roots.txt` with one path relative to your home per line. Blank lines and lines beginning with `#` are ignored; absolute paths, `..`, symlink roots and other filesystems are rejected. For example:

```text
Developer
work/projects
```

Add specific Cargo targets or worktree roots to `config.toml` to include them in manual recommendations.

```toml
[discovery]
worktree_roots = ["work/linked-checkouts", ".local/worktrees"]

[[discovery.cargo_targets]]
project = "work/example"
target = "work/example/.runtime/cargo-target"
```

Every path is relative to home. Each target must contain Cargo's `CACHEDIR.TAG`, and its mapped project must contain a `Cargo.toml`. Profiles with an existing `.cargo-lock` are discovered one or two levels below the target, including `target/architecture/debug`. Build script outputs and fingerprints stay protected. Only eligible incremental caches and groups of verified compiled dependency files can be recommended. Group sizes exclude other files in the same directory. The parent directory is never added to the total again. Reported totals therefore need not cover every file on disk.

Within the configured project roots, Git checkouts are discovered without descending into hidden directories. For repositories with linked worktrees, the scanner queries Git without optional locks and considers only worktrees under the explicitly allowed roots. Linked checkouts discovered by normal traversal remain excluded unless confirmed by Git as allowed and unlocked. Missing, inaccessible, locked, out-of-root, symlinked, other-filesystem or otherwise unsafe locations produce discovery gaps; the report's `skipped_directories` is a gap count rather than an exact count of all missing bytes. No build or project scripts run. Overlapping rows are suppressed and counted as gaps. A lock probe reports only whether the profile lock was available at that instant; it does not prove a build is idle.

Allocated sizes are filesystem block estimates. Files with multiple hard links are counted once across the new report-only rows; shared files are flagged because actual physical savings can be smaller or unknown. APFS clones and changes during a scan can also make physical savings differ. Same-device bind mounts are not reliably distinguishable by the device check. Space moved to Trash is not the same as free space gained.

A private `decisions.json` in the same directory retains the latest 500 candidate decisions. New entries correlate report and candidate IDs with discovery source, measured evidence, deterministic checks, model consultation or skip cause, lock evidence, confirmation and action. New entries omit paths, file contents and model-generated reasons: those reasons are untrusted and could contain sensitive information. Earlier entries remain readable and can still contain the older untrusted reason text. The latest completed report is stored as private JSON at `~/Library/Application Support/space-scout/latest.json`; each completed scan replaces it atomically. The directory is private to the user. A lock prevents overlapping scans. A crash during a scan leaves the previous report, so it may not reflect an action that finished before the crash.

Run `cargo test --locked --offline` and `cargo clippy --locked --offline --all-targets -- -D warnings` after dependencies have been downloaded. Tests use temporary fixtures and mock Trash and confirmation; they do not move real caches.

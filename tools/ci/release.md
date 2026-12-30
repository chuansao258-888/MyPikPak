# Release CD (GitHub Actions)

`.github/workflows/release.yml` is the manual Windows beta/stable release pipeline. It replaces the
local `.local/tools/release.ps1` steps on GitHub Actions without a skip switch: every stage fails
closed and a failed stage blocks the protected publish job.

## Dispatch

Run `Release` from `master` with **Actions → Release → Run workflow**:

| Input | Purpose |
|---|---|
| `channel` | `beta` (GitHub prerelease) or `stable` (promotes the latest beta) |
| `previous_tag` | Optional prior release tag `vX.Y.Z` / `vX.Y.Z-beta.N`; empty selects the latest release tag |
| `no_p1` | Confirms review/fix finished with no open P1 |
| `visual_evidence` | Confirms every visual change has inspected 1440×900 and 980×720 screenshots; only required when the selected CI did not compare against the prior release tag |
| `live_checks_confirmed` | Stable only: the user explicitly confirmed every live-check item on the beta |
| `no_open_issues` | Stable only: no open user-reported issue against the beta |

The version is bumped before dispatch with `node scripts/bump-version.mjs <version>`
(`Cargo.toml`, `Cargo.lock`, `crates/desktop/tauri.conf.json`, `ui/package.json`,
`ui/package-lock.json` and both changelogs; beta sections get `### Live checks` /
`### 待实测清单` placeholders). The script refuses a version that is not greater than the current
one or already tagged. The workflow never bumps or commits versions and never reuses a tag.

## Protected environments

Create two GitHub environments in repository settings:

- `beta` allows only the `master` branch. Explicit dispatch authorizes publication after the
  automated gates pass. No additional reviewer is required.
- `stable` allows only the exact `master` branch and no tags. Set the repository owner as
  the sole required reviewer and disable administrator bypass. Allow the owner to review
  their own deployment when they dispatch it.

The publish job uses the selected environment. For stable, the workflow reads the environment
and deployment branch policies from GitHub at preflight and again before tagging. Missing
settings, inaccessible APIs or a mismatched policy block the release. GitHub requires the
owner's manual approval before the stable publish job starts. Verify these attestations
before dispatch and again during stable review.

- `no_p1` is true for both channels.
- `visual_evidence` is required unless the selected CI run's `ci-plan.base` equals the prior
  release tag commit; a green UI job then already proved 0 differing px against that base. Any
  other base requires the manual `visual_evidence=true` attestation.
- Beta notes contain a bilingual live-check list (`### Live checks` and `### 待实测清单`).
- Stable dispatch has `live_checks_confirmed` and `no_open_issues` true, and the stable promotion
  check passes: the version promotes the latest same-core beta tag, only version fields (and
  workspace versions in `Cargo.lock`, plus `ui/package-lock.json` version fields) differ since that
  beta, and only the two changelog files may change as release notes.
- For stable, the reused CI evidence must come from a commit reachable from the beta tag commit
  (the beta's own full test evidence).

## Pipeline

1. **preflight** (Windows, read permissions plus `actions: read`, `GH_TOKEN`):
   checks `refs/heads/master`, full-history checkout, version consistency (including
   `ui/package-lock.json` root and `packages[""]`), bilingual changelog sections, live checks for
   beta, prior tag existence and ancestry, target version not tagged locally or on `origin`,
   stable promotion rules, and dispatch attestations. `select-ci` reads `ci-plan` artifacts from
   successful runs at candidate commits: `ci.yml` pushes, `ci.yml` schedules, or a `release.yml`
   `workflow_dispatch` run whose called CI jobs succeeded. Runs are qualified by repository,
   workflow path/id, branch `master`, conclusion success, exact commit, and jobs on the same
   attempt (`Plan`, `Fast gates`, `UI full`, `UI unit`, `UI visual`, `E2E shard 1..8`, `Rust lint`,
   `Rust tests core`, `Rust tests storage`, `Rust tests provider`, `Rust tests desktop`,
   `Rust full`, `ci-required`, and `Windows app build` success iff `ci-plan.package` else skipped).
   Partial reruns, older runs with 4 shards or without the split Rust jobs, and missing/expired
   `ci-plan` artifacts are not eligible. Walking first-parent history newest-first, a run is reused when the range from
   its commit to `HEAD` is release-meta only (or HEAD itself); otherwise tests run inside this
   release. The job outputs `tests`, `ci_run`, `ci_attempt`, `visual_auto`, plus the exact tested
   commit, tag, and prior-tag commit SHA. It also runs the cumulative node-only
   `node tools/guards/run-all.mjs --check --base <prior tag commit>` range gate (PR-2). Cargo
   gates are covered by the selected run's `Rust full` job (fmt, clippy incl. release-cfg,
   workspace tests incl. `backend_foundation`, `ipc_permissions`).
2. **ci** calls `./.github/workflows/ci.yml` with the prior-tag SHA as `base` only when
   `tests=run`. A reusable `workflow_call` keeps the full tier and never packages.
3. **package** builds the installer once on Windows via `./.github/actions/package` (UI build,
   `scripts/build-release.ps1`, fake-symbol scan of the single NSIS installer and release exe)
   with the shared setup (Rust 1.100.0, Tauri CLI 2.12.6, libmpv via `MPV_ARCHIVE_URL`) and the
   `Swatinem/rust-cache@v2` cache keyed `app-release` (saved on master releases). The job does not
   download a CI installer, build UI separately, or rerun `run-all --merge`. It runs
   `installer-smoke.ps1`: the disposable GitHub-hosted Windows runner performs a silent fresh
   installation and uninstall; when the previous tag is a beta it verifies that release asset's
   GitHub digest, installs it, upgrades it and compares the result with the fresh installation.
   Each candidate installation must pass the executable fake scan and pinned libmpv check. These
   checks cover installed files only. Real account data, migrations and interactive playback
   remain live checks. The job then prepares checksums and notes under `.local/releases/` and
   uploads the release artifacts.
4. **publish** (Windows, `contents: write`, `actions: read`, protected `beta`/`stable` environment):
   downloads the artifacts, re-verifies policy, metadata, installer SHA-256, notes, and re-reads
   the selected CI run's `ci-plan` to re-verify `visual_auto` (a base equal to the prior tag
   auto-passes; any other base requires `visual_evidence=true`). It tags the exact tested commit
   (`git tag v<version> <commit>`), pushes only that tag, creates the GitHub release with
   `gh release create` (with `--prerelease` for beta and `--verify-tag`), and reads the release
   back to verify the tag, prerelease flag, draft state, and bilingual body.

The shared `./.github/actions/setup` composite action is used with no inputs and installs Node,
Rust, npm, Tauri, and libmpv in every job that needs them. Workflow permissions are `contents: read`
at the top level; only the `publish` job requests `contents: write`. Dispatch inputs reach scripts
through environment variables, never through shell interpolation.

## Gate policy (G3 change)

The release no longer reruns `run-all --merge` and `npm run build`; G3 now verifies that the same
tree passed CI. `select-ci` proves the selected run's `Fast gates` (`run-all --check`), `UI full`
(typecheck, unit, Playwright, visual compare) and `Rust full` (fmt, clippy incl. release-cfg,
workspace tests, backend foundation, migrations, IPC permissions) all succeeded, and the
preflight cumulative range gate covers the whole release range without cargo. The batch-2 commit
carries `GATE-WAIVER: user 2026-12-19 "同意 G3 改为核对 CI 结果"`.

## Release assets and notes

- Artifacts: `.local/releases/v<version>/MyPikPak_<version>_x64-setup.exe`,
  `.local/releases/v<version>/notes.md`, `.local/releases/v<version>/release.json`, and
  `.local/releases/SHA256SUMS.txt` (`<sha256> *v<version>/<installer>`).
- Notes are generated from the exact version section of `CHANGELOG.zh-CN.md` and
  `CHANGELOG.md`, Chinese first: beta has the `**预发布版。**` / `**Pre-release.**` status lines and the
  fixed `---` separator; stable omits the status lines. The published body must match.
- The installer and `SHA256SUMS.txt` are attached to the GitHub release; beta releases are
  published as prereleases.

## Local checks

Run the policy tests without building, installing packages, or touching the network:

```text
node --test tools/ci/*.test.mjs
```

The policy module is `tools/ci/release-policy.mjs`; the CLI used by the workflow is
`tools/ci/release.mjs` (`preflight`, `select-ci`, `prepare-artifacts`, `publish`). There is no
skip flag for gates, scans, or policy checks.

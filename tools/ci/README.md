# CI (GitHub Actions)

The Windows CI workflow is `.github/workflows/ci.yml`; the shared setup composite is
`.github/actions/setup/action.yml`, the shared UI browser composite is
`.github/actions/ui-browser/action.yml` and the single packaging entry point is
`.github/actions/package/action.yml`. Contract tests live in
`tools/ci/ci-contract.test.mjs` and run with `node --test tools/ci/*.test.mjs` (no new
npm dependencies; Node 24 built-ins only).

## Triggers and branch rules

- `pull_request`: the base SHA is the merge-base of `origin/<base ref>` and `HEAD`
  (`git merge-base origin/$GITHUB_BASE_REF HEAD`).
- `push` to `master` and `int/**`: the default base SHA is the pushed `github.event.before`.
  For a brand-new branch (all-zero `before`) it falls back to
  `git merge-base origin/master HEAD`.
- `workflow_call`: requires the string input `base`. Release callers pass the prior
  release tag commit as `base` (the prior release tag, not HEAD; the commit before
  the release being built). `tools/ci/ci-base.mjs` prints the resolved SHA and the
  `plan` job exposes it as `base_sha` for all lanes and `fast`.
- `workflow_dispatch`: a reusable workflow called from a manually dispatched release
  workflow receives `event_name=workflow_dispatch`, not `workflow_call`. It declares
  the same required string input `base`, and `tools/ci/ci-base.mjs` requires and
  validates that explicit 40-character SHA in this case too. Pass the prior release
  tag commit, not HEAD.

The workflow is read-only (`permissions: contents: read`), checks out with full
history (`fetch-depth: 0`, `persist-credentials: false`), and uses no secrets.
Only the `plan` job adds `actions: read` so it can inspect earlier runs.
Branch protection should require the final `ci-required` check.

## Performance budgets

`.github/workflows/perf.yml` runs every `#[ignore = "perf: ..."]` test in release profile at
19:47 UTC and on manual dispatch. It is separate from `ci.yml` because the release flow
verifies that workflow's exact job set. Budgets come from `crates/core/tests/support/budget.rs`
(three times the local limit on GitHub). `every_ignored_test_says_who_runs_it` in
`backend_foundation` fails when an ignored test has no `perf: `, `tool: ` or `manual: ` reason
or when a perf test asserts no `budget()`. `tools/ci/perf-lane.mjs` takes the list from the
sources and fails when one of them did not run and pass.

## CI tiers (CD1 and CD2, CIR-01..CIR-04)

The `plan` and `fast` jobs run on every trigger. A nightly run at 18:17 UTC checks the full
suite against the nearest reachable release tag before HEAD. Manual and reusable
runs always use the supplied base and the full suite.

A **release-meta** change is a diff whose only changes are `README*.md` / `CHANGELOG*.md`
files, or version sources whose normalised base and head contents are equal
(`Cargo.toml`, workspace member versions in `Cargo.lock`,
`crates/desktop/tauri.conf.json`, `ui/package.json`, `ui/package-lock.json`). On
`pull_request`, a diff with only release-meta changes uses the `docs` tier (Plan and Fast
gates only); version plus code stays `full`.

## Lanes, evidence and reuse (CRU-01..CRU-11, CSP-01..CSP-09)

On a `push` to `master` or `int/**`, `tools/ci/ci-reuse.mjs` decides five
independent lanes: `unit`, `visual`, `e2e`, `rust`, `app`. `plan` and `fast` always run
and are not lanes.

- **Evidence:** the plan searches up to 30 recent runs of `ci.yml` in this
  repository on `master` or `int/**` (events `push` and `schedule`) whose
  `head_sha` is an ancestor of HEAD (excluding the current run). Runs are ordered
  by `run_started_at`. The newest ended result for each lane decides: if it failed
  or timed out, the lane runs again until it passes, even when only docs changed.
  `skipped`, `cancelled` and unfinished jobs are not evidence and the search
  continues. `e2e` evidence needs exactly `E2E shard 1..8` from a full run.
  `rust` evidence checks the aggregator job name `Rust full`, so older runs still count.
- **Reuse:** a lane is skipped only when nothing it depends on changed between
  its evidence commit and HEAD. Plan scripts (`ci-tier.mjs`, `ci-base.mjs`,
  `ci-config.mjs`, `ci-reuse.mjs`, `github-runs.mjs`, `release-policy.mjs`,
  `e2e-last-failed.mjs`, `rust-parts.mjs`, `e2e-shards.mjs`) are not `ci-tools`
  files and make every lane run. `tools/ci/e2e-durations.json` only moves files
  between shards and triggers no lane.
- **Pictures (`visual`):** `UI visual` runs in its own job and uploads
  `ui-visual-<attempt>` (`.shots`). On a push its base (`visualBase`) is the
  commit of its last success, or the nearest release tag when no evidence exists.
- **Last-failed reruns:** on attempt 2 and later, each E2E shard downloads its
  own artifact from the previous attempt (`continue-on-error: true`) and runs
  `tools/ci/e2e-last-failed.mjs`. It reads `.last-run.json` from either the
  nested `playwright/.last-run.json` layout (two-path artifact upload) or the
  flat root layout (single-path artifact upload). Only when `.last-run.json` says
  `status: "failed"` with a non-empty `failedTests` string array does it copy
  the file and print `--last-failed`; otherwise the full shard runs.
- **Fallbacks:** `schedule`, `workflow_dispatch` and `workflow_call` never reuse
  and run `unit`, `visual`, `e2e`, `rust` in full with no `app`. If GitHub cannot
  be read or git fails, every lane runs and the reason is logged.

Packaging runs only when `package=true` (CIR-03, PR-4):
`event` is `push` or `pull_request`, the tier is not `docs` or `duplicate`, and at
least one packaging-sensitive file changes beyond version fields. Packaging-sensitive
paths are `Cargo.toml`, `Cargo.lock`,
`crates/desktop/{Cargo.toml,build.rs,tauri.conf.json,tauri.release.conf.json,installer/**}`,
`scripts/build-release.ps1`, `scripts/vendor-libmpv.ps1`, `tools/check-release-fake.ps1`,
and `.github/actions/setup/**`. Schedule, `workflow_dispatch`, `workflow_call`,
duplicate and docs runs never package. The `plan` job exposes the `package` output;
the `app` job runs only when `needs.plan.outputs.package == 'true'`.

| Changes on PR or push | Additional jobs after plan and fast |
| --- | --- |
| Integration push already at the fetched master SHA | None. This duplicate cannot authorize a release |
| Only release-meta files (README/CHANGELOG or version-only changes) | None (docs tier) |
| Only release tooling plus release-meta: `.github/workflows/release.yml`, `.github/actions/package/**`, `tools/ci/e2e-durations.json`, `tools/ci/**` except the plan scripts, `scripts/bump-version.mjs` | None (ci-tools tier) |
| Local duplicate finder or trash views, individual UI unit tests and E2E specs | Scoped UI (`ui` tier); packaging only if a packaging-sensitive path changed |
| Everything else, including shared UI, test helpers, workflows and backend code | Full UI and Rust; packaging only when a packaging-sensitive path changed beyond version fields |

Scoped UI keeps the normal UI checks with the smoke set, control-size matrix,
affected view specs and changed E2E specs. Playwright runs one worker per shard
(`--workers=1`) to prevent first-paint contention and retain all failure traces.
For full runs, `tools/ci/e2e-shards.mjs <n> <N>` assigns spec files across 8 shards
using measured durations from `tools/ci/e2e-durations.json` (longest file first into
the emptiest shard) and outputs an anchored regex filter instead of `--shard`.
Scoped runs use 1 shard (`E2E shard 1`) and pass the spec filter from
`node tools/ci/ci-tier.mjs specs` with no `--shard`. The `e2e_shards` output is
`8` for `full` and `1` otherwise; `e2e_shards_list` feeds the `fromJSON` matrix.
`tools/ci/e2e-shards.mjs --update <dir>` rewrites `tools/ci/e2e-durations.json`
from the downloaded `playwright-report-<n>.json` files of a full run.

## Jobs, timeouts and artifacts

- `plan` (name `Plan`, `ubuntu-latest`, timeout 15 min, no npm): Node 24 only,
  resolves the base SHA with `tools/ci/ci-base.mjs`, runs
  `node tools/ci/ci-tier.mjs plan $base`, writes `ci-plan.json`, exposes all
  lane flags, `e2e_shards`, `e2e_shards_list`, `e2e_scope`, `e2e_base`,
  `visual_base`, `package`, `tier`, `base_sha` and `rust_parts_list`, and
  uploads `ci-plan-<attempt>` on every event including `workflow_call`
  (retention 30 days, fail when missing). It is the only job with
  `actions: read` and `GH_TOKEN`.
- `fast` (name `Fast gates`, `windows-2025`, timeout 15 min, `needs: plan`):
  runs beside all lanes. It installs Node 24 and UI dependencies, then runs
  `node tools/guards/run-all.mjs --check --base $env:BASE_SHA`,
  `node --test tools/guards/*.test.mjs`, and `node --test tools/ci/*.test.mjs`.
- Full lanes run in parallel after `plan`, each with `timeout-minutes: 120`
  (120 min per job):
  - `ui-unit` (`UI unit`): Windows UI-only lane. It runs through the shared
    `.github/actions/ui-browser` composite (Node 24, npm ci, the DESIGN-UI-03
    reference font, Playwright Chromium) and does not use the shared setup action,
    so it installs no Rust, Tauri CLI or libmpv. It runs typecheck, unit tests,
    preview build and `npm --prefix ui run build`.
  - `ui-visual` (`UI visual`): Windows UI-only lane using
    `.github/actions/ui-browser`. It runs
    `node tools/visual/compare.mjs $env:VISUAL_BASE` (writes `.shots`) and
    uploads the `ui-visual-<attempt>` artifact (`.shots`) with `if: always()`,
    `include-hidden-files: true`, `if-no-files-found: ignore` and 14-day
    retention.
  - `e2e` (`E2E shard <n>`): matrix `strategy` with `fail-fast: false` and
    `shard: fromJSON(needs.plan.outputs.e2e_shards_list)`; each shard gets the
    same `.github/actions/ui-browser` composite, sets
    `PLAYWRIGHT_JSON_OUTPUT_NAME` to `dist/playwright-report-<n>.json`
    (Playwright counts it from `ui/`; a missing report fails the shard), and runs Playwright with
    `--workers=1 --reporter=dot,json <filter>`. Full runs get their filter from
    `node tools/ci/e2e-shards.mjs <n> $env:E2E_SHARDS`; scoped runs get it from
    `node tools/ci/ci-tier.mjs specs`. Each shard uploads `ui/dist/playwright`
    and `ui/dist/playwright-report-<n>.json` as
    `ui-e2e-<attempt>-shard-<n>` with `if: always()`,
    `include-hidden-files: true`, `if-no-files-found: ignore` and 14-day
    retention.
  - `ui` (name `UI full`): aggregator on `ubuntu-latest` that needs `plan`,
    `ui-unit`, `ui-visual` and `e2e`, runs with
    `if: always() && needs.plan.result == 'success'`, and has one `pwsh` step
    checking each of `ui-unit`, `ui-visual` and `e2e` against its planned value
    (run means `success`, reused means `skipped`, all passed via env).
  - `rust-lint` (`Rust lint`): shared setup (Rust 1.100.0, Tauri CLI 2.12.6,
    libmpv), `rust-lint` cache, builds the UI app bundle (`npm --prefix ui run build`),
    then runs `cargo fmt --all --check`,
    `cargo clippy --workspace --all-targets -- -D warnings`, and
    `cargo clippy -p mypikpak-desktop --lib --config profile.dev.debug-assertions=false -- -D warnings`.
    Builds without debug info (`CARGO_PROFILE_DEV_DEBUG: '0'`, `CARGO_PROFILE_TEST_DEBUG: '0'`).
  - `rust-tests` (`Rust tests <part>`): matrix `strategy` with `fail-fast: false`
    over `needs.plan.outputs.rust_parts_list` (`core`, `storage`, `provider`,
    `desktop`, defined once in `tools/ci/rust-parts.mjs`). Each part uses shared
    setup, its own cache (`rust-<part>`), builds the UI app bundle only in the
    `desktop` part (`if: matrix.part == 'desktop'`), resolves its `-p` flags via
    `node tools/ci/rust-parts.mjs args $env:PART`, and runs
    `cargo test @pkgArgs --no-fail-fast -- --show-output`. No duplicate
    `backend_foundation` or `ipc_permissions` step is run because the `desktop`
    part already runs them. Builds without debug info
    (`CARGO_PROFILE_DEV_DEBUG: '0'`, `CARGO_PROFILE_TEST_DEBUG: '0'`).
  - `rust` (name `Rust full`): aggregator on `ubuntu-latest` that needs `plan`,
    `rust-lint` and `rust-tests`, runs with
    `if: always() && needs.plan.result == 'success' && needs.plan.outputs.run_rust == 'true'`,
    and checks both `rust-lint` and `rust-tests` finished `success`. When the
    `rust` lane is reused, `Rust full` is `skipped`, so a reused run can never
    become release evidence.
  - `app`: runs only when `needs.plan.outputs.package == 'true'`; shared setup,
    Rust build cache (`app-release`), then `./.github/actions/package` (no
    `CARGO_PROFILE_*` overrides, no evidence file and no installer artifact upload).
- `ci-required`: runs with `if: always()` and depends on `plan`, `fast`, `ui`,
  `rust`, `app`; it exits non-zero unless every needed job matched its expected
  outcome. Any failure (including a skipped lane after `plan` fails) blocks the
  required check.

Uploaded artifacts are retained for 30 days for `ci-plan-<attempt>` and 14 days for
UI failure artifacts (`ui-visual-<attempt>` and `ui-e2e-<attempt>-shard-<n>`).
Only a successful full-tier run with `ci-plan` is eligible for release reuse.

Timing budget: running `plan` first (~1 min) lets `fast` (6 min), the 8 balanced
E2E shards (~11 min each, about 5223 s total), `ui-unit` (6 min), `ui-visual`
(1 min), `rust-lint` and the 4 `rust-tests` parts all run in parallel. The target
full run time is about 15 min (previously 48 min on run 52670985883).

## Shared setup composite

`./.github/actions/setup` is a composite action with **no inputs** and **no
secrets**, shared by the Rust and app lanes and release callers (after checkout):

1. Node 24 (`actions/setup-node`) with npm cache, then `npm --prefix ui ci`.
2. Pinned Rust toolchain **Rust 1.100.0** (matching local stable) with `rustfmt`
   and `clippy` components. The step installs the pinned toolchain even when
   another version is preinstalled, sets it as default, and verifies `rustc --version`
   matches the pin.
3. Pinned **Tauri CLI 2.12.6** (`cargo install tauri-cli --version =2.12.6 --locked
   --force`), cached in `~/.cargo/bin/cargo-tauri.exe` under a versioned cache key.
   A preinstalled `cargo-tauri` is checked against the pin and force-replaced when
   it differs; the final `cargo tauri --version` must match the pin.
4. libmpv DLL from the optional repository variable `MPV_ARCHIVE_URL` (not a secret),
   passed by the workflow via job env (`MPV_ARCHIVE_URL: ${{ vars.MPV_ARCHIVE_URL }}`)
   rather than read from `vars` inside the composite. The action downloads the
   archive to the runner temp directory and passes it to
   `scripts/vendor-libmpv.ps1 -Archive <file>`. The script verifies the pinned
   archive SHA-256 and the extracted `libmpv-2.dll` SHA-256 against
   `REGISTERED_DLL_SHA256`; a mismatch fails the job.

Every composite run step sets `$ErrorActionPreference = 'Stop'` and checks
`$LASTEXITCODE` after native commands so any failure stops the job immediately
(fail fast). If `MPV_ARCHIVE_URL` is unset, the action fetches the pinned LGPL build from zhongfly/mpv-winbuild. Mirrors must serve identical bytes.

## UI browser composite

`./.github/actions/ui-browser` is the single entry point for UI browser setup
used by `ui-unit`, `ui-visual` and every `e2e` shard job (no inputs, no
`vars.`/`secrets.`): Node 24 with npm cache on `ui/package-lock.json`,
`npm --prefix ui ci --no-audit --no-fund`, the DESIGN-UI-03 reference font
(`NotoSansSC-VF.ttf`, pinned URL and SHA-256 `D68BAFCB...964`, registered with
`AddFontResourceW`), and `npx --prefix ui playwright install chromium`. Every
step declares `shell: pwsh` and fails fast on `$LASTEXITCODE` (the font step
sets `$ErrorActionPreference = 'Stop'` and throws on checksum or registration
failure). No other job may install Playwright or the font directly.

## Package composite

`./.github/actions/package` is the single packaging entry point (no inputs, no
`vars.`/`secrets.`), used by the CI `app` job and by the release `package` job;
no workflow step outside the composite may call `scripts/build-release.ps1`. Its
steps build the UI app bundle (`npm --prefix ui run build`), build the Tauri
release installer through `scripts/build-release.ps1`, require exactly one NSIS
installer, and run `tools/check-release-fake.ps1` against both the installer and
`target/release/mypikpak-desktop.exe`. Every step declares `shell: pwsh` and fails
fast on `$LASTEXITCODE`.

## Rust cache

`Swatinem/rust-cache@v2` caches the Cargo registry/git checkouts and `target/`
for `rust-lint`, each `rust-tests` part and `app` immediately after the shared
setup step. Separate keys prevent target eviction: `rust-lint`, `rust-<part>`
(`rust-core`, `rust-storage`, `rust-provider`, `rust-desktop`) and `app-release`.
The release package job also uses `app-release` and saves it on master releases.
`cache-on-failure: false` keeps failed builds from writing entries, and
`save-if: ${{ github.event_name == 'push' && github.ref == 'refs/heads/master' }}`
means only pushes to `master` save the CI cache; PRs and release `workflow_call`
runs only restore it. Top-level `CARGO_INCREMENTAL: '0'` disables incremental
Rust artifacts so the cached `target/` directories stay small. Test and lint jobs
set `CARGO_PROFILE_DEV_DEBUG: '0'` and `CARGO_PROFILE_TEST_DEBUG: '0'`. The
`app` job, the package composite and `release.yml` keep the release profile
untouched.

## Environment

- Repository variable (Settings -> Variables): `MPV_ARCHIVE_URL`, passed into the
  `rust-lint`, `rust-tests`, `app` and release package jobs via workflow env.
- Workflow/job env: `CI=true` (the Tauri CLI reads `CI` as its `--ci` flag and accepts
  only `true`/`false`), top-level `CARGO_INCREMENTAL='0'`, `BASE_SHA` (resolved base
  SHA passed to the foundation gates), `VISUAL_BASE` (base SHA passed to visual
  compare), `MYPIKPAK_PREVIEW_PORT=5173` for Playwright.
- `INPUT_BASE`/`PR_BASE_REF`/`PUSH_BEFORE` feed `tools/ci/ci-base.mjs`.
- No GitHub secrets are referenced by the workflow, the setup action or the package action.

## Gate changes require user approval

Edits to gates, guard invocation, baselines/allowlists, hooks, or CI commands that
can skip a gate require explicit **user approval** first (AGENTS.md GATE red line).
Never bypass gates (`--no-verify`, `commit -n`, hook path overrides). Any
baseline/allowlist increase must carry a `GATE-WAIVER: user <date> "<words>"`
commit trailer quoting the user's exact approval; this workflow does not provide
any skip switch.

## Local verification

```powershell
node --test tools/ci/*.test.mjs
node tools/ci/ci-config.mjs
```

`ci-contract.test.mjs` asserts the triggers, required `base` input and manual
`workflow_dispatch` handling, read-only permissions, full fetch, timeouts, job
commands, setup/package pins, preinstalled-version enforcement, fail-fast native error
checks, artifacts (including hidden `.shots`, `ci-plan` and Playwright JSON reports),
the package condition, the release workflow shape, and the `ci-required` failure
behaviour, and proves that malformed workflow/setup/package configs are rejected.

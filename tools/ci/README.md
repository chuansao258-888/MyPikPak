# CI (GitHub Actions)

The Windows CI workflow is `.github/workflows/ci.yml`; the shared setup composite is
`.github/actions/setup/action.yml`. Contract tests live in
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
  `fast` job exposes it as `base_sha` for the full lanes.
- `workflow_dispatch`: a reusable workflow called from a manually dispatched release
  workflow receives `event_name=workflow_dispatch`, not `workflow_call`. It declares
  the same required string input `base`, and `tools/ci/ci-base.mjs` requires and
  validates that explicit 40-character SHA in this case too. Pass the prior release
  tag commit, not HEAD.

The workflow is read-only (`permissions: contents: read`), checks out with full
history (`fetch-depth: 0`, `persist-credentials: false`), and uses no secrets.
Branch protection should require the final `ci-required` check.

## CI tiers (CD1 and CD2)

Fast gates run on every trigger. A nightly run at 18:17 UTC checks the full
suite against the nearest reachable release tag before HEAD. Every master push
with a version manifest change since that tag runs the full suite against
the same release base, including follow-up fixes. Manual and reusable
runs always use the supplied base and the full suite.

| Changes on PR or push | Additional jobs after fast |
| --- | --- |
| Integration push already at the fetched master SHA | None. This duplicate cannot authorize a release |
| Only root README or CHANGELOG files | None |
| Local duplicate finder or trash views, individual UI unit tests and E2E specs | Scoped UI. On master also run Rust and Windows packaging |
| Everything else, including shared UI, test helpers, workflows and backend code | All full jobs |

Scoped UI keeps the normal UI checks with the smoke set, control-size matrix,
affected view specs and changed E2E specs. The full suite stays in a single
Playwright invocation with one worker to prevent first-paint contention and
retain all failure traces. The aggregate check rejects any unexpected job
outcome, including a skipped required job or unknown tier.

## Jobs, timeouts and artifacts

- `fast` (target **3 min**, timeout 15 min): Node 24 + `npm ci`, resolves the base
  SHA, runs `node tools/guards/run-all.mjs --check --base SHA`,
  `node --test tools/guards/*.test.mjs`, and `node --test tools/ci/*.test.mjs`.
  It is Node-only so it does not pay Rust/Tauri setup cost. Its 3 min target keeps
  change-scoped feedback fast; full lanes have a 120 min timeout per job.
- Full lanes run in parallel after `fast`, each with `timeout-minutes: 120`
  (120 min per job):
  - `ui`: UI-only lane. It sets up Node 24 directly and does not use the shared
    setup action, so it installs no Rust, Tauri CLI or libmpv. It runs typecheck,
    unit tests, preview build, full Playwright suite (all specs, including the smoke
    set and the `cons-r16` control-size matrix), then
    `node tools/visual/compare.mjs $BASE_SHA` (the visual lane writes `.shots`).
    Uploads failure artifacts (`ui/dist/playwright` traces and `.shots`) with
    `if: always()`, `include-hidden-files: true` and paths restricted to those two
    locations so the hidden `.shots` directory is uploaded without pulling in other
    hidden files.
  - `rust`: shared setup (Rust 1.100.0, Tauri CLI 2.12.6, libmpv), then builds the UI app bundle
    (`npm --prefix ui run build`) so the Tauri desktop crate has `ui/dist/app` for
    its tests, then `cargo fmt --all --check`,
    `cargo clippy --workspace --all-targets -- -D warnings`,
    `cargo clippy -p mypikpak-desktop --lib --config profile.dev.debug-assertions=false -- -D warnings`
    (release-cfg clippy, now run in `Rust full`),
    `cargo test --workspace --no-fail-fast`, and the explicit
    `backend_foundation` + `ipc_permissions` desktop gates.
  - `app`: shared setup, UI app build, Tauri release installer build through
    `scripts/build-release.ps1`, fake-symbol scan of the installer and release
    exe via `tools/check-release-fake.ps1`, and installer artifact upload.
- `ci-required`: runs with `if: always()` and depends on `fast`, `ui`, `rust`,
  `app`; it exits non-zero unless every needed job succeeded. Any failure
  (including a skipped lane after `fast` fails) blocks the required check.

Uploaded artifacts are retained for 14 days. UI failure artifacts cover Playwright
traces and `.shots`; the Windows installer artifact
`windows-installer-<attempt>` contains the scanned NSIS installer from
`target/release/bundle/nsis/*-setup.exe` and `ci-evidence.json`. The evidence
binds the checkout SHA, comparison base, tier, installer filename and SHA-256.
Only a successful full run is eligible for release reuse.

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

## Rust cache

`Swatinem/rust-cache@v2` caches the Cargo registry/git checkouts and `target/`
for the `rust` and `app` jobs immediately after the shared setup step. The two
jobs use separate keys (`rust-full` for the dev-profile `Rust full` lane and
`app-release` for the release-profile Windows app build) so their targets never
evict each other. `cache-on-failure: false` keeps failed builds from writing
entries, and `save-if: ${{ github.event_name == 'push' && github.ref == 'refs/heads/master' }}`
means only pushes to `master` save the cache; PRs and release `workflow_call`
runs only restore it, keeping usage under the 10 GB repository cache limit.
Top-level `CARGO_INCREMENTAL: '0'` disables incremental Rust artifacts so the
cached `target/` directories stay small. Release-cfg clippy
(`cargo clippy -p mypikpak-desktop --lib --config profile.dev.debug-assertions=false -- -D warnings`)
now runs in `Rust full` directly after `Rust clippy`.

New dependency: `Swatinem/rust-cache@v2` (no Rust cache existed before), pinned to
a major version like the other actions (`actions/checkout@v4`,
`actions/setup-node@v4`, `actions/upload-artifact@v4`).

## Environment

- Repository variable (Settings → Variables): `MPV_ARCHIVE_URL`, passed into the
  `rust` and `app` jobs via job env.
- Workflow/job env: `CI=true` (the Tauri CLI reads `CI` as its `--ci` flag and accepts
  only `true`/`false`), top-level `CARGO_INCREMENTAL='0'`, `BASE_SHA` (resolved base
  SHA passed to the visual compare), `MYPIKPAK_PREVIEW_PORT=5173` for Playwright.
- `INPUT_BASE`/`PR_BASE_REF`/`PUSH_BEFORE` feed `tools/ci/ci-base.mjs`.
- No GitHub secrets are referenced by the workflow or the setup action.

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
commands, setup pins, preinstalled-version enforcement, fail-fast native error
checks, artifacts (including hidden `.shots`), and the `ci-required` failure
behaviour, and proves that malformed workflow/setup configs are rejected.

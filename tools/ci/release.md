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
| `visual_evidence` | Confirms every visual change has inspected 1440×900 and 980×720 screenshots |
| `live_checks_confirmed` | Stable only: the user explicitly confirmed every live-check item on the beta |
| `no_open_issues` | Stable only: no open user-reported issue against the beta |

The version is bumped before dispatch (`Cargo.toml`, `Cargo.lock`,
`crates/desktop/tauri.conf.json`, `ui/package.json`, `ui/package-lock.json` when present, and both
changelogs). The workflow never bumps or commits versions and never reuses a tag.

## Protected environments

Create two GitHub environments in repository settings:

- `beta` — required reviewers (repository owner), deployment branches limited to `master`.
- `stable` — required reviewers (repository owner), deployment branches limited to `master`.

The `publish` job uses `environment.name = inputs.channel`, so the matching environment's explicit
owner approval is required before any tag is pushed or release is published. The owner checks the
policy evidence while approving:

- `no_p1` and `visual_evidence` are true for both channels.
- Beta notes contain a bilingual live-check list (`### Live checks` and `### 待实测清单`).
- Stable dispatch has `live_checks_confirmed` and `no_open_issues` true, and the stable promotion
  check passes: the version promotes the latest same-core beta tag, only version fields (and
  workspace versions in `Cargo.lock`, plus `ui/package-lock.json` version fields) differ since that
  beta, and only the two changelog files may change as release notes.

## Pipeline

1. **preflight** (Windows, read permissions): checks `refs/heads/master`, full-history checkout,
   version consistency, bilingual changelog sections, live checks for beta, prior tag existence and
   ancestry, target version not tagged locally or on `origin`, stable promotion rules, and dispatch
   attestations. Outputs the exact tested commit, tag, and prior-tag commit SHA.
2. **ci**: calls `./.github/workflows/ci.yml` with `base: <prior-tag commit SHA>` (a string input)
   so the CI lane scopes its checks to the release range.
3. **build** (Windows, read permissions): runs the mandatory foundation gates
   `node tools/guards/run-all.mjs --merge --base <SHA>`, builds the UI app
   (`npm --prefix ui run build`), runs `scripts/build-release.ps1`, scans the installer with
   `tools/check-release-fake.ps1`, prepares `.local/releases/v<version>/` with the installer,
   `notes.md`, `release.json`, and `.local/releases/SHA256SUMS.txt`, then uploads the release
   artifacts.
4. **publish** (Windows, `contents: write`, protected `beta`/`stable` environment): downloads the
   artifacts, re-verifies policy, metadata, installer SHA-256, and notes, tags the exact tested
   commit (`git tag v<version> <commit>`), pushes only that tag, creates the GitHub release with
   `gh release create` (with `--prerelease` for beta and `--verify-tag`), and reads the release
   back to verify the tag, prerelease flag, draft state, and bilingual body.

The shared `./.github/actions/setup` composite action is used with no inputs and installs Node,
Rust, npm, Tauri, and libmpv in every job that needs them. Workflow permissions are `contents: read`
at the top level; only the `publish` job requests `contents: write`. Dispatch inputs reach scripts
through environment variables, never through shell interpolation.

## Release assets and notes

- Artifacts: `.local/releases/v<version>/MyPikPak_<version>_x64-setup.exe`,
  `.local/releases/v<version>/notes.md`, `.local/releases/v<version>/release.json`, and
  `.local/releases/SHA256SUMS.txt` (`<sha256> *v<version>/<installer>`).
- Notes are generated from the exact version section of `CHANGELOG.md` and
  `CHANGELOG.zh-CN.md`: beta has the `**Pre-release.**` / `**预发布版。**` status lines and the
  fixed `---` separator; stable omits the status lines. The published body must match.
- The installer and `SHA256SUMS.txt` are attached to the GitHub release; beta releases are
  published as prereleases.

## Local checks

Run the policy tests without building, installing packages, or touching the network:

```text
node --test tools/ci/release.test.mjs
```

The policy module is `tools/ci/release-policy.mjs`; the CLI used by the workflow is
`tools/ci/release.mjs` (`preflight`, `prepare-artifacts`, `publish`). There is no skip flag for
gates, scans, or policy checks.

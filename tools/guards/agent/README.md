# Agent hook integrity (AH4)
## Commands
- Bootstrap (repo root): `pwsh -File tools/install-agent-hooks.ps1` runs `tools/install-hooks.ps1`, `node tools/guards/agent/install.mjs --install`, then `node tools/guards/agent/check-integrity.mjs`.
- Verify only (read-only, fail closed): `node tools/guards/agent/check-integrity.mjs`.
- Snapshot/copied entry: add `--entry <ABS>` to `check-integrity.mjs` and `install.mjs` (default entry: sibling `tools/guards/agent/hook.mjs`).
- Agent configs check: `node tools/guards/agent/install.mjs --check --entry <ABS>`.
## Checks
- Hooks dir from `git rev-parse --git-path hooks`; reject `core.hooksPath` redirects and symlinked hooks.
- `pre-commit`, `commit-msg`, `pre-merge-commit` must exist, be executable (POSIX), and match `tools/guards/hooks/*` (LF-normalized).
- `install.mjs --check` validates `.claude/settings.json`, `.qwen/settings.json`, `.qoder/settings.json`, `.codex/hooks.json`, `.gemini/settings.json` (`node <ABSOLUTE_HOOK> pre|post`; preserves existing entries; no active/global config changes).
## Lifecycle, trust, limits
- `pre` runs before a write and blocks on failure; `post` runs after the write and never undoes or rolls back writes.
- Installers preserve existing settings; trust local configs yourself; Codex needs `/hooks` approval.
- Command parsing checks the exact `node <ABS> pre|post` shape, not shell wrappers/quoting.
- Checks cover only the cwd checkout; separate worktrees need their own bootstrap/check; checks don't run hooks, prove trust, or enforce `post`.

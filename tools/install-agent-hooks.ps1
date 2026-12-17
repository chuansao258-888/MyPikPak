$ErrorActionPreference = 'Stop'
& (Join-Path $PSScriptRoot 'install-hooks.ps1')
if ($LASTEXITCODE) { exit $LASTEXITCODE }
node tools/guards/agent/install.mjs --install
if ($LASTEXITCODE) { exit $LASTEXITCODE }
node tools/guards/agent/check-integrity.mjs
exit $LASTEXITCODE

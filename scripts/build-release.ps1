<#
.SYNOPSIS
    Verifies the vendored libmpv-2.dll and runs the Tauri release build.
.DESCRIPTION
    Checks that third_party/mpv/libmpv-2.dll exists and matches
    REGISTERED_DLL_SHA256 in crates/desktop/src/platform/mpv/lib.rs, then
    invokes `cargo tauri build --config crates/desktop/tauri.release.conf.json`
    with any extra arguments forwarded.
#>
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$ExtraArgs
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$LibRsPath = Join-Path $RepoRoot 'crates/desktop/src/platform/mpv/lib.rs'

if (-not (Test-Path -LiteralPath $LibRsPath -PathType Leaf)) {
    throw "Loader source not found: $LibRsPath"
}

$libRsContent = Get-Content -LiteralPath $LibRsPath -Raw -Encoding UTF8
$dllNameMatch = [regex]::Match($libRsContent, 'pub\s+const\s+DLL_FILENAME\s*:\s*&str\s*=\s*"([^"]+)"\s*;')
if (-not $dllNameMatch.Success) {
    throw "Failed to parse DLL_FILENAME from $LibRsPath"
}
$DllFilename = $dllNameMatch.Groups[1].Value

$shaMatch = [regex]::Match($libRsContent, 'pub\s+const\s+REGISTERED_DLL_SHA256\s*:\s*&str\s*=\s*"([0-9a-fA-F]{64})"\s*;')
if (-not $shaMatch.Success) {
    throw "Failed to parse REGISTERED_DLL_SHA256 from $LibRsPath"
}
$RegisteredDllSha256 = $shaMatch.Groups[1].Value.ToLowerInvariant()

$VendoredDll = Join-Path $RepoRoot ("third_party/mpv/$DllFilename")
if (-not (Test-Path -LiteralPath $VendoredDll -PathType Leaf)) {
    throw "Vendored $DllFilename not found at $VendoredDll. Run scripts/vendor-libmpv.ps1 -Archive <path> first."
}

$actualDllSha256 = (Get-FileHash -LiteralPath $VendoredDll -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "Vendored DLL SHA-256: $actualDllSha256 (registered: $RegisteredDllSha256)"
if ($actualDllSha256 -ne $RegisteredDllSha256) {
    throw "Vendored $DllFilename SHA-256 mismatch: got $actualDllSha256, expected $RegisteredDllSha256"
}

$WorkspaceCargoPath = Join-Path $RepoRoot 'Cargo.toml'
if (-not (Test-Path -LiteralPath $WorkspaceCargoPath -PathType Leaf)) {
    throw "Workspace Cargo.toml not found: $WorkspaceCargoPath"
}
$workspaceCargoContent = Get-Content -LiteralPath $WorkspaceCargoPath -Raw -Encoding UTF8
$versionMatch = [regex]::Match($workspaceCargoContent, '(?ms)^\[workspace\.package\]\s.*?^version\s*=\s*"([^"]+)"')
if (-not $versionMatch.Success) {
    throw "Failed to parse [workspace.package] version from $WorkspaceCargoPath"
}
$WorkspaceVersion = $versionMatch.Groups[1].Value

Push-Location $RepoRoot
try {
    & cargo build --release -p mypikpak-cli --locked
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to build mypikpak-cli (exit code $LASTEXITCODE)"
    }

    $CliExe = Join-Path $RepoRoot 'target/release/mypikpak.exe'
    if (-not (Test-Path -LiteralPath $CliExe -PathType Leaf)) {
        throw "CLI binary not found at $CliExe"
    }

    $cliVersionOut = (& $CliExe --version | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to query CLI version from $CliExe (exit code $LASTEXITCODE)"
    }
    $expectedCliVersion = "mypikpak $WorkspaceVersion"
    if ($cliVersionOut -ne $expectedCliVersion) {
        throw "CLI version mismatch: got '$cliVersionOut', expected '$expectedCliVersion'"
    }

    & cargo tauri build --config crates/desktop/tauri.release.conf.json @ExtraArgs
    exit $LASTEXITCODE
}
finally {
    Pop-Location
}

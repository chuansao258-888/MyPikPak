# CD4 runs only on an ephemeral Windows runner with no publishing credentials.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_EVENT_NAME -ne 'workflow_dispatch') {
    throw 'Installer smoke requires a GitHub-hosted Windows release job'
}

$dir = Join-Path $env:RUNNER_TEMP ("mypikpak-" + [guid]::NewGuid().ToString('N'))
$exe = Join-Path $dir 'mypikpak-desktop.exe'
$dll = Join-Path $dir 'libmpv-2.dll'
$uninstaller = Join-Path $dir 'uninstall.exe'
$candidate = (Resolve-Path -LiteralPath (Join-Path 'target/release/bundle/nsis' $env:RELEASE_INSTALLER)).Path
$old = Join-Path $env:RUNNER_TEMP 'previous-beta.exe'

# Fetch by immutable asset ID. Reject a missing or mismatched GitHub SHA-256 before execution.
$upgrade = $env:PREVIOUS_TAG -match '^v\d+\.\d+\.\d+-beta\.\d+$'
if ($upgrade) {
    $api = "repos/$env:GITHUB_REPOSITORY/releases"
    $release = gh api "$api/tags/$env:PREVIOUS_TAG" | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $release.draft -or !$release.prerelease) { throw 'Previous beta unavailable' }
    $name = "MyPikPak_$($env:PREVIOUS_TAG.Substring(1))_x64-setup.exe"
    $assets = @($release.assets | Where-Object name -CEQ $name)
    if ($assets.Count -ne 1 -or $assets[0].digest -notmatch '^sha256:[0-9a-f]{64}$') {
        throw 'Previous beta has no unique hashed installer'
    }
    gh api "$api/assets/$($assets[0].id)" -H 'Accept: application/octet-stream' > $old
    if ($LASTEXITCODE -ne 0 -or "sha256:$((Get-FileHash $old -Algorithm SHA256).Hash)" -ne $assets[0].digest) {
        throw 'Previous beta digest mismatch'
    }
}
Remove-Item Env:GH_TOKEN -ErrorAction SilentlyContinue

function Invoke-SilentInstaller([string]$File, [string]$Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -WindowStyle Hidden -PassThru
    if (!$process.WaitForExit(120000)) {
        $process.Kill($true)
        throw "Installer timed out $File"
    }
    if ($process.ExitCode -ne 0) { throw "Installer exited $($process.ExitCode) $File" }
}

function Install-Candidate {
    Invoke-SilentInstaller $candidate "/S /D=$dir"
    if ((Get-FileHash $dll).Hash -ne (Get-FileHash 'third_party/mpv/libmpv-2.dll').Hash) {
        throw 'Installed libmpv differs from the pinned DLL'
    }
    powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-release-fake.ps1 -Path $exe | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Installed binary failed fake scan' }
    return (Get-FileHash $exe).Hash
}

function Uninstall-Candidate {
    # Keep NSIS in-process so completion is observable instead of waiting on a detached copy.
    Invoke-SilentInstaller $uninstaller "/S _?=$dir"
    if ((Test-Path $exe) -or (Test-Path $dll)) { throw 'Uninstall left application files behind' }
}

Write-Host 'CD4 fresh install'
$fresh = Install-Candidate
Uninstall-Candidate
if ($upgrade) {
    Write-Host "CD4 Upgrade from $env:PREVIOUS_TAG"
    Invoke-SilentInstaller $old "/S /D=$dir"
    if (!(Test-Path $exe -PathType Leaf) -or !(Test-Path $dll -PathType Leaf)) { throw 'Previous beta install failed' }
    if ((Install-Candidate) -ne $fresh) { throw 'Upgrade differs from a fresh installation' }
    Uninstall-Candidate
}

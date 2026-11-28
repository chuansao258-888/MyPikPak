<#
.SYNOPSIS
    Vendors the pinned LGPL libmpv-2.dll into third_party/mpv/libmpv-2.dll.
.DESCRIPTION
    Verifies the pinned 7z archive SHA-256, extracts only libmpv-2.dll using
    Windows bsdtar into a temporary directory, verifies the extracted DLL's
    SHA-256 against REGISTERED_DLL_SHA256 in crates/desktop/src/platform/mpv/lib.rs,
    and copies it to third_party/mpv/libmpv-2.dll. Never overwrites on mismatch.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)]
    [string]$Archive
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

$PinnedArchiveSha256 = '9fbf5d6df03b914fa211f884685cf072b989840c0084f9dddcd33164de8e03f0'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$LibRsPath = Join-Path $RepoRoot 'crates/desktop/src/platform/mpv/lib.rs'
$DestDir = Join-Path $RepoRoot 'third_party/mpv'

if (-not (Test-Path -LiteralPath $Archive -PathType Leaf)) {
    throw "Archive not found: $Archive"
}
$ArchiveFullPath = (Resolve-Path -LiteralPath $Archive).Path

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

$actualArchiveSha256 = (Get-FileHash -LiteralPath $ArchiveFullPath -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host "Archive SHA-256: $actualArchiveSha256 (expected: $PinnedArchiveSha256)"
if ($actualArchiveSha256 -ne $PinnedArchiveSha256) {
    throw "Archive SHA-256 mismatch: got $actualArchiveSha256, expected $PinnedArchiveSha256"
}

$Bsdtar = Join-Path $env:SystemRoot 'System32\tar.exe'
if (-not (Test-Path -LiteralPath $Bsdtar -PathType Leaf)) {
    throw "Windows bsdtar not found at $Bsdtar"
}

$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("mypikpak-vendor-mpv-" + [System.Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $TempDir -Force | Out-Null

try {
    & $Bsdtar -xf $ArchiveFullPath -C $TempDir $DllFilename
    if ($LASTEXITCODE -ne 0) {
        throw "tar extraction failed with exit code $LASTEXITCODE"
    }

    $ExtractedDll = Join-Path $TempDir $DllFilename
    if (-not (Test-Path -LiteralPath $ExtractedDll -PathType Leaf)) {
        throw "Extracted $DllFilename not found in $TempDir"
    }

    $actualDllSha256 = (Get-FileHash -LiteralPath $ExtractedDll -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host "DLL SHA-256:     $actualDllSha256 (registered: $RegisteredDllSha256)"
    if ($actualDllSha256 -ne $RegisteredDllSha256) {
        throw "DLL SHA-256 mismatch: got $actualDllSha256, expected $RegisteredDllSha256 (from REGISTERED_DLL_SHA256)"
    }

    if (-not (Test-Path -LiteralPath $DestDir -PathType Container)) {
        New-Item -ItemType Directory -Path $DestDir -Force | Out-Null
    }
    $DestDll = Join-Path $DestDir $DllFilename
    Copy-Item -LiteralPath $ExtractedDll -Destination $DestDll -Force
    Write-Host "Vendored $DllFilename -> $DestDll"
}
finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}

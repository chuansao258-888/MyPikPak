<#
.SYNOPSIS
Proves the release binary contains no fake-provider code or strings (DESIGN-PREF-29).

.DESCRIPTION
Source-level half of the evidence: crates/desktop/tests/release_has_no_fake.rs.
This is the binary-content half referenced by crates/desktop/Cargo.toml: it scans the
linked release executable for the same markers the test guards in source, in both ASCII
and UTF-16LE, because a Windows binary can carry either.

.PARAMETER Path
Release executable(s) to scan. Defaults to target/release/mypikpak-desktop.exe
and target/release/mypikpak.exe.

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-release-fake.ps1

.EXAMPLE
powershell -NoProfile -ExecutionPolicy Bypass -File tools/check-release-fake.ps1 `
  -Path .local/releases/v0.6.9-beta.1/MyPikPak_0.6.9-beta.1_x64-setup.exe
#>
[CmdletBinding()]
param(
  [string[]]$Path = @(
    "target/release/mypikpak-desktop.exe",
    "target/release/mypikpak.exe"
  )
)

$ErrorActionPreference = "Stop"

# Keep in sync with MARKERS in crates/desktop/tests/release_has_no_fake.rs.
$markers = @(
  "mypikpak_provider_fake",
  "MYPIKPAK_FAKE",
  "development_state",
  "FakeAuth",
  "FakePhotoSources",
  "DEMO-"
)

function Count-Occurrences([string]$Haystack, [string]$Needle) {
  $count = 0
  $index = $Haystack.IndexOf($Needle, [System.StringComparison]::Ordinal)
  while ($index -ge 0) {
    $count++
    $index = $Haystack.IndexOf($Needle, $index + $Needle.Length, [System.StringComparison]::Ordinal)
  }
  return $count
}

$totalHits = 0
foreach ($target in $Path) {
  if (-not (Test-Path -LiteralPath $target)) {
    [Console]::Error.WriteLine("release binary not found: $target")
    exit 2
  }

  $resolved = (Resolve-Path -LiteralPath $target).Path
  $bytes = [System.IO.File]::ReadAllBytes($resolved)
  Write-Host ("scanning {0} ({1} bytes)" -f $resolved, $bytes.Length)

  $ascii = [System.Text.Encoding]::ASCII.GetString($bytes)
  $wide = [System.Text.Encoding]::Unicode.GetString($bytes)

  $hits = 0
  foreach ($marker in $markers) {
    $asciiCount = Count-Occurrences $ascii $marker
    $wideCount = Count-Occurrences $wide $marker
    if ($asciiCount -gt 0 -or $wideCount -gt 0) {
      $hits++
      Write-Host ("FAIL  {0,-24} ascii={1} utf16le={2}" -f $marker, $asciiCount, $wideCount)
    }
    else {
      Write-Host ("clean {0,-24} ascii=0 utf16le=0" -f $marker)
    }
  }

  if ($hits -gt 0) {
    $totalHits += $hits
    [Console]::Error.WriteLine("FAIL: $hits fake marker(s) found in $resolved")
  }
  else {
    Write-Host "PASS: no fake markers in $resolved"
  }
}

if ($totalHits -gt 0) {
  exit 1
}

exit 0

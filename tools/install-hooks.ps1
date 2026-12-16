$ErrorActionPreference = 'Stop'

$topRaw = & git rev-parse --show-toplevel 2>$null
if ($LASTEXITCODE -ne 0 -or -not $topRaw) {
    throw 'install-hooks.ps1 must be run inside a git repository'
}
$top = ($topRaw | Out-String).Trim()

$commonRaw = & git rev-parse --git-common-dir 2>$null
if ($LASTEXITCODE -ne 0 -or -not $commonRaw) {
    throw 'Could not resolve git common directory'
}
$common = ($commonRaw | Out-String).Trim()
if (-not [System.IO.Path]::IsPathRooted($common)) {
    $common = Join-Path $top $common
}
$commonDir = [System.IO.Path]::GetFullPath($common)
$hooksDir = Join-Path $commonDir 'hooks'
$sourceDir = Join-Path $PSScriptRoot 'guards/hooks'

New-Item -ItemType Directory -Force -Path $hooksDir | Out-Null

$hookNames = @('pre-commit', 'commit-msg', 'pre-merge-commit')
foreach ($name in $hookNames) {
    $src = Join-Path $sourceDir $name
    if (-not (Test-Path -LiteralPath $src)) {
        throw "Hook template missing: $src"
    }
    $dst = Join-Path $hooksDir $name
    $content = [System.IO.File]::ReadAllText($src)
    $content = $content -replace "`r`n", "`n"
    [System.IO.File]::WriteAllText($dst, $content, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "Installed $name -> $dst"
}

Write-Host "Hooks installed into $hooksDir"

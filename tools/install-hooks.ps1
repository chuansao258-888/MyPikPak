$ErrorActionPreference = 'Stop'

$commonRaw = & git rev-parse --path-format=absolute --git-common-dir 2>$null
if ($LASTEXITCODE -ne 0 -or -not $commonRaw) {
    $commonRaw = & git rev-parse --git-common-dir 2>$null
    if ($LASTEXITCODE -ne 0 -or -not $commonRaw) {
        throw 'install-hooks.ps1 must be run inside a git repository'
    }
    $common = ($commonRaw | Out-String).Trim()
    if (-not [System.IO.Path]::IsPathRooted($common)) {
        $common = Join-Path (Get-Location).Path $common
    }
} else {
    $common = ($commonRaw | Out-String).Trim()
}
$commonDir = [System.IO.Path]::GetFullPath($common)
$hooksDir = Join-Path $commonDir 'hooks'
$sourceDir = Join-Path $PSScriptRoot 'guards/hooks'

New-Item -ItemType Directory -Force -Path $hooksDir | Out-Null

function Get-GitSh {
    $commands = @('sh.exe', 'sh')
    foreach ($name in $commands) {
        $cmd = Get-Command $name -ErrorAction SilentlyContinue
        if ($cmd -and $cmd.Source) { return $cmd.Source }
    }
    $gitCmd = Get-Command git -ErrorAction SilentlyContinue
    if ($gitCmd -and $gitCmd.Source) {
        $gitRoot = Split-Path (Split-Path $gitCmd.Source -Parent) -Parent
        foreach ($rel in @('bin\sh.exe', 'usr\bin\sh.exe', 'bin\bash.exe', 'usr\bin\bash.exe')) {
            $candidate = Join-Path $gitRoot $rel
            if (Test-Path -LiteralPath $candidate) { return $candidate }
        }
    }
    return $null
}

function Set-HookExecutable([string]$path) {
    $posix = $path -replace '\\', '/'
    $sh = Get-GitSh
    if ($sh) {
        & $sh -c "chmod +x `"$posix`""
        if ($LASTEXITCODE -ne 0) { throw "chmod +x failed for $path" }
        & $sh -c "test -x `"$posix`""
        if ($LASTEXITCODE -ne 0) { throw "hook is not executable: $path" }
        return
    }
    if ($env:OS -eq 'Windows_NT') {
        throw "Git sh.exe not found; cannot verify executable hook mode for $path"
    }
    & chmod +x $path
    if ($LASTEXITCODE -ne 0) { throw "chmod +x failed for $path" }
}

function Get-BackupPath([string]$path) {
    $candidate = "$path.backup"
    if (-not (Test-Path -LiteralPath $candidate)) { return $candidate }
    for ($i = 1; $i -lt 1000; $i++) {
        $numbered = "$path.backup.$i"
        if (-not (Test-Path -LiteralPath $numbered)) { return $numbered }
    }
    throw "Could not allocate a backup path for $path"
}

$hookNames = @('pre-commit', 'commit-msg', 'pre-merge-commit')
foreach ($name in $hookNames) {
    $src = Join-Path $sourceDir $name
    if (-not (Test-Path -LiteralPath $src)) {
        throw "Hook template missing: $src"
    }
    $dst = Join-Path $hooksDir $name
    $content = [System.IO.File]::ReadAllText($src)
    $content = $content -replace "`r`n", "`n"
    if (Test-Path -LiteralPath $dst) {
        $existing = [System.IO.File]::ReadAllText($dst)
        if ($existing -ne $content) {
            $backup = Get-BackupPath $dst
            Copy-Item -LiteralPath $dst -Destination $backup -Force
            Write-Host "Backed up existing $name -> $backup"
        }
    }
    [System.IO.File]::WriteAllText($dst, $content, (New-Object System.Text.UTF8Encoding($false)))
    Set-HookExecutable $dst
    Write-Host "Installed $name -> $dst"
}

Write-Host "Hooks installed into $hooksDir"

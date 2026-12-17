# Exercise a native Windows launch with an isolated profile and a disposable Git fixture.
param(
    [string]$Executable = (Join-Path $PSScriptRoot '..\target\release\gittsu.exe'),
    [ValidateRange(1, 100000)][int]$Files = 500,
    [ValidateRange(500, 60000)][int]$DelayMs = 3500,
    [switch]$LiveChanges,
    [switch]$Hidden
)
$ErrorActionPreference = 'Stop'
$binary = (Resolve-Path -LiteralPath $Executable).Path
$parent = [IO.Path]::GetFullPath([IO.Path]::GetTempPath()).TrimEnd('\')
$name = 'gittsu-smoke-' + [Guid]::NewGuid().ToString('N')
$root = (New-Item -ItemType Directory -Path (Join-Path $parent $name)).FullName
$previousHome = $env:GITTSU_SMOKE_HOME
$previousHidden = $env:GITTSU_SMOKE_HIDDEN
$previousLog = $env:RUST_LOG
try {
    $env:GITTSU_SMOKE_HOME = $root
    $fixture = (New-Item -ItemType Directory -Path (Join-Path $root 'sample checkout')).FullName
    git -C $fixture init --quiet -b main
    if ($LASTEXITCODE -ne 0) { throw 'Could not initialize disposable fixture' }
    for ($i = 0; $i -lt $Files; ++$i) {
        [IO.File]::WriteAllText((Join-Path $fixture "$i.txt"), "sample $i")
    }
    $log = Join-Path $root 'startup.log'
    $recent = Join-Path $root 'gittsu\recent_repositories.txt'
    if ($LiveChanges) { $env:RUST_LOG = 'info,gittsu_git=debug' }
    $launch = @{}
    $env:GITTSU_SMOKE_HIDDEN = $null
    if ($Hidden) {
        $launch.WindowStyle = 'Hidden'
        $env:GITTSU_SMOKE_HIDDEN = '1'
        Write-Output 'Hidden launch checks repository acceptance. Visible frame timing is unavailable.'
    }
    $process = Start-Process -FilePath $binary -ArgumentList @('--smoke-exit-ms', $DelayMs, ('"' + $fixture + '"')) @launch -RedirectStandardOutput $log -PassThru
    $null = $process.Handle
    if ($LiveChanges) {
        # Wait for the first accepted snapshot before editing a new file externally.
        $ready = [Diagnostics.Stopwatch]::StartNew()
        while (-not (Test-Path -LiteralPath $recent) -and $ready.ElapsedMilliseconds -lt $DelayMs) {
            if ($process.WaitForExit(25)) { break }
        }
        if (-not $process.HasExited -and (Test-Path -LiteralPath $recent)) {
            $edit = Join-Path $fixture 'external.txt'
            for ($i = 0; $i -lt 50; ++$i) {
                [IO.File]::WriteAllText($edit, "edit $i")
            }
        }
    }
    if ($DelayMs -ge 3000 -and -not $process.WaitForExit([int]($DelayMs / 2))) {
        $process.Refresh()
        $cpuBefore = $process.TotalProcessorTime
        $interval = [Diagnostics.Stopwatch]::StartNew()
        if (-not $process.WaitForExit(1000)) {
            $process.Refresh()
            $elapsed = $interval.Elapsed.TotalMilliseconds
            $cpuMs = ($process.TotalProcessorTime - $cpuBefore).TotalMilliseconds
            Write-Output ('Sample after launch measured {0:N1} MiB working set, {1:N1} ms CPU over {2:N0} ms' -f ($process.WorkingSet64 / 1MB), $cpuMs, $elapsed)
        }
    }
    if (-not $process.WaitForExit($DelayMs + 30000)) {
        $process.Kill()
        $process.WaitForExit()
        throw 'Native application did not exit on its smoke timer'
    }
    if ($process.ExitCode -ne 0) {
        if (Test-Path -LiteralPath $log) {
            Get-Content -LiteralPath $log | ForEach-Object { Write-Output $_ }
        }
        throw "Native smoke failed with code $($process.ExitCode)"
    }
    if (-not (Test-Path -LiteralPath $recent) -or [IO.File]::ReadAllText($recent).Trim() -ne $fixture) {
        throw 'The disposable repository did not load into the isolated profile'
    }
    if ($LiveChanges) {
        $lines = @(Get-Content -LiteralPath $log | Where-Object { $_ -match 'loaded read-only repository snapshot' })
        $plain = ($lines -join "`n") -replace '\x1b\[[0-9;]*m', ''
        $expected = $Files + 1
        if ($plain -notmatch "changed_files=$expected\b") {
            throw "The external edit was not detected during the smoke run. Observed snapshots $plain"
        }
        Write-Output "Observed $($lines.Count) snapshots including startup after 50 external edits."
    }
    Get-Content -LiteralPath $log | Select-String -Pattern 'first repository snapshot accepted|first (workspace|repository) frame callback' | ForEach-Object { $_.Line }
    Write-Output "Windows smoke passed with $Files untracked files and an isolated profile."
} finally {
    $env:GITTSU_SMOKE_HIDDEN = $previousHidden
    $env:GITTSU_SMOKE_HOME = $previousHome
    $env:RUST_LOG = $previousLog
    $resolved = (Resolve-Path -LiteralPath $root).Path
    if ([IO.Path]::GetDirectoryName($resolved) -eq $parent -and [IO.Path]::GetFileName($resolved) -eq $name) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}

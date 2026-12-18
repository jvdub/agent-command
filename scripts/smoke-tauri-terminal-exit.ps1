[CmdletBinding()]
param([Parameter(Mandatory)][string]$Binary)

$ErrorActionPreference = 'Stop'
$profile = Join-Path ([IO.Path]::GetTempPath()) "agentic terminal exit $([guid]::NewGuid())"
$previousProfile = $env:AGENTIC_COMMAND_SMOKE_PROFILE
$previousSmoke = $env:AGENTIC_COMMAND_TERMINAL_EXIT_SMOKE
$process = $null
$ownedPids = @()

function Test-ProcessRunning([int]$ProcessId) {
    if ($IsLinux) {
        $stat = Get-Content -Raw -LiteralPath "/proc/$ProcessId/stat" -ErrorAction SilentlyContinue
        return $stat -and $stat -match '^\d+ \(.*\) [^ZX] '
    }
    return $null -ne (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue)
}

try {
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $profile
    $env:AGENTIC_COMMAND_TERMINAL_EXIT_SMOKE = '1'
    $app = (Resolve-Path -LiteralPath $Binary).Path
    $startOptions = @{ PassThru = $true }
    if ($IsWindows) { $startOptions.WindowStyle = 'Hidden' }
    $process = Start-Process -FilePath $app @startOptions
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    $pidFile = Join-Path $profile 'terminal-exit-pids'
    $smokeError = Join-Path $profile 'terminal-exit-error'
    while ($ownedPids.Count -eq 0) {
        $reported = Get-Content -Raw -LiteralPath $pidFile -ErrorAction SilentlyContinue
        if ($reported -match '^\d+,\d+$') {
            $ownedPids = $reported -split ',' | ForEach-Object { [int]$_ }
        } elseif (Test-Path -LiteralPath $smokeError) {
            throw (Get-Content -Raw -LiteralPath $smokeError)
        } elseif ($process.HasExited -or [DateTime]::UtcNow -ge $deadline) {
            throw 'The app did not report the shell and child IDs in time'
        } else {
            Start-Sleep -Milliseconds 100
        }
    }
    foreach ($processId in $ownedPids) {
        if (-not (Test-ProcessRunning $processId)) { throw "Process $processId never reached the close check (shell and child: $ownedPids)" }
    }
    [IO.File]::WriteAllText((Join-Path $profile 'terminal-exit-ack'), 'close')
    # Allow for bounded Managed Run shutdown plus slow hosted WebView/PTY teardown.
    if (-not $process.WaitForExit(30000)) {
        $log = Join-Path $profile 'agentic-command.log'
        if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 20 | Write-Output }
        throw 'The window closed but the app did not exit in time'
    }
    if ($process.ExitCode -ne 0) { throw "App exited with code $($process.ExitCode)" }
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    while ($ownedPids | Where-Object { Test-ProcessRunning $_ }) {
        if ([DateTime]::UtcNow -ge $deadline) { throw "Processes survived window close: $ownedPids" }
        Start-Sleep -Milliseconds 100
    }
    Write-Output 'Closing the Tauri window stopped the shell and its child'
}
finally {
    if ($process -and -not $process.HasExited) {
        $process.Kill($true)
        $null = $process.WaitForExit(5000)
    }
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $previousProfile
    $env:AGENTIC_COMMAND_TERMINAL_EXIT_SMOKE = $previousSmoke
}

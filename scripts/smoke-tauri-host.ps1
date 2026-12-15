[CmdletBinding(DefaultParameterSetName = 'Binary')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Binary')][string]$Binary,
    [Parameter(ParameterSetName = 'Binary')][switch]$Stream,
    [Parameter(Mandatory, ParameterSetName = 'Dev')][switch]$Dev
)

$ErrorActionPreference = 'Stop'
$profile = Join-Path ([IO.Path]::GetTempPath()) "agentic tauri $([guid]::NewGuid())"
$previousProfile = $env:AGENTIC_COMMAND_SMOKE_PROFILE
$previousStream = $env:AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE
$env:AGENTIC_COMMAND_SMOKE_PROFILE = $profile
$env:AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE = if ($Stream) { '1' } else { $null }
$process = $null
$startOptions = @{ PassThru = $true }
if ($IsWindows) { $startOptions.WindowStyle = 'Hidden' }
try {
    if ($Dev) {
        $arguments = @('-NoProfile', '-Command', 'npm run tauri:dev')
        $process = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList $arguments @startOptions
        $deadline = [DateTime]::UtcNow.AddMinutes(12)
    } else {
        $app = (Resolve-Path -LiteralPath $Binary).Path
        $process = Start-Process -FilePath $app @startOptions
        $deadline = [DateTime]::UtcNow.AddSeconds($(if ($Stream) { 45 } else { 30 }))
    }
    $markerName = if ($Stream) { 'terminal-stream-ready' } else { 'webview-ready' }
    $marker = Join-Path $profile $markerName
    while ((Get-Content -Raw -LiteralPath $marker -ErrorAction SilentlyContinue) -ne "ready`n") {
        if ($Stream) {
            $failure = Get-Content -Raw -LiteralPath (Join-Path $profile 'terminal-stream-error') -ErrorAction SilentlyContinue
            if ($failure) { throw $failure }
        }
        if ($process.HasExited) { throw "Tauri exited with code $($process.ExitCode) before writing $markerName" }
        if ([DateTime]::UtcNow -ge $deadline) { throw "Terminal WebView did not write $markerName" }
        Start-Sleep -Milliseconds 200
    }
    if ($Stream -and (Get-Content -Raw -LiteralPath (Join-Path $profile 'terminal-opened-url')) -ne "https://example.test/terminal-guide`n") {
        throw 'Expected one approved native opener request'
    }
    Write-Output "Terminal WebView wrote $markerName in the isolated profile"
}
finally {
    if ($process -and -not $process.HasExited) {
        $process.Kill($true)
        $null = $process.WaitForExit(5000)
    }
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $previousProfile
    $env:AGENTIC_COMMAND_TERMINAL_STREAM_SMOKE = $previousStream
}

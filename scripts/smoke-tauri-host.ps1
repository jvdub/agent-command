[CmdletBinding(DefaultParameterSetName = 'Binary')]
param(
    [Parameter(Mandatory, ParameterSetName = 'Binary')][string]$Binary,
    [Parameter(Mandatory, ParameterSetName = 'Dev')][switch]$Dev
)

$ErrorActionPreference = 'Stop'
$profile = Join-Path ([IO.Path]::GetTempPath()) "agentic tauri $([guid]::NewGuid())"
$previousProfile = $env:AGENTIC_COMMAND_SMOKE_PROFILE
$env:AGENTIC_COMMAND_SMOKE_PROFILE = $profile
$process = $null
try {
    if ($Dev) {
        $arguments = @('-NoProfile', '-Command', 'npm run tauri:dev')
        $process = Start-Process -FilePath (Get-Process -Id $PID).Path -ArgumentList $arguments -PassThru
        $deadline = [DateTime]::UtcNow.AddMinutes(12)
    } else {
        $app = (Resolve-Path -LiteralPath $Binary).Path
        $process = Start-Process -FilePath $app -PassThru
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
    }
    $marker = Join-Path $profile 'webview-ready'
    while (-not (Test-Path -LiteralPath $marker)) {
        if ($process.HasExited) { throw "Tauri exited with code $($process.ExitCode)" }
        if ([DateTime]::UtcNow -ge $deadline) { throw 'Terminal WebView did not report native health' }
        Start-Sleep -Milliseconds 200
    }
    if ((Get-Content -Raw -LiteralPath $marker).Trim() -ne 'ready') {
        throw 'Unexpected health marker contents'
    }
    Write-Output 'Terminal WebView reached native health in the isolated profile'
}
finally {
    if ($process -and -not $process.HasExited) {
        $process.Kill($true)
        $null = $process.WaitForExit(5000)
    }
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $previousProfile
}

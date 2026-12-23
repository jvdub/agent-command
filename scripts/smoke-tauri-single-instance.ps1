[CmdletBinding()]
param([Parameter(Mandatory)][string]$Binary)

$ErrorActionPreference = 'Stop'
$application = (Resolve-Path -LiteralPath $Binary).Path
$profile = Join-Path ([IO.Path]::GetTempPath()) "agentic single instance $([guid]::NewGuid())"
$previousProfile = $env:AGENTIC_COMMAND_SMOKE_PROFILE
$previousSmoke = $env:AGENTIC_COMMAND_SINGLE_INSTANCE_SMOKE
$first = $null
$second = $null
$options = @{ PassThru = $true }
if ($IsWindows) { $options.WindowStyle = 'Hidden' }

function Wait-SmokeMarker([string]$Name, $Process) {
    $marker = Join-Path $profile $Name
    $deadline = [DateTime]::UtcNow.AddSeconds(20)
    while ((Get-Content -Raw -LiteralPath $marker -ErrorAction SilentlyContinue) -ne "ready`n") {
        if ($Process.HasExited) { throw "Original window exited with $($Process.ExitCode) before $Name" }
        if ([DateTime]::UtcNow -ge $deadline) { throw "Timed out waiting for $Name" }
        Start-Sleep -Milliseconds 100
    }
}

try {
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $profile
    $env:AGENTIC_COMMAND_SINGLE_INSTANCE_SMOKE = '1'
    $first = Start-Process -FilePath $application @options
    Wait-SmokeMarker 'webview-ready' $first
    $second = Start-Process -FilePath $application @options
    if (-not $second.WaitForExit(10000) -or $second.ExitCode -ne 0) { throw 'Duplicate instance did not exit normally' }
    Wait-SmokeMarker 'window-activated' $first
    Write-Output 'The second launch restored the existing Tauri window and exited'
}
finally {
    foreach ($process in @($second, $first)) {
        if ($process -and -not $process.HasExited) {
            $process.Kill($true)
            $null = $process.WaitForExit(5000)
        }
    }
    $env:AGENTIC_COMMAND_SMOKE_PROFILE = $previousProfile
    $env:AGENTIC_COMMAND_SINGLE_INSTANCE_SMOKE = $previousSmoke
}

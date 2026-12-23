[CmdletBinding()]
param([Parameter(Mandatory)][string]$PackageDirectory)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or -not $env:RUNNER_TEMP) {
    throw 'Run this installer lifecycle check on a disposable GitHub Actions runner.'
}
$packages = @(Get-ChildItem -LiteralPath $PackageDirectory -Filter '*-setup.exe' -File)
if ($packages.Count -ne 1) { throw 'Expected exactly one NSIS installer.' }
$defaultBinary = Join-Path $env:LOCALAPPDATA 'Agentic Command/agentic-command.exe'
if (Test-Path -LiteralPath $defaultBinary) { throw 'The runner already has Agentic Command installed.' }

$install = Join-Path $env:RUNNER_TEMP ('agentic-installed-' + [Guid]::NewGuid().ToString('N'))
$binary = Join-Path $install 'agentic-command.exe'
$uninstaller = Join-Path $install 'uninstall.exe'
function Get-InstallRegistration {
    $roots = @(
        'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
        'HKCU:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'
    )
    foreach ($root in $roots) {
        Get-ChildItem -LiteralPath $root -ErrorAction SilentlyContinue | ForEach-Object {
            $entry = Get-ItemProperty -LiteralPath $_.PSPath
            if ($entry.UninstallString -and $entry.UninstallString.Trim('"') -eq $uninstaller) {
                $entry
            }
        }
    }
}

function Get-InstallShortcuts {
    $startMenu = [Environment]::GetFolderPath('Programs')
    $shell = New-Object -ComObject WScript.Shell
    Get-ChildItem -LiteralPath $startMenu -Filter '*.lnk' -Recurse -File | ForEach-Object {
        if ($shell.CreateShortcut($_.FullName).TargetPath -eq $binary) { $_ }
    }
}

Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber | Format-List
Get-FileHash -LiteralPath $packages[0].FullName

$shortcuts = @()
try {
    # NSIS consumes the entire suffix following /D= without quotes. It must come last.
    $setup = Start-Process -FilePath $packages[0].FullName -ArgumentList "/S /D=$install" -WindowStyle Hidden -Wait -PassThru
    if ($setup.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $binary -PathType Leaf)) {
        throw "NSIS install failed. Exit code $($setup.ExitCode)."
    }
    $registration = @(Get-InstallRegistration)
    $shortcuts = @(Get-InstallShortcuts)
    if ($registration.Count -ne 1) { throw 'Expected an uninstall registration for the installed test package.' }
    if ($shortcuts.Count -lt 1) { throw 'Expected a Start Menu shortcut targeting the installed test executable.' }
    & "$PSScriptRoot/smoke-tauri-host.ps1" -Binary $binary
    & "$PSScriptRoot/smoke-tauri-host.ps1" -Binary $binary

    # Keep the production lifecycle gate separate from hosted CDP availability.
    # Only the explicit readiness-proven infrastructure code permits a partial
    # hosted record. All editor, save, and application startup failures fail CI.
    $previousNativePreference = $PSNativeCommandUseErrorActionPreference
    $PSNativeCommandUseErrorActionPreference = $false
    try {
        node scripts/smoke-installed-editor.mjs $binary
        $editorExit = $LASTEXITCODE
    } finally {
        $PSNativeCommandUseErrorActionPreference = $previousNativePreference
    }
    if ($editorExit -eq 77) {
        $limitation = 'Hosted WebView2 rendered the application but did not expose its debugging endpoint; editor and interactive benchmark remain unverified on this runner. Physical Windows verification is recorded separately.'
        Write-Warning $limitation
        Set-Content -Encoding utf8 install-logs/interactive-unavailable.txt $limitation
    } elseif ($editorExit -ne 0) {
        throw 'Installed editor check failed.'
    } else {
        $env:AGENTIC_BENCHMARK_OUTPUT = "install-logs/benchmark.json"
        try {
            node scripts/benchmark-desktop-terminal.mjs $binary 3 --tauri-only
            if ($LASTEXITCODE -ne 0) { throw 'Installed terminal benchmark failed.' }
        } finally {
            Remove-Item Env:AGENTIC_BENCHMARK_OUTPUT -ErrorAction SilentlyContinue
        }
    }
    node scripts/smoke-installed-profile.mjs $binary
    if ($LASTEXITCODE -ne 0) { throw 'Installed profile isolation check failed.' }
} finally {
    if (Test-Path -LiteralPath $uninstaller -PathType Leaf) {
        $removal = Start-Process -FilePath $uninstaller -ArgumentList '/S' -WindowStyle Hidden -Wait -PassThru
        if ($removal.ExitCode -ne 0) { throw "NSIS uninstall failed. Exit code $($removal.ExitCode)." }
    }
    if (Test-Path -LiteralPath $binary) { throw 'The installed executable remains after uninstall.' }
    if (@(Get-InstallRegistration).Count -ne 0) { throw 'The uninstall registration remains after uninstall.' }
    foreach ($shortcut in $shortcuts) {
        if (Test-Path -LiteralPath $shortcut.FullName) { throw 'The installed Start Menu shortcut remains after uninstall.' }
    }
}
if (Test-Path -LiteralPath (Join-Path $env:APPDATA 'com.jvdub.agentic-command.tauri')) {
    Write-Output 'Tauri profile retained after uninstall.'
}
Write-Output 'NSIS installed, launched twice, and removed the application, uninstall registration and Start Menu shortcuts.'

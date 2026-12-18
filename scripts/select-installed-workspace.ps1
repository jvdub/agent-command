param(
    [Parameter(Mandatory)][int]$AppPid,
    [Parameter(Mandatory)][string]$Folder
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$condition = [Windows.Automation.AndCondition]::new(
    [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ProcessIdProperty, $AppPid),
    [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'Open workspace'))
$deadline = [DateTime]::UtcNow.AddSeconds(10)
do {
    $dialog = [Windows.Automation.AutomationElement]::RootElement.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
    if ($dialog) { break }
    Start-Sleep -Milliseconds 100
} while ([DateTime]::UtcNow -lt $deadline)
if (-not $dialog) { throw 'The application folder chooser did not appear.' }

function Find-DialogControl([string]$Id) {
    $property = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::AutomationIdProperty, $Id)
    $found = $dialog.FindFirst([Windows.Automation.TreeScope]::Descendants, $property)
    if (-not $found) { throw "The folder chooser did not expose control $Id." }
    $found
}

for ($attempt = 0; $attempt -lt 3; $attempt++) {
    try {
        $field = Find-DialogControl '1152'
        $confirm = Find-DialogControl '1'
        $field.SetFocus()
        $field.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($Folder)
        $confirm.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
        Start-Sleep -Milliseconds 350
        $dialog = [Windows.Automation.AutomationElement]::RootElement.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
        if (-not $dialog) { return }
    } catch [Windows.Automation.ElementNotAvailableException] {
        return
    }
}
throw 'The application folder chooser did not close after selecting the fixture.'

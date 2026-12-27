# Run on the interactive desktop after setup, before starting or resuming a photo.
# Only reads the app's accessibility tree. Does not modify any project files.
param([int]$TimeoutSeconds = 1800)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$apps = @(Get-Process Darkroom | Where-Object { $_.MainWindowHandle -ne 0 })
if ($apps.Count -ne 1) { throw 'Open one Darkroom window and wait for setup to finish.' }
$window = [Windows.Automation.AutomationElement]::FromHandle($apps[0].MainWindowHandle)
function Read-Text([string]$id) {
    $match = New-Object Windows.Automation.PropertyCondition(
        [Windows.Automation.AutomationElement]::AutomationIdProperty, $id)
    $element = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $match)
    if (!$element) { return '' }
    return $element.Current.Name
}
$idle = Read-Text 'HardwareStatus'
if (!$idle.StartsWith('Available on this PC')) { throw "Expected idle hardware summary. Found '$idle'." }
Write-Output "Ready. Process a photograph with denoising enabled. $idle"
$end = [DateTime]::UtcNow.AddSeconds($TimeoutSeconds)
$seen = $false
while ([DateTime]::UtcNow -lt $end) {
    $footer = Read-Text 'HardwareStatus'
    if (!$seen -and $footer.StartsWith('Denoising on ')) {
        $seen = $true
        Write-Output $footer
    }
    if ($seen -and (Read-Text 'Activity').StartsWith('Finished in ')) {
        # Re-read after completion to avoid comparing a sample from the previous stage.
        $final = Read-Text 'HardwareStatus'
        if ($final -cne $idle) { throw "Stale hardware status after processing. Found '$final'." }
        Write-Output "PASS. Idle hardware summary restored. $final"
        return
    }
    Start-Sleep -Milliseconds 300
}
throw "Timed out waiting for denoising and completion. Last footer was '$footer'."

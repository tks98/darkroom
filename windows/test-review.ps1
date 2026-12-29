# Run on an interactive test desktop with one imported, unprocessed project.
# Leave the app in front during the check. Escape cancels the test exclusion.
param([ValidateRange(12, 1000000)][int]$Count = 1500)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
if (-not ('ReviewWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ReviewWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
}
'@
}
$apps = @(Get-Process Darkroom | Where-Object { $_.MainWindowHandle -ne 0 })
if ($apps.Count -ne 1) { throw 'Open one Darkroom window and import the test exposures.' }
$app = $apps[0]
$handle = $app.MainWindowHandle
[void][ReviewWindow]::SetForegroundWindow($handle)
$window = [Windows.Automation.AutomationElement]::FromHandle($handle)

function Wait-Control([string]$Id) {
    $match = [Windows.Automation.PropertyCondition]::new(
        [Windows.Automation.AutomationElement]::AutomationIdProperty, $Id)
    $limit = [DateTime]::UtcNow.AddMinutes(3)
    do {
        $element = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $match)
        if ($element -and $element.Current.IsEnabled) { return $element }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $limit)
    throw "Missing enabled control $Id"
}

function Send-ReviewKey($Control, [string]$Key) {
    if ([ReviewWindow]::GetForegroundWindow() -ne $handle -or !$Control.Current.HasKeyboardFocus) {
        throw "Unexpected focus before $Key"
    }
    [System.Windows.Forms.SendKeys]::SendWait($Key)
    Start-Sleep -Milliseconds 300
}

function Check-Position([int]$Expected) {
    if ($range.Current.Value -ne $Expected) {
        throw "Expected exposure $Expected, got $($range.Current.Value)"
    }
    if ($slider.Current.Name -ne 'Exposure number' -or [string]::IsNullOrWhiteSpace($slider.Current.HelpText)) {
        throw "Missing exposure name or quality description at $Expected"
    }
}

$review = Wait-Control 'ReviewFrames'
$review.SetFocus()
$watch = [Diagnostics.Stopwatch]::StartNew()
Send-ReviewKey $review ' '
$slider = Wait-Control 'ReviewExposure'
$watch.Stop()
Start-Sleep -Milliseconds 500
$range = $slider.GetCurrentPattern([Windows.Automation.RangeValuePattern]::Pattern)
if ($range.Current.Maximum -ne $Count) { throw "Unexpected number of exposures $($range.Current.Maximum)" }
Check-Position 1
Send-ReviewKey $slider '{RIGHT}'
Check-Position 2
Send-ReviewKey $slider '{PGUP}'
Check-Position 12
Send-ReviewKey $slider '{PGDN}'
Check-Position 2
Send-ReviewKey $slider '{END}'
Check-Position $Count
Send-ReviewKey $slider '{TAB}'
$include = Wait-Control 'IncludeExposure'
if ($include.Current.Name -notlike "Include exposure $Count of $Count*" -or
    $include.Current.HelpText -ne $slider.Current.HelpText) {
    throw 'Inclusion control lost the selected exposure or its quality description.'
}
$toggle = $include.GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
$before = $toggle.Current.ToggleState
Send-ReviewKey $include ' '
if ($toggle.Current.ToggleState -eq $before) { throw 'Space did not change inclusion.' }
Send-ReviewKey $include '{ESC}'
$back = Wait-Control 'ReviewFrames'
Start-Sleep -Milliseconds 500
if (!$back.Current.HasKeyboardFocus) { throw 'Focus did not return to Review frames.' }
$app.Refresh()
Write-Output ('PASS. {0} exposures. Review available in {1:N2}s. App peak {2:N1} MiB.' -f
              $Count, $watch.Elapsed.TotalSeconds, ($app.PeakWorkingSet64 / 1MB))

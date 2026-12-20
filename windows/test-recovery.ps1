# Test the packaged helper with a small, compatible, local folder of real lights.
# A unique project is retained for inspection. No input or calibration files change.
param(
    [Parameter(Mandatory)][string]$Subs,
    [string]$Engine = "$env:LOCALAPPDATA\Darkroom Preview\engine\workspace.exe"
)
$ErrorActionPreference = "Stop"
$Engine = (Resolve-Path -LiteralPath $Engine).Path
$Subs = (Resolve-Path -LiteralPath $Subs).Path
$id = [guid]::NewGuid().ToString("N")
$work = Join-Path $env:TEMP "Darkroom recovery $id"
function Invoke-Session($request, [switch]$Reject) {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $Engine
    $start.Arguments = "--session"
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $start.RedirectStandardOutput = $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $proc = [Diagnostics.Process]::Start($start)
    try {
        $bytes = [Text.Encoding]::UTF8.GetBytes(($request | ConvertTo-Json -Compress))
        $proc.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
        $proc.StandardInput.Close()
        $errors = $proc.StandardError.ReadToEndAsync()
        $output = $proc.StandardOutput.ReadToEnd()
        $proc.WaitForExit()
        if ($Reject) {
            if (!$proc.ExitCode -or $errors.Result -notmatch 'changed|lock this project') {
                throw "Unexpected result for unsafe resume. $($errors.Result)"
            }
        } elseif ($proc.ExitCode) { throw $errors.Result }
        return $output
    } finally { $proc.Dispose() }
}
$summary = Invoke-Session @{subs=$Subs}
$scan = ($summary -split [char]10 | Where-Object { $_.StartsWith('@scan ') } | Select-Object -Last 1)
if (!$scan) { throw 'Missing scan' }
$data = $scan.Substring(6) | ConvertFrom-Json
if (!$data.digest) { throw 'Choose a single compatible group.' }
$request = @{subs=$Subs;work=$work;group=$data.group;digest=$data.digest;look=$data.look;
             separate=$false;mode='recommended';recovery_id=$id;resume=$false}
Write-Output "Testing in $work"
$null = Invoke-Session $request
$hash = (Get-FileHash "$work\final.tif").Hash
$stack = (Get-Item "$work\stack.fit").LastWriteTimeUtc
$request.resume = $true
$request.recovery_id = 'wrong'
$null = Invoke-Session $request -Reject
$request.recovery_id = $id
$lock = [IO.File]::Open("$work\.darkroom-lock",'Open','ReadWrite','None')
try { $null = Invoke-Session $request -Reject } finally { $lock.Dispose() }
Move-Item -LiteralPath "$work\final.tif" -Destination "$work\reference.tif"
$null = Invoke-Session $request
if ((Get-Item "$work\stack.fit").LastWriteTimeUtc -ne $stack) { throw 'Stack was rebuilt' }
if ((Get-FileHash "$work\final.tif").Hash -ne $hash) { throw 'Recovered TIFF differs' }
Write-Output 'Passed wrong ID, concurrent use, stack reuse and byte-identical TIFF recovery.'

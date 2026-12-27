# Test the packaged helper with a small, compatible, local folder of real lights.
# A unique project is retained for inspection. No input or calibration files change.
param(
    [Parameter(Mandatory)][string]$Subs,
    [string]$Engine = "$env:LOCALAPPDATA\Darkroom Preview\engine\workspace.exe",
    [switch]$ExcludeFirst
)
$ErrorActionPreference = "Stop"
$Engine = (Resolve-Path -LiteralPath $Engine).Path
$Subs = (Resolve-Path -LiteralPath $Subs).Path
$id = [guid]::NewGuid().ToString("N")
$work = Join-Path $env:TEMP "Darkroom recovery $id"
function Invoke-Session($request, [switch]$Reject, [switch]$Validate, [switch]$Preview) {
    $start = New-Object Diagnostics.ProcessStartInfo
    $start.FileName = $Engine
    $start.Arguments = if ($Validate) { "--validate-finals" } elseif ($Preview) { "--recovery-preview" } else { "--session" }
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
            if (!$proc.ExitCode -or (!$Validate -and $errors.Result -notmatch 'changed|lock this project|does not match')) {
                throw "Unexpected result for $($start.Arguments). $($errors.Result)"
            }
        } elseif ($proc.ExitCode) { throw $errors.Result }
        return $output
    } finally { $proc.Dispose() }
}
$summary = Invoke-Session @{subs=$Subs;scan_detail='summary'}
$scan = ($summary -split [char]10 | Where-Object { $_.StartsWith('@scan ') } | Select-Object -Last 1)
if (!$scan) { throw 'Missing scan' }
$data = $scan.Substring(6) | ConvertFrom-Json
if (!$data.digest) { throw 'Choose a single compatible group.' }
if ($data.frames.Count -or $data.previews.Count) { throw 'Summary scan included per-frame data.' }
$request = @{subs=$Subs;work=$work;group=$data.group;digest=$data.digest;look=$data.look;
             separate=$false;mode='recommended';recovery_id=$id;resume=$false}
if ($ExcludeFirst) {
    if ($data.count -lt 3) { throw 'Provide at least three lights for selection recovery.' }
    $review = Invoke-Session @{subs=$Subs;group=$data.group;digest=$data.digest;scan_detail='review'}
    $cards = (($review -split [char]10 | Where-Object { $_.StartsWith('@scan ') } | Select-Object -Last 1).Substring(6) | ConvertFrom-Json).cards
    if ($cards.Count -ne $data.count -or !$cards[0].jpeg) { throw 'Missing exposure previews.' }
    $request.excluded = @(0)
    $null = Invoke-Session $request -Reject
    if (Test-Path -LiteralPath $work) { throw 'Unreviewed exclusions created a project.' }
    $refresh = Invoke-Session @{subs=$Subs;group=$data.group;group_digest=$data.groupDigest;
                                excluded=$request.excluded;scan_detail='calibration'}
    $reviewed = ($refresh -split [char]10 | Where-Object { $_.StartsWith('@scan ') } | Select-Object -Last 1).Substring(6) | ConvertFrom-Json
    if (!$reviewed.digest -or $reviewed.digest -eq $data.digest -or $reviewed.groupDigest -ne $data.groupDigest) {
        throw 'The reviewed selection was not bound to the original group.'
    }
    $request.digest = $reviewed.digest
    Write-Output "Reviewed dark $($reviewed.dark), temperature difference $($reviewed.darkDelta) C"
}
Write-Output "Testing in $work"
$null = Invoke-Session $request
$hash = (Get-FileHash "$work\final.tif").Hash
$stack = (Get-Item "$work\stack.fit").LastWriteTimeUtc
$request.resume = $true
if ($ExcludeFirst) {
    $selection = (Get-Content -LiteralPath "$work\.darkroom-import.json" -Raw | ConvertFrom-Json).import
    if ($selection.files.Count -ne ($data.count - 1) -or $selection.excluded.Count -ne 1) {
        throw 'Unexpected exposure selection.'
    }
    if ($selection.digest -ne $request.digest -or
        ($reviewed.dark -and ([IO.Path]::GetFileName($selection.master.path) -ne $reviewed.dark -or !$selection.master.sha256)) -or
        (!$reviewed.dark -and $selection.master)) {
        throw 'The saved master does not match the reviewed calibration.'
    }
    $request.excluded = @(1)
    $null = Invoke-Session $request -Reject
    $request.excluded = @(0)
    Write-Output 'Rejected a changed frame selection with the same exposure count.'
}
$preview = Invoke-Session $request -Preview
if (!($preview -match '(?m)^@scan (.+)$') -or
    ($Matches[1] | ConvertFrom-Json).jpeg -cne [Convert]::ToBase64String([IO.File]::ReadAllBytes("$work\final.jpg"))) {
    throw 'Missing or changed recovery preview.'
}
$request.recovery_id = 'wrong'
$null = Invoke-Session $request -Preview -Reject
$null = Invoke-Session $request -Reject
$request.recovery_id = $id
$lock = [IO.File]::Open("$work\.darkroom-lock",'Open','ReadWrite','None')
try {
    $null = Invoke-Session $request -Preview -Reject
    $null = Invoke-Session $request -Reject
} finally { $lock.Dispose() }
Move-Item -LiteralPath "$work\final.tif" -Destination "$work\reference.tif"
$null = Invoke-Session $request
if ((Get-Item "$work\stack.fit").LastWriteTimeUtc -ne $stack) { throw 'Stack was rebuilt' }
if ((Get-FileHash "$work\final.tif").Hash -ne $hash) { throw 'Recovered TIFF differs' }
Write-Output 'Passed wrong ID, concurrent use, stack reuse and byte-identical TIFF recovery.'
# Keep the valid project untouched and truncate only a disposable copy.
$valid = Invoke-Session @{work=$work} -Validate
if (!($valid -match '(?m)^@scan (.+)$') -or ($Matches[1] | ConvertFrom-Json).valid -ne $true) {
    throw 'Completed project did not pass final file validation.'
}
$damaged = New-Item -ItemType Directory -Path "$work\damaged"
Copy-Item -LiteralPath "$work\final.jpg" -Destination $damaged.FullName
$source = [IO.File]::OpenRead("$work\final.tif")
try {
    $header = New-Object byte[] 128
    if ($source.Read($header, 0, $header.Length) -ne 128) { throw 'Missing TIFF header' }
    [IO.File]::WriteAllBytes((Join-Path $damaged.FullName "final.tif"), $header)
} finally { $source.Dispose() }
$null = Invoke-Session @{work=$damaged.FullName} -Validate -Reject
Write-Output 'Rejected a truncated TIFF alongside a valid JPEG.'

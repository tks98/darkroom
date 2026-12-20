# Exercise the packaged CUDA build both with and without NVIDIA provider DLLs.
param([Parameter(Mandatory)][string]$CudaBin, [Parameter(Mandatory)][string]$Stack,
      [Parameter(Mandatory)][string]$Config)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ("Darkroom-test-" + [guid]::NewGuid())
$original = $env:Path
try {
    foreach ($variant in 'cuda','missing') {
        $bin = Join-Path $root $variant
        $work = Join-Path $bin 'project'
        New-Item -Type Directory $work | Out-Null
        Copy-Item -LiteralPath $Stack -Destination "$work\stack.fit"
        foreach ($file in Get-ChildItem "$CudaBin\*.dll","$CudaBin\darkroom.exe") {
            if ($variant -eq 'missing' -and $file.Name -like 'onnxruntime_providers*') {continue}
            [IO.File]::Copy($file.FullName, "$bin\$($file.Name)")
        }
        if ($variant -eq 'missing') { $env:Path = "$env:SystemRoot\System32;$env:SystemRoot" }
        $doctor = & "$bin\darkroom.exe" doctor | Select-String 'onnx runtime'
        $stage = & "$bin\darkroom.exe" run --from bge --to bge --force --work $work --config $Config
        if ($LASTEXITCODE) { throw "Background extraction failed in $variant" }
        $backend = $stage | Select-String 'bge backend:'
        $doctor.Line
        $backend.Line
        $expected = if ($variant -eq 'cuda') { 'CUDA' } else { '(DirectML|CPU)' }
        if (!$doctor -or !$backend -or $doctor.Line -notmatch "$expected registered" -or
            $backend.Line -notmatch "backend: $expected") { throw "Incorrect provider in $variant" }
    }
} finally {
    $env:Path = $original
    if (Test-Path $root) {Remove-Item -LiteralPath $root -Recurse -Force}
}

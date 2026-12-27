# Build a per-user DirectML MSI. Requires Python 3, .NET 8 SDK, WiX 4 plus UI
# and Visual Studio 2022 Build Tools.
param([string]$RustTarget = "target", [string]$Wix = "wix", [string]$Version = "0.1.22",
      [string]$Python = "python")
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$dist = Join-Path $PWD "target\windows-preview"
$stage = Join-Path $dist ([guid]::NewGuid().ToString('N'))
$app = Join-Path $stage 'app'
$engine = Join-Path $app 'engine'
New-Item -Type Directory -Path $stage | Out-Null
$messages = Join-Path $stage 'cargo.jsonl'
# Wait for Cargo itself. Start-Process -Wait also waits for background
# processes started by the MSVC tools, even after the build has finished.
$build = [Diagnostics.ProcessStartInfo]::new('cargo', "build --release --locked --target-dir `"$RustTarget`" --bin darkroom --example workspace --message-format=json-render-diagnostics")
$build.WorkingDirectory = $PWD.Path
$build.UseShellExecute = $false
$build.RedirectStandardOutput = $true
$process = [Diagnostics.Process]::Start($build)
try {
    $output = [IO.File]::Create($messages)
    try { $process.StandardOutput.BaseStream.CopyTo($output) }
    finally { $output.Dispose() }
    $process.WaitForExit()
    if ($process.ExitCode) { throw 'Rust build failed' }
} finally { $process.Dispose() }
dotnet publish windows\Darkroom.csproj -c Release -o $app
if ($LASTEXITCODE) { throw 'WinUI build failed' }
# Unpackaged publish can omit the local resource index and compiled XAML.
$xaml = "windows\bin\Release\net8.0-windows10.0.19041.0\win-x64"
foreach ($file in 'Darkroom.pri','App.xbf','MainWindow.xbf') {
    Copy-Item "$xaml\$file" $app -Force
    if (!(Get-Item "$app\$file").Length) { throw "Missing UI resource $file" }
}
New-Item -Type Directory -Path $engine | Out-Null
$bin = Join-Path $RustTarget 'release'
Copy-Item "$bin\examples\workspace.exe" $engine
# The ort build tree can contain symlinks. Package actual files.
[IO.File]::Copy((Resolve-Path "$bin\DirectML.dll").Path, "$engine\DirectML.dll")
& $Python windows/notices.py $messages $app
if ($LASTEXITCODE) { throw 'Notice verification failed' }
$source = if ($env:GITHUB_SHA -match '^[0-9a-f]{40}$') { $env:GITHUB_SHA } else { "windows-0.1.0-beta.4-build.$($Version.Split('.')[-1])" }
"Corresponding source and build instructions: https://github.com/tks98/darkroom/tree/$source" | Set-Content "$app\SOURCE.txt" -Encoding ascii
Copy-Item LICENSE "$app\LICENSE.txt"
$lines = [Collections.Generic.List[string]]::new()
$lines.Add(@"
<Wix xmlns:ui="http://wixtoolset.org/schemas/v4/wxs/ui" xmlns="http://wixtoolset.org/schemas/v4/wxs">
 <Package Name="Darkroom for Windows Beta 4" Manufacturer="Darkroom" Version="$Version" Language="1033"
          UpgradeCode="4D278116-9BBD-4EEE-A032-E7C84C039908" Scope="perUser">
 <MajorUpgrade DowngradeErrorMessage="A more recent preview is installed."/>
 <Property Id="VCMINOR"><RegistrySearch Id="VC64" Root="HKLM" Key="SOFTWARE\Microsoft\VisualStudio\14.0\VC\Runtimes\x64" Name="Minor" Type="raw" Bitness="always64"/></Property>
 <Launch Condition='Installed OR (VCMINOR AND VCMINOR &gt;= "#44")' Message="Install or update Microsoft Visual C++ v14 Redistributable (x64) from https://aka.ms/vc14/vc_redist.x64.exe and run this installer again."/>
 <ui:WixUI Id="WixUI_Minimal"/>
 <WixVariable Id="WixUILicenseRtf" Value="Notices\Terms.rtf"/>
 <MediaTemplate EmbedCab="yes"/>
 <StandardDirectory Id="ProgramMenuFolder"/>
 <StandardDirectory Id="LocalAppDataFolder"><Directory Id="INSTALLDIR" Name="Darkroom Preview">
"@)
function Add-Payload([string]$dir) {
    foreach ($entry in Get-ChildItem -LiteralPath $dir | Sort-Object Name) {
        $name = [Security.SecurityElement]::Escape($entry.Name)
        $path = [Security.SecurityElement]::Escape($entry.FullName)
        $id = 'Item' + $lines.Count
        if ($entry.PSIsContainer) {
            $lines.Add("<Directory Id='$id' Name='$name'>")
            Add-Payload $entry.FullName
            $lines.Add("</Directory>")
        } elseif ($entry.Extension -ne '.pdb') {
            $shortcut = if ($entry.FullName -eq "$app\Darkroom.exe") {
                "<Shortcut Id='Start' Directory='ProgramMenuFolder' Name='Darkroom Beta' WorkingDirectory='INSTALLDIR' Advertise='yes'/>"
            } else { "" }
            $lines.Add("<Component Id='$id' Guid='*'><File Source='$path' Id='F$id' KeyPath='yes'>$shortcut</File></Component>")
        }
    }
}
Add-Payload $app
$lines.Add('</Directory></StandardDirectory><Feature Id="Main"><ComponentGroupRef Id="Payload"/></Feature><ComponentGroup Id="Payload">')
foreach ($line in $lines.ToArray()) {
    if ($line -match "^<Component Id='(Item[0-9]+)'") { $lines.Add("<ComponentRef Id='$($Matches[1])'/>") }
}
$lines.Add('</ComponentGroup></Package></Wix>')
$lines | Set-Content "$stage\preview.wxs" -Encoding UTF8
$msi = Join-Path $dist "Darkroom-$Version-win-x64.msi"
& $Wix build -ext WixToolset.UI.wixext -arch x64 -bindpath $app "$stage\preview.wxs" -o $msi
if ($LASTEXITCODE) { throw 'Installer build failed' }
Get-FileHash $msi

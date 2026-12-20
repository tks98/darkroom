# Build a private, per-user DirectML preview. Requires .NET 8 SDK, WiX 4
# and Visual Studio 2022 Build Tools with the x64 VC runtime.
param([string]$RustTarget = "target", [string]$Wix = "wix", [string]$Version = "0.1.8")
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
$dist = Join-Path $PWD "target\windows-preview"
$stage = Join-Path $dist ([guid]::NewGuid().ToString('N'))
$app = Join-Path $stage 'app'
$engine = Join-Path $app 'engine'
New-Item -Type Directory -Path $stage | Out-Null
cargo build --release --locked --target-dir $RustTarget --bin darkroom --example workspace
if ($LASTEXITCODE) { throw 'Rust build failed' }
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
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Sort-Object FullName -Descending | Select-Object -First 1
if (!$crt) { throw "Install Visual C++ x64 Build Tools." }
foreach ($dir in $app,$engine) { Copy-Item "$crt\*.dll" $dir -Force }
Copy-Item LICENSE "$app\LICENSE.txt"
$lines = [Collections.Generic.List[string]]::new()
$lines.Add(@"
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
 <Package Name="Darkroom Preview" Manufacturer="Darkroom" Version="$Version" Language="1033"
          UpgradeCode="4D278116-9BBD-4EEE-A032-E7C84C039908" Scope="perUser">
 <MajorUpgrade DowngradeErrorMessage="A more recent preview is installed."/>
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
                "<Shortcut Id='Start' Directory='ProgramMenuFolder' Name='Darkroom Preview' WorkingDirectory='INSTALLDIR' Advertise='yes'/>"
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
& $Wix build -arch x64 "$stage\preview.wxs" -o $msi
if ($LASTEXITCODE) { throw 'Installer build failed' }
Get-FileHash $msi

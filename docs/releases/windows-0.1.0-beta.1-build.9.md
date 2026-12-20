# Darkroom for Windows · Beta 1 (Build 9)

A native Windows 11 x64 app for taking a folder of Seestar Light FITS exposures through stacking, background correction, Gaia colour calibration and denoising. Choose a recommended look, reopen or resume a project from the Library, and export JPEG or 16-bit TIFF. Processing runs locally. DirectML is the default with CPU fallback.

## Install

1. Save your original exposures and back up existing projects. Install or update [Microsoft Visual C++ v14 Redistributable (x64)](https://aka.ms/vc14/vc_redist.x64.exe) if needed.
2. Download **Darkroom-0.1.9-win-x64.msi** (about 86 MiB). This per-user installer is **unsigned**. Windows may warn about an unknown publisher. Check the download source and compare the SHA-256 hash before opening the file. Leave Windows security protections enabled.
3. Review the component terms and install. Open **Darkroom Beta** from Start and choose **Download missing files**. Allow about 700 MB for processing files and internet access for Gaia data.

```powershell
Get-FileHash .\Darkroom-0.1.9-win-x64.msi -Algorithm SHA256
```

SHA-256 is `51aab7faa7058f83bd7717fc85f704d09531f28b249a5914c4f788996881ce1e`.

## Scope and testing

Start with a single compatible group of lights on a local drive. Advanced editing, versions and standalone image import are Mac features. StarNet is off. CUDA is separate from this installer.

On Windows 11 with an RTX 3080 Ti the installed build processed 12 Orion exposures in 15 seconds. Both exports matched the project files and previous desktop results byte for byte. Recovery preserved the stack and regenerated a missing TIFF exactly. The clean CPU-only VM ran earlier previews. This build's separate runtime prerequisite and browser warnings still need a fresh-machine test.

[Windows guide, test details and build instructions](https://github.com/tks98/darkroom/tree/windows-0.1.0-beta.1-build.9/windows) · [Corresponding source](https://github.com/tks98/darkroom/archive/refs/tags/windows-0.1.0-beta.1-build.9.zip) · [Report a problem](https://github.com/tks98/darkroom/issues)

The installation includes the Darkroom licence, source reference and third-party notices. Keep raw files, project paths and observing-site details out of public issues.

# Darkroom for Windows · private preview 0.1.5

This first Windows desktop build uses WinUI 3 and the same Rust workspace helper as the Mac. It targets Windows 11 x64 and defaults to DirectML. The [engine benchmark](../docs/releases/windows-gpu-benchmark.md) compares it with CUDA and the Mac.

## First photograph

1. Install the local MSI for your account and open **Darkroom Preview** from Start. This test package is unsigned and has not been published.
2. Use **Download missing files** for the GraXpert models and Siril camera profiles. The two models total about 696 MB. The first colour calibration of a new sky region also needs internet access for Gaia spectra.
3. Choose **Open folder** or drop a Seestar folder of original Light FITS exposures. Choose a compatible exposure group if prompted. Review the proposed look and dark calibration, then choose **Process photograph**. StarNet is off.
4. Choose **Export JPEG** or **Export 16-bit TIFF**, then choose a destination folder. The app creates a timestamped file without replacing an existing file. **Show project folder** reveals the project in Pictures/Darkroom.
5. **Open project** reopens a finished project containing both final files for preview and export. It does not load edit history. Cancellation stops the helper. An interrupted folder can remain on disk, and retrying creates a separate project.

Before processing, the footer lists the hardware available on this PC. As each model loads, it shows the provider the engine selected for that stage. Background correction can run on DirectML while denoising falls back to the CPU. This can take several minutes.

The preview covers automatic processing. Editing, versions, a project library, and automatic resume remain Mac features. For a group that requires exposure links, Windows may disallow creating symbolic links. Start with a single compatible folder on a local SSD.

## Build a private installer

Use the repository's pinned Rust toolchain, .NET 8 SDK, Windows SDK, Visual Studio 2022 C++ x64 build tools and WiX 4. From the repository root in PowerShell run the following commands.

```powershell
dotnet tool install wix --version 4.0.6 --tool-path target\wix-tools
.\windows\package.ps1 -RustTarget target\dml -Wix .\target\wix-tools\wix.exe
```

The output lives under `target\windows-preview`. Use a new MSI version for each upgrade. The app carries .NET, the Windows App SDK, VC runtime, DirectML and the Rust workspace helper. The icon uses the same vector artwork as the Mac, rendered by [icon.swift](../macos/release/icon.swift). Models download separately. Do not distribute the private installer before reviewing redistribution terms, notices and signing.

The optional [CUDA CLI](../docs/install.md#cuda-on-an-nvidia-gpu-windows-or-linux) uses a separate target directory. To test registration and the missing-DLL case on an NVIDIA PC, put CUDA 12 and cuDNN 9 on the test process PATH, then run the following with an existing stack and config.

```powershell
cargo build --release --locked --features cuda --target-dir target\cuda
.\windows\test-provider.ps1 -CudaBin target\cuda\release -Stack $stack -Config $config
```

## Tested on 19 December 2026

- On the physical Windows 11 PC, the final MSI installed per user. An interactive desktop test used the native picker, inspected 12 real M42 exposures from a path containing spaces and a Greek character, recommended Nebula, registered all 12 and kept 11. Processing took 17 seconds on Vulkan and DirectML without a matching dark. Exported JPEG and TIFF hashes matched the two project files. Reopening a different finished project and exporting both formats also passed. The same saturation edit rendered twice through the CLI and helper produced identical TIFFs.
- Both Windows release configurations passed 126 tests with one ignored. The CUDA test registered CUDA and ran background extraction. Removing the provider DLLs produced a warning and DirectML completed the stage. Mac release tests passed 128 with one ignored.
- On the Windows 11 ARM Parallels VM, the initial MSI lacked compiled XAML resources and failed to launch. Supplying the missing resources fixed startup. The revised picker imported nine Orion exposures. The VM fell back to CPU during denoising and the run was stopped for disk space. The final package explicitly includes both XBF files and Darkroom.pri.
- A first profile download in the VM encountered an untrusted chain. The Windows build now uses Schannel for engine downloads with normal certificate and digest verification. The installed helper downloaded and validated profiles in an empty cache on the PC.
- On the 8 GiB Windows 11 ARM VM, upgrading from 0.1.1 to 0.1.4 succeeded. All nine Orion frames stacked on DX12. Background correction used DirectML. CPU denoising took 352 seconds. Both exports matched the project files byte for byte.
- After upgrading to 0.1.5, the VM showed both providers correctly. Cancelling during CPU denoising stopped the helper and enabled processing again. Reopening the earlier project cleared the previous run's provider display and both new exports matched. Uninstall removed the executable and preserved SHA-256 hashes for all nine inputs, two project finals and two original exports. Reinstall and launch passed.
- On the RTX 3080 Ti, the 0.1.5 packaged helper used DirectML for both stages on the same 12 M42 frames. Both output hashes matched the earlier desktop exports. This was a helper replay, not a new timed benchmark.
- Still open before public release are a clean x64 system with no development tools, accessibility, recovery of incomplete projects, other GPUs and broader low-memory tests. Run the app in an interactive desktop session. A launch in SSH session zero failed.

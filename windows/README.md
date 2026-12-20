# Darkroom for Windows · Beta 1 · Build 9

This first Windows desktop build uses WinUI 3 and the same Rust workspace helper as the Mac. It targets Windows 11 x64 and defaults to DirectML. The [engine benchmark](../docs/releases/windows-gpu-benchmark.md) compares it with CUDA and the Mac.

## First photograph

1. [Install the unsigned MSI](../docs/install.md#darkroom-for-windows) for your account and open **Darkroom Beta** from Start. [Release and checksum](https://github.com/tks98/darkroom/releases/tag/windows-0.1.0-beta.1-build.9)
2. Use **Download missing files** for the GraXpert models and Siril camera profiles. The two models total about 696 MB. The first colour calibration of a new sky region also needs internet access for Gaia spectra.
3. Choose **Open folder** or drop a Seestar folder of original Light FITS exposures. Choose a compatible exposure group if prompted. Review the proposed look and dark calibration, then choose **Process photograph**. StarNet is off.
4. Choose **Export JPEG** or **Export 16-bit TIFF**, then choose a destination folder. The app creates a timestamped file without replacing an existing file. **Show project folder** reveals the project in Pictures/Darkroom.
5. **Library** shows recent sessions, including interrupted projects and thumbnails of finished photographs. Select a finished photograph to preview or export it again. **Open project** also adds a finished project from another folder.

Before processing, the footer lists the hardware available on this PC. As each model loads, it shows the provider the engine selected for that stage. Background correction can run on DirectML while denoising falls back to the CPU. This can take several minutes.

## Continue an interrupted session

Choose **Cancel** to stop processing. Once the engine has saved its initial checkpoint, choose **Resume processing** to continue in the same project. After restarting Darkroom, choose **Library**, select the interrupted project and resume. Reconnect removable drives at the same drive letters first.

The engine checks the source selection, calibration, project location and recipe. It reuses valid completed stages and reruns incomplete work. If the inputs or configuration changed, keep the old project and start a new import. Very early interruptions and sessions from older previews may have no checkpoint. A second process cannot resume the same project while the first is writing it.

The library keeps paths and processing requests under `%LOCALAPPDATA%\darkroom\library`. Keep these records private. Finished projects in Pictures/Darkroom also appear automatically. Recovery depends on the original account's record and the project's `.darkroom-import.json`. Keep both.

Editing and versions remain Mac features. For a group that requires exposure links, Windows may disallow creating symbolic links. Start with a single compatible folder on a local SSD.

## Build the installer

Use the repository's pinned Rust toolchain, .NET SDK 8.0.428, Windows SDK, Visual Studio 2022 C++ x64 build tools, Python 3.12 for collecting notices and WiX 4. Ensure the x64 Visual C++ v14 runtime is installed. From the repository root in PowerShell run the following commands.

```powershell
dotnet tool install wix --version 4.0.6 --tool-path target\wix-tools
.\target\wix-tools\wix.exe extension add WixToolset.UI.wixext/4.0.6
.\windows\package.ps1 -RustTarget target\dml -Wix .\target\wix-tools\wix.exe
```

The output lives under `target\windows-preview`. Use a new MSI version for each upgrade. The app carries .NET, the Windows App SDK, DirectML and the Rust workspace helper. The icon uses the same vector artwork as the Mac, rendered by [icon.swift](../macos/release/icon.swift). Models download separately. The build verifies the engine runtime and checks the collected notices against [reviewed hashes](notices.sha256). Review dependency changes before updating them. Keep the source tag in SOURCE.txt aligned with the release.

Run `windows\test-recovery.ps1 -Subs $folder` with a small compatible light folder after installing the preview and its models. It creates a separate temporary project, checks rejection of a wrong recovery identifier and concurrent access, then regenerates a missing TIFF and compares the bytes and stack modification time.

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
- A standard account installed 0.1.6 on a clean Windows 11 Enterprise LTSC x64 evaluation VM with three virtual CPUs, 7 GiB RAM, no developer tools and no hardware GPU. The offline VM reported missing files on first launch. Test media supplied the models, profiles and Gaia cache. Nine 30-second S30 Pro M42 exposures ran on CPU. The test cancelled processing after stacking, restarted the app, checked recovery with the source folder unavailable, then restored the folder and resumed from the library. Both exports matched the project files byte for byte and all nine input hashes were unchanged.
- Upgrading that VM to 0.1.8 preserved the library. Removing the Gaia cache triggered recovery guidance. After restarting and restoring the cache, the saved Nebula look resumed at colour calibration. Processing finished in 10 minutes 40 seconds from resume with 1.57 GB peak sampled helper private memory. The stack timestamp stayed unchanged, both exports matched their project files and all nine source hashes were unchanged. Compared with 0.1.6, the maximum absolute channel differences were 2 levels in the 16-bit TIFF and 5 in the decoded 8-bit JPEG. Both installations used silent MSI mode.
- The 0.1.8 helper on the RTX 3080 Ti rejected a wrong recovery ID and a concurrent writer. It regenerated a missing TIFF without changing the stack timestamp or TIFF hash. The DirectML JPEG and TIFF matched the 0.1.5 results. See [CPU memory measurements](../docs/performance.md#windows-cpu-denoising-on-low-memory-systems) for the separate CPU rounding change.
- Still open for wider testing are a clean NVIDIA system with online setup, SmartScreen prompts, accessibility, other GPUs and broader low-memory tests. Run the app in an interactive desktop session. A launch in SSH session zero failed.


## Beta 1 verification

Build 9 (MSI 0.1.9) upgraded the per-user preview on the RTX 3080 Ti PC. Both models used DirectML. The installed app processed 12 M42 frames in 15 seconds and exported a JPEG and a TIFF identical to the project files and the earlier desktop exports. The README shows native WinUI renders from a separate capture build using those frames and the saved project.

The clean VM tests above used earlier packages with a bundled VC runtime. Build 9 checks for the separately installed runtime. The unsigned browser download flow and the new prerequisite on a fresh Windows installation still need testing.

# Darkroom for Windows · Beta 3 · Build 21

The Windows app uses WinUI 3 and the same Rust workspace helper as the Mac. It targets Windows 11 x64 and defaults to DirectML. The [engine benchmark](../docs/releases/windows-gpu-benchmark.md) compares it with CUDA and the Mac.

## Review, combine and edit

Use **Review frames** to choose exposures before processing. For a later session, open the finished project, choose **Add another night** and select the new exposures. Darkroom creates a separate project and keeps the earlier one.

**Keyboard controls in the Beta 4 development build.** In **Review frames**, use the arrow keys to browse one exposure at a time or Page Up and Page Down to move ten. Tab to **Include exposure** and press Space to change the selection. **Cancel** discards the selection changes.

Choose **Edit and compare** to try looks, crop, adjust curves or work on stars and background separately. Save a named version and export from the editor to include the changes. See the [editor walkthrough](../docs/desktop-editor.md) and [Beta 3 release notes](../docs/releases/desktop-beta.3.md).

In the Beta 4 development build, use the arrow keys on an editing slider to move one step. In **Compare**, the **Comparison divider** slider moves the split without reprocessing the photograph. Return to **Edit** to save. If a preview fails, press Alt+U to undo the rejected change.

**Upgrading from Beta 1 or 2.** Close Darkroom and install the newer MSI under the same Windows account. Keep the projects and [library records](#continue-an-interrupted-session). You can open and export a finished photo while the originals are disconnected. Before resuming an interrupted project, reconnect the originals at the same drive letter and path. The stacking algorithm changed, so the first resume can rebuild the stack and take as long as a new run.

For a mixed folder, compare the camera, gain, Bayer pattern and dimensions in **Exposure group**. New subset projects save a checked list of original exposure paths under the project’s `Exposures` directory. Standard accounts can process a group without enabling Developer Mode or copying every frame. Keep the originals and this private list in place for recovery. Existing link-based projects still use their original links.

The canvas shows the current processing stage and elapsed time. **Open to verify** in Library means the app will check both completed files when you open that row. Export repeats the check and remembers its own destination separately from the import picker. For a damaged output, see [final-file checks](../docs/pipeline.md#final-file-checks).

## First photograph

[Install the MSI](../docs/install.md#darkroom-for-windows) · [Illustrated walkthrough](../tutorials/windows.md) · [Release and checksum](https://github.com/tks98/darkroom/releases/tag/desktop-beta.3)

Use a single compatible group of original Seestar Light exposures. **Open project** adds a finished project from another folder to your Library. **Show project folder** reveals the current session in Pictures/Darkroom. Export creates a timestamped copy without replacing an existing file.

In Beta 3 the footer lists available hardware when idle. While a model runs it shows the provider chosen for that stage. Background correction can run on DirectML while denoising falls back to the CPU. When processing ends, the footer returns to the hardware summary. Use the stage logs to check which providers actually ran.

## Continue an interrupted session

Choose **Cancel** to stop processing. Once the engine has saved its initial checkpoint, choose **Resume processing** to continue in the same project. After restarting Darkroom, choose **Library**, select the interrupted project and resume. Reconnect removable drives at the same drive letters first.

The engine checks the source selection, calibration, project location and recipe. It reuses valid completed stages and reruns incomplete work. If the inputs or configuration changed, keep the old project and start a new import. Very early interruptions and sessions from older previews may have no checkpoint. A second process cannot resume the same project while the first is writing it.

The library keeps paths and processing requests under `%LOCALAPPDATA%\darkroom\library`. Keep these records private. Finished projects in Pictures/Darkroom also appear automatically. Recovery depends on the original account's record and the project's `.darkroom-import.json`. Keep both.

See [Windows troubleshooting](../docs/troubleshooting.md#darkroom-for-windows) for mixed folders and missing files.

## Build the installer

Run `dotnet run --project windows/tests/ReviewChecks.csproj` with .NET 8 to check elapsed time, a synthetic 3,000-frame review and cancellation. These checks also run outside Windows. Use an installed app on Windows to check keyboard navigation and Narrator.

For the installed keyboard check, import a disposable test folder with at least 12 exposures. Once the review screen is ready, run `powershell -NoProfile -File windows/test-review.ps1 -Count 1500` with the actual exposure count. Leave the app in front. The [check](test-review.ps1) opens the frame dialog, navigates with arrows and page keys, checks UI Automation descriptions, toggles the last frame, then cancels and verifies focus returns to **Review frames**. Separately listen with Narrator for setup results, exposure details and completion.

Use the repository's pinned Rust toolchain, .NET SDK 8.0.428, Windows SDK, Visual Studio 2022 C++ x64 build tools, Python 3.12 for collecting notices and WiX 4. Ensure the x64 Visual C++ v14 runtime is installed. From the repository root in PowerShell run the following commands.

```powershell
dotnet tool install wix --version 4.0.6 --tool-path target\wix-tools
.\target\wix-tools\wix.exe extension add WixToolset.UI.wixext/4.0.6
.\windows\package.ps1 -RustTarget target\dml -Wix .\target\wix-tools\wix.exe
```

The output lives under `target\windows-preview`. Use a new MSI version for each upgrade. The app carries .NET, the Windows App SDK, DirectML and the Rust workspace helper. The icon uses the same vector artwork as the Mac, rendered by [icon.swift](../macos/release/icon.swift). Models download separately. The build verifies the engine runtime and checks the collected notices against [reviewed hashes](notices.sha256). Review dependency changes before updating them. Keep the source tag in SOURCE.txt aligned with the release.

Run `windows\test-recovery.ps1 -Subs $folder` with a small compatible light folder after installing the preview and its models. It creates a separate temporary project, checks rejection of a wrong recovery identifier and concurrent access, then regenerates a missing TIFF and compares the bytes and stack modification time.
Add `-ExcludeFirst` with at least three compatible lights to check review thumbnails, one exclusion and rejection of a different selection with the same frame count.

To check the footer, open one Darkroom window on the Windows desktop and wait for setup to finish. Start `.\windows\test-status.ps1` in PowerShell and leave it running. Process a photograph with denoising enabled. Wait for the script to report a pass before exporting. It reads the live footer through Windows UI Automation and checks that the original hardware summary returns after denoising. To test recovery, start the script just before resuming an interrupted job that still needs denoising.

To check library thumbnails, use a test library longer than the window. Put a finished project at each end and include a disposable project with a damaged preview. Restart Darkroom with the original exposures offline. In **Library**, press **End** and then **Home**. Check that both finished thumbnails appear when their rows come into view, that the damaged preview stays blank and that the valid projects still open.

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

Build 9 (MSI 0.1.9) upgraded the per-user preview on the RTX 3080 Ti PC. Both models used DirectML. The installed app processed 12 M42 frames in 15 seconds and exported a JPEG and a TIFF identical to the project files and the earlier desktop exports. The [Windows tutorial](../tutorials/windows.md) shows native WinUI renders from a separate capture build using those frames and the saved project.

On a fresh Windows 11 Enterprise LTSC x64 evaluation VM, Edge flagged the unsigned Build 9 MSI as an uncommon download. Its SHA-256 matched the release. Without the Visual C++ runtime, the installer stopped and displayed Microsoft's x64 download address. See the [installation steps](../docs/install.md#darkroom-for-windows).

With the Microsoft runtime installed by an administrator, the standard account installed Build 9, launched it from Start and downloaded the models and profiles in the app. The VM had three virtual CPUs, 7 GiB RAM and no hardware GPU or preloaded Gaia cache. Darkroom recognized nine 30-second Seestar S30 Pro Orion exposures and recommended Nebula. After cancellation during colour calibration and an app restart, the Library resumed at colour calibration. The CPU run finished 7 minutes 23 seconds **after resume**. This excludes setup and the first part of processing.

The exported JPEG (3,627,897 bytes) and 16-bit TIFF (44,328,870 bytes) matched the project files byte for byte. All nine original hashes matched the read-only media. The finished project reopened from the Library. Uninstalling removed the executable and left both project outputs and both exports in place.

In Build 9 the footer could still say **Denoising on CPU** when the image is ready. Look for **Finished** and the export buttons.

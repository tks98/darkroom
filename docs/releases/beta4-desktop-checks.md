# Desktop Beta 4 upgrade and hardware checks

[Release notes](desktop-beta.4.md) · [Engineering audit](../beta-4-audit.md) · [Beta 3 checks](beta3-desktop-checks.md)

The three installers came from [8e64504](https://github.com/tks98/darkroom/tree/8e645042736b5ce4a8cbcd035d87b4a02a2a41cb). The [cross-platform tests](https://github.com/tks98/darkroom/actions/runs/52410017297) passed. The source archive matched all 285 tracked files at that revision. The combined tag also includes the release documentation.

## Upgrading existing projects

The upgrade fixture was a linear RGB FITS image with a named crop saved by the Beta 3 workspace helper. The tests used disposable projects. We launched the native clients and used their packaged helpers to check the revision, saved version, edited and original JPEG and TIFF exports, refusal to replace files, offline recovery preview and resume with the original reconnected. The Mac helper fixture exercises the shared version format. Swift history has its own [integration checks](../beta-4-audit.md#phase-5--storage-independent-calibration-and-recovery).

- **Mac, Build 27 to 28.** Mounted each disk image read-only, verified both app signatures and replaced the app in an isolated Applications folder. Both versions opened native windows. The saved project files and source hashes matched across replacement.
- **Windows, Build 21 to 22.** Installed the Visual C++ v14 x64 runtime on a Windows 11 x64 evaluation VM, installed MSI 0.1.21 and upgraded in place to 0.1.22 under the same standard account. Both WinUI windows loaded. The installation preserved the project revision, named crop and original TIFF checksum. Uninstall removed the helper and left the project in place.
- **Ubuntu 24.04 amd64, Build 20 to 21.** Upgraded the installed package in place. Package verification passed. Both GTK versions opened under a virtual display. Beta 4 displayed the existing project and the new M42 photograph. The isolated environment had no network or accessibility bus. After interrupting a separate 1,536 × 1,536 import at finish, resume ran stretch and finish and both exports passed.

## M42 hardware runs

We used nine 30-second S30 Pro broadband exposures, then added seven more and one renamed duplicate from the second selection. Each first scan flagged zero exposures. The second scan recognised the duplicate and the nine earlier exposures. The recommended nebula run used no dark, kept stars, ran SPCC and denoised with GraXpert 3.0.2. The first stack used all nine frames. The combined stack retained 15 of 16. The two canvases were 1,671 × 3,823 and 1,612 × 3,663 pixels.

| Host | Stacking | Denoising | First session | Combined |
|---|---|---|---:|---:|
| Mac, M1 Max, 32 GiB | Metal | Core ML | 14.99 s | 12.16 s |
| Windows 11 PC, RTX 3080 Ti | Vulkan | DirectML | 19.67 s | 16.59 s |
| Ubuntu 24.04, Intel HD 530 | Vulkan | CPU | 618.16 s | 544.85 s |

Times cover a single helper processing call including startup, excluding scan, model downloads and export. Windows hardware used the binaries extracted from the MSI. The Ubuntu container had three CPU cores, a 6 GiB limit and access to the physical Intel GPU. It shared the host with the Windows VM. CPU denoising alone took 597.3 seconds on the first run. These timings check the execution paths and cannot establish a speed change.

On Mac and Windows, interrupting the first run during denoising preserved the earlier files. Resume ran only denoise, stretch and finish. The TIFF matched the uninterrupted run byte for byte. Cancelling an online model download at 10% removed the partial file and left a neighbouring file untouched.

## Image integrity

On the M1 Max and RTX 3080 Ti we also ran the same sessions through the published Beta 3 packages. For each machine, both Beta 4 JPEGs and both 16-bit TIFFs matched Beta 3 byte for byte. We did not rerun the full Beta 3 M42 pipeline on Linux.

All three Beta 4 runs preserved the original exposures and the first project's files when adding the second night. Each completed project resumed without rerunning a stage. Both export formats matched the corresponding finished files and a second export to the same path failed safely.

Outputs vary by backend. Across the two 16-bit TIFFs, the 99th percentile absolute difference per channel was at most 64 levels between Mac and either other machine, and 2 levels between Windows and Linux. The largest individual difference was 4,013 out of 65,535. In the combined Mac versus Linux comparison, 124 of 17,714,268 channel values differed by more than 1,000 levels. The largest Mac versus Windows difference was already present in Beta 3. We did not isolate its cause to a particular processing stage.

The 8 GiB Mac evidence comes from the [Sonoma VM tests](../beta-4-audit.md#phase-5--storage-independent-calibration-and-recovery). We had no physical 8 GiB Mac for this run. See the [low-memory comparison](../history.md#beta-4-development--denoising-on-low-memory-macs) for the effect of smaller inference batches. These checks do not cover every GPU, optional CUDA, StarNet or a fresh human usability study.

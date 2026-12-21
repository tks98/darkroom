# Ubuntu desktop and engine validation

21 December 2026 · [Linux Beta 1](../../linux/) · [Mac and Windows reference runs](windows-gpu-benchmark.md)

## Scope

The engine test uses the CLI. The desktop test exercises the GTK app and its private workspace helper separately. The test VM runs Ubuntu 24.04 x86-64, GNOME Wayland, three virtual CPUs on an i5-6600T host and 7 GiB RAM. There is no physical GPU in the guest. The engine rejected the software adapter and used Rayon for stacking and ONNX Runtime CPU for inference. The guest had no network access. Model files, SPCC and Gaia data were staged in advance. No StarNet stage was used.

The inputs are Seestar S30 Pro broadband sessions, 30 seconds per frame. We checked file hashes before processing and used the settings from the December Windows comparison with input locations remapped. The available master dark was more than 5 °C from the median exposure temperature. Using it consistently tests platform agreement but cannot establish calibration accuracy.

## CPU memory and timing

The original Linux CLI at `1a692f0` reached M81 colour calibration. The memory controller killed the first batch of eight denoise tiles at the 4.5 GiB job limit. With `0f02f8a` we resumed from the saved colour result with one tile per batch. The resumed job used about 2.37 GiB at peak and took 585.9 s. A job's memory accounting includes filesystem cache. Neither number is an estimate of the RAM needed by the full desktop.

One run per target, seconds. M81 combines stage times from two processes. The Mac and Windows measurements use much faster hardware with GPUs. This test checks compatibility and image agreement.

| Field | Kept / input | Stack | Background | Colour | Denoise | Deconv | Stretch | Finish | Total |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| M81 | 168 / 191 | 230.3 | 5.6 | 15.3 | 580.1 | — | 4.1 | 1.7 | 837.1 |
| M42 | 703 / 816 | 690.8 | 3.0 | 8.4 | 300.1 | — | 2.3 | 2.0 | 1006.5 |
| M31 | 1,178 / 1,467 | 1399.6 | 2.6 | 7.0 | 303.0 | 348.5 | 3.1 | 2.7 | 2066.5 |

M42 and M31 ran from scratch on `0f02f8a` using automatic backend selection. Both reached the controller's 4.5 GiB peak including file cache with zero swap. Totals exclude file verification, inspection, setup and export copying. The timing log rounds stages individually. M42 shared the VM with short interactive desktop checks during parts of the test. Do not interpret these single runs as a hardware ranking.

## Finished images

Compare each finished 16-bit RGB TIFF to the first saved run per backend at `84a1da6`. Check the JPEG decodes at the same dimensions. Divide TIFF values by 257 and measure absolute RGB differences across all channel samples. SSIM uses Rec. 709 luminance, an 11 × 11 Gaussian window with σ 1.5 and a five-pixel border excluded. Different platforms can produce small numerical differences. No result here isolates the rounding change from batch size.

| Field | Reference | Mean absolute error | 99th percentile | Luminance SSIM |
|---|---|---:|---:|---:|
| M81 | Mac | 0.04011 | 0.25681 | 0.999981 |
| M81 | Windows DirectML | 0.01266 | 0.10506 | 0.999993 |
| M81 | Windows CUDA | 0.01305 | 0.10506 | 0.999993 |
| M42 | Mac | 0.07297 | 0.49027 | 0.999936 |
| M42 | Windows DirectML | 0.02802 | 0.42412 | 0.999965 |
| M42 | Windows CUDA | 0.03489 | 0.42412 | 0.999960 |
| M31 | Mac | 0.06264 | 0.41245 | 0.999960 |
| M31 | Windows DirectML | 0.03112 | 0.35409 | 0.999972 |
| M31 | Windows CUDA | 0.03167 | 0.35409 | 0.999972 |

All three kept the same frame counts and output dimensions as the reference runs. Across the Mac comparisons, the largest single-channel differences on M81, M42 and M31 were 8.66, 19.44 and 20.35 levels respectively. The TIFFs are not byte-identical. The stretched and finished previews showed the expected framing and colour without obvious large-scale artifacts.

A second check measured bright local maxima in the finished Mac images. Select 17 × 17 luminance maxima between 100 and 225 with contrast above 55 over a Gaussian blur (σ 7). Exclude centres within nine pixels of a boundary. Subtract the median of the 6–8 pixel annulus and sum inside radius 4. Keep reference sums above 200. Median Linux / Mac ratios were 1.00005 on M81 (979 peaks), 1.00013 on M42 (1,955) and 0.999905 on M31 (5,616). These are consistency checks after stretching and grading. They do not measure absolute stellar flux.

## Desktop checks

The native window opened the [finished M81 project](../images/linux_m81_2026-12-21.png). Both exports via GTK's save dialog matched the project files byte for byte. A nine-exposure Orion session exposed a cancellation issue. A graphics warning replaced the cancellation message after the helper stopped. The revised build at `b232290` showed per-stage progress and elapsed time, stopped the helper and confirmed cancellation on the review screen.

On the revised build, selecting a folder with a space in its name identified M42, nine 30-second exposures and the nebula look. The helper kept all nine and calibrated with 776 stars. The app displayed the finished photograph. Both the JPEG and the 16-bit TIFF saved through the native dialogs matched the corresponding project files byte for byte.

## Open checks after the first preview

- Exercise interrupted transfers and Gaia cache misses on a networked clean desktop.
- Test Vulkan stacking and CUDA inference together on a native NVIDIA Linux desktop.
- Check recovery after a physical external drive remount.
- Verify runtime dependencies and third-party notices on a second distribution.

## Hardware and packaging follow-up

### Intel Vulkan

A separate test ran the default x86-64 CLI from `0f02f8a` on a physical Intel HD Graphics 530 with Mesa Vulkan, then repeated the stack with `--cpu`. The isolated workload had three CPUs, a 5 GiB memory limit, read-only inputs, no network and the render device. Both paths kept 11 of the same 12 M42 frames. Both used a 1,675 × 3,815 canvas without a master dark. This deliberately small calculation measures stacking only.

| Single run | Vulkan | Rayon CPU |
|---|---:|---:|
| Standard stack | 1.4 s | 14.1 s |
| With diagnostic maps | 1.8 s | 12.5 s |

The resulting linear RGB stacks differed by 0.00000316 on average, 0.000396 at the 99.9th percentile and 0.01810 at the largest difference. The mean passed the synthetic test's 0.00001 bound. The 99.9th percentile exceeded its 0.0001 bound. Those bounds were designed for a synthetic star field. Keep them unchanged and report the real-data discrepancy separately.

Of 26,042 channel samples differing by at least 0.0001, 24,397 also differed in coverage or high/low rejection counts. The 99.9th percentile among samples with identical counts was 0.0000219. The GPU packs warped values to half precision before clipping. The counts are consistent with sensitivity near clipping thresholds, but they do not isolate the rounding operation or say exactly which frames changed. Measure finished-image differences on larger real sessions before recommending this path broadly.

### CUDA

The optional Linux `--features cuda` binaries built on Ubuntu 24.04. A hosted runner without NVIDIA reported CPU during setup. In the offline VM the CUDA build loaded GraXpert 3.0.2 and denoised a 128 × 128 synthetic RGB FITS on CPU with batch one. This verifies fallback. The original test archive omitted the ONNX Runtime provider libraries. CPU fallback alone could not reveal this. [Build 79c19d7](https://github.com/tks98/darkroom/actions/runs/50876563773) copies both shared libraries into the archive. The two executables and the two libraries matched the SHA-256 hashes of the files tested on the PC.

The hardware check used Ubuntu 24.04.5 on WSL 2, an i7-10700K, 64 GiB host RAM, an RTX 3080 Ti with 12 GiB VRAM and Windows driver 621.47. CUDA 12.9 and cuDNN 9.10.2 were available to Linux. The CLI selected CUDA for background extraction and denoising on all three fields and for deconvolution on M31. The only graphics adapter offered by wgpu was software, so stacking used Rayon. This setup does not predict native Linux Vulkan performance.

#### M81 matched-input denoising

Replayed the saved `spcc.fit` in separate empty work folders with the same configuration, first with `--cpu` and then automatic selection. The 220 tiles used stride 192, target strength 0.6 and sky strength 1.0. The CPU used one tile per batch and CUDA eight. Both tests used the same Linux executable and model.

| Backend | Tile loop | Whole denoise stage |
|---|---:|---:|
| CPU | 221.5 s | 225.3 s |
| CUDA | 11.3 s | 15.0 s |

The complete stage was 15.0× faster in this single pair. The CPU replay overlapped part of M31 input inspection. The CUDA replay matched the first CUDA denoised FITS byte for byte. Compared with CPU, the mean absolute linear RGB difference was 9.39 × 10⁻⁹ for the target and 1.57 × 10⁻⁸ for the sky. Maximum differences were 3.59 × 10⁻⁷ and 5.98 × 10⁻⁷ respectively. All samples were finite.

#### End-to-end CUDA runs

All 2,474 inputs matched the Ubuntu reference SHA-256 manifests. The sessions used the same settings and master dark as above. Inputs were accessed through the WSL Windows filesystem mount, with the model cache and outputs on the guest filesystem. There was one run per field. Verification and inspection of other fields overlapped parts of M81 and M42. The GPU figures are device-wide samples taken roughly twice a second. We also checked each stage log for the selected provider.

| Field | Stack | Background | Colour | Denoise | Deconv | Stretch | Finish | Total | Peak GPU use | Peak VRAM |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| M81 | 40.2 | 1.9 | 1.8 | 14.5 | — | 1.6 | 0.5 | 60.6 s | 99% | 9,804 MiB |
| M42 | 252.6 | 2.0 | 2.4 | 12.2 | — | 1.2 | 0.7 | 271.1 s | 100% | 9,782 MiB |
| M31 | 390.5 | 2.1 | 1.9 | 13.1 | 5.4 | 1.4 | 0.9 | 415.3 s | 99% | 9,789 MiB |

The finished TIFF comparisons use the same 0–255 error scale and luminance SSIM method as above.

| Field | Mac MAE | Mac SSIM | Windows CUDA MAE | Windows CUDA SSIM |
|---|---:|---:|---:|---:|
| M81 | 0.04019 | 0.999981 | 0.01295 | 0.999993 |
| M42 | 0.07517 | 0.999933 | 0.02845 | 0.999964 |
| M31 | 0.06265 | 0.999960 | 0.03140 | 0.999972 |

All three runs retained the same frame counts and final dimensions as the Mac and Windows references. JPEG and TIFF copies passed checksum verification. The small mean errors coexist with isolated larger differences. The maximum individual channel difference against Windows CUDA was 20.25 levels on M31.

For this PC prefer the [native Windows build](windows-gpu-benchmark.md) for processing a full folder. CPU stacking consumed 94% of the WSL M31 run. Its 390.5 s compares with 21.0 s in the earlier Windows CUDA configuration with hardware stacking. The host filesystem mount, hardware exposure, build and run conditions all differ. This comparison cannot isolate filesystem overhead or predict results on a native Linux desktop.

### Distribution decision

Start with an Ubuntu 24.04 amd64 QA package. Keep the GTK binary and private helper in the same directory under `/usr/lib/darkroom-preview`. Install a desktop entry and leave the separate CLI and user data alone. The first QA build used a generic icon. The Beta 1 candidate adds the Darkroom icon, verified third-party notices and a package checksum.

- **AppImage** is worth testing for a single-file download. Follow the [AppImage compatibility guidance](https://docs.appimage.org/reference/best-practices.html). Establish a minimum glibc version, account for GTK and libadwaita dependencies and test rendering against host drivers on two distributions.
- **Flatpak** is a candidate for managed updates. Exercise [portal and sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html) with a removable Light folder, a sibling calibration library, Pictures, network downloads and GPU device access. Check that the same folder can be reopened after a restart. A sandbox that silently loses access to calibration files could change the image. Avoid blanket host filesystem access.

### First launch

The [networked setup check](https://github.com/tks98/darkroom/actions/runs/50861831741) used a new cache on a hosted Ubuntu runner. The packaged helper's setup commands reported all three components missing, fetched background extraction, denoising and colour data, and reported all three ready. This used the same helper commands as the GTK buttons. The isolated GNOME VM used a populated cache. A full networked first launch in GTK and interrupted downloads are still open.

### Upgrade and recovery test

Installed the [first QA package](https://github.com/tks98/darkroom/actions/runs/50861831741) on the offline Ubuntu desktop. Started a new M42 project from 12 broadband exposures and cancelled during denoising. Closed the app, recorded the completed stage hashes and renamed only the disposable exposure folder to simulate a disconnected source. Upgraded in place to [QA build 7](https://github.com/tks98/darkroom/actions/runs/50862334930) and verified the installed package with `dpkg -V`.

The library still listed M42 as interrupted. Resume requested the original drive while the source was missing. Restoring the directory at the same path allowed the job to start at denoising. This simulates loss of a path. It does not test filesystem identity changes after a physical remount.

After recovery, all three completed outputs (`stack.fit`, `bge.fits`, `spcc.fit`) and the corresponding parameter records retained their SHA-256 hashes. The stack and colour output also retained their original inodes and modification times. The 12 exposure hashes still matched. Denoising completed, both final files appeared and the entry changed to Finished. After closing the app and taking the exposure folder offline again, the library opened the finished photograph. Removing the package preserved the project and index.

The preview package is a test artifact, not a public beta. Build 7 SHA-256 is `3906b13b203fd5760298edf2ff4213b882b02434da7f44c6810d3e072c267116`.

### Beta 1 build 15

[Ubuntu 24.04 amd64 build 15](https://github.com/tks98/darkroom/actions/runs/50886044964) at `30765b6` passed 129 engine and integration tests and five desktop tests. One engine test was ignored. The hosted runner exercised the workspace helper with an empty cache, downloaded the background, denoise and colour files and verified readiness. The offline desktop test covered the complementary failure case. **Download files** presented a connection and retry message with the library still available.

The installed `darkroom-preview` package (`0.1.0~beta1+15`) passed `dpkg -V`. Both installed notice files matched [the reviewed hashes](../../linux/notices.sha256). The package SHA-256 was `fab63d6b5902a3e2b0a66889d642d6d8db821b7f1b314c8e7afae1548f3178ed`.

With a populated cache the [Orion review](../images/linux_orion_review_beta1_2026-12-21.png) showed frames 1, 7 and 12 from twelve 30-second S30 Pro exposures. The library found the interrupted project from build 7. Resume started at CPU denoising.

Denoising took 450.8 seconds for 180 tiles on the CPU guest. The stack, background and colour files and their three parameter records matched the original SHA-256 values after processing. The stack and colour files retained their inodes and modification times. All twelve input hashes matched.

From the [finished photograph](../images/linux_orion_final_beta1_2026-12-21.png), both native save dialogs produced byte-for-byte copies of the project JPEG and 16-bit TIFF. **Show project folder** opened Files with `final.jpg` selected. Removing the package preserved the project and library entry.

### Physical Intel GPU installation and export

The [published Ubuntu package](https://github.com/tks98/darkroom/releases/tag/desktop-beta.1) was installed through APT in a clean Ubuntu 24.04 amd64 container on a physical Ubuntu 26.04 host. It used GTK 4.14.5, Mesa 25.2.8, a virtual X11 display and direct access to the Intel HD Graphics 530 render device. The workload had three CPUs, a 6 GiB memory limit, read-only exposures and a pre-populated model and catalogue cache. Networking was disabled for processing. This covered native Vulkan compute. Monitor output, a physical Wayland session and a native NVIDIA desktop remain untested.

Using the installed app and GTK folder chooser, we reviewed twelve 30-second Orion exposures. The stack log confirmed Intel Vulkan, 11 accepted frames and a 1,675 × 3,815 canvas. Colour calibration used 824 stars. CPU denoising took 452 seconds for 180 tiles. Both GTK save dialogs produced exact copies of the project JPEG and 16-bit TIFF. All twelve original SHA-256 values still matched.

The minimal Ubuntu container excludes most of `/usr/share/doc` by default. Reinstalling with the package documentation included passed `dpkg -V` and both notice hashes matched. The release also includes a separate notices archive. After publication we downloaded all three installers, three source archives and Linux notices again and verified the combined and individual checksums.

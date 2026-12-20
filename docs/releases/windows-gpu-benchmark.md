# Windows GPU comparison against Apple silicon

Tested 19 December 2026 on commit `84a1da6`. The Windows builds include the Rust CLI and workspace helper. All three platforms ran the CLI through the same finish stage, which writes a 16-bit TIFF and a JPEG. This test does not cover a native Windows UI or installer.

The [subsequent desktop preview](../../windows/README.md) corrected the provider reporting issue described below.

## Decision

Keep DirectML as the default for the first Windows preview. The three median pipeline times sum to 76.9 s for DirectML, 78.1 s for CUDA and 81.2 s for the Mac. The 1.2 s Windows gap is small. DirectML also used 4.70 GiB less device memory at peak and requires no CUDA toolkit. CUDA saved 0.4 s on M31 deconvolution but lost that much on denoising. The Mac stacked all three sessions faster and had the fastest M42 wall time including startup. Resolve the missing-provider reporting issue before distributing a CUDA option.

## Performance

Three fresh work directories per combination after one excluded verification pass. Seconds are from Darkroom's pipeline timer through both exports. The range spans the three measured totals. Stage medians are independent. The final column includes process startup and exit. Windows wall timing includes up to roughly 0.15 s of polling delay plus monitor shutdown.

| Target | Engine | Stack | Background | Colour | Denoise | Deconv | Stretch | Finish | Total | Range | Wall |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| M31 | Mac | 16.4 | 0.4 | 0.8 | 9.9 | 11.3 | 1.0 | 0.5 | 40.9 | 40.3–44.0 | 41.42 |
| M31 | DirectML | 20.9 | 1.6 | 0.4 | 8.1 | 5.4 | 1.2 | 0.7 | 38.4 | 38.1–38.7 | 39.5 |
| M31 | CUDA | 21.0 | 1.8 | 0.3 | 8.5 | 5.0 | 1.2 | 0.7 | 38.7 | 38.4–38.8 | 39.88 |
| M42 | Mac | 9.5 | 0.4 | 0.9 | 9.1 | — | 0.8 | 0.4 | 22.3 | 20.7–24.6 | 22.52 |
| M42 | DirectML | 10.4 | 1.7 | 0.6 | 7.6 | — | 1.0 | 0.6 | 22.0 | 21.7–22.0 | 22.92 |
| M42 | CUDA | 10.3 | 1.8 | 0.6 | 8.0 | — | 1.0 | 0.6 | 22.4 | 22.1–22.8 | 23.39 |
| M81 | Mac | 1.9 | 0.4 | 0.7 | 13.5 | — | 1.2 | 0.3 | 18.0 | 16.8–19.2 | 18.11 |
| M81 | DirectML | 2.6 | 1.7 | 0.4 | 9.6 | — | 1.5 | 0.4 | 16.5 | 16.1–16.7 | 17.21 |
| M81 | CUDA | 2.7 | 1.8 | 0.3 | 10.2 | — | 1.4 | 0.4 | 17.0 | 16.8–17.0 | 17.84 |

Maximum process resident set on the Mac was 6.00 GiB. Peak Windows working set reached 12.91 GiB for DirectML and 12.96 GiB for CUDA. Whole-device NVIDIA memory sampled every 500 ms peaked at 6.05 and 10.75 GiB respectively, including the desktop and other applications. These operating-system counters are different. The Mac figure excludes some GPU allocations and the Windows figures should not be added together.

- Mac used an M1 Max with 32 GiB unified memory, macOS 27.0.1, Metal stacking, CPU background extraction and Core ML for denoising and deconvolution.
- Windows 11 Pro used an i7-10700K, 64 GiB installed RAM, an RTX 3080 Ti with 12 GiB VRAM, driver 621.47 and a Samsung 970 EVO NVMe SSD. Both builds used Vulkan for stacking. The CUDA build used CUDA 12.9 and cuDNN 9.29. The library search path was scoped to the child process.
- The Mac used its internal SSD and automatic frame budget around 8 GiB. Windows used the automatic budget around 16 GB. These compare the machines as configured. Only the two Windows arms isolate backend choice.
- The first Windows passes overlapped compilation and tests. They served as warm-ups and output checks only. The measured Windows passes ran sequentially with alternating order. Each launched a new process, forced processing and used its own project. Model downloads, installation, manual editing, optional StarNet, test builds and copying files between machines are excluded.
- Results describe three sessions on two machines. OS caching, heat and background load can change a small timing difference. The Mac had limited disk headroom. Do not generalise to other NVIDIA cards or Windows drivers.

## Input and output checks

SHA-256 matched all 2,474 subs, the five-exposure master dark, and the three upstream GraXpert models across machines. The PC had one night of M81. Only those 191 matching exposures were selected on the Mac. M31 had three nights and M42 had two. All were 30-second S30 Pro IRCUT frames. The gallery recipes were held fixed with stars kept, denoise stride 192 and a separate sky strength. M31 alone used object deconvolution at 0.5. The shared dark was warmer than the median exposures by 9.4 °C on M31, 11.9 °C on M42 and 14.8 °C on M81. This limits any assessment of absolute image quality.

| Target | Kept / total | Export width × height | Mac vs DirectML MAE | Mac vs CUDA MAE | DirectML vs CUDA MAE | Lowest luminance SSIM |
|---|---:|---:|---:|---:|---:|---:|
| M31 | 1,178 / 1,467 | 1,714 × 2,571 | 0.0492 | 0.0491 | 0.0057 | 0.999985 |
| M42 | 703 / 816 | 1,499 × 2,248 | 0.0626 | 0.0648 | 0.0176 | 0.999964 |
| M81 | 168 / 191 | 1,200 × 1,600 | 0.0363 | 0.0364 | 0.0031 | 0.999987 |

Across 36 runs, all four JPEG hashes and all four TIFF hashes agreed within each target and backend. Windows stack FITS files were byte-identical across both builds on every target. The two Windows builds produced slightly different finished pixels.

MAE is mean absolute error over all RGB samples of the finished TIFF, dividing the original 16-bit values by 257 without rounding. SSIM uses display luminance, an 11-pixel Gaussian window with sigma 1.5, standard 0.01 and 0.03 constants and no border. The JPEGs decoded at the expected dimensions. The TIFFs are more sensitive to small numerical differences than compressed previews.

For Windows against Mac, the 99th percentile absolute channel error was at most 0.347 on the 0–255 scale. The largest single-channel difference reached 19.33 on M42. The largest Mac–DirectML differences inspected on all three images were around individual stars. Only 516, 203 and 99 pixels respectively exceeded two levels in any channel on M31, M42 and M81 for that pair. Mac and Windows exports are not byte-identical.

The largest global mean channel shift from Mac was 0.011 levels. The proportion with any saturated channel changed by under 0.0001 percentage points. In the darkest quarter of the Mac image by smoothed luminance, robust high-frequency scatter changed by under 0.2%. The median ratio of aperture light on selected bright peaks differed from unity by under 0.02%. These are consistency checks on stretched images, not calibrated photometry or proof of equal faint-source recovery.

For the scatter check, select the lowest quarter after a 7-pixel sigma blur and measure 1.4826 times the median absolute deviation of the residual after a 1-pixel sigma blur. For the light check, select 17 × 17 local maxima of Mac luminance between 100 and 225 with contrast above 55 over the blurred image. Subtract the median in a 6–8 pixel annulus from a radius-4 aperture and require a reference sum over 200. This left 5,616, 1,955 and 979 peaks respectively.

## Where the differences arise

Replaying the DirectML run's raw Windows stack through the Mac from background extraction reduced Mac–DirectML MAE only to 0.0477, 0.0614 and 0.0358 on M31, M42 and M81. Changing only the stack under the Mac pipeline gave 0.0072, 0.0077 and 0.0035. Most of the discrepancy survived identical stack inputs. These effects need not add linearly.

On M42 a separate CPU-only replay from the same Windows stack put DirectML closest to that numerical reference (0.00011 MAE), then CUDA (0.01754) and the usual Mac path (0.06136). The CPU pass was a diagnostic, not a speed trial. CPU agreement does not establish the true sky.

## Verification and release risk

Each Windows build passed 126 release tests with one ignored. Packages ran from separate staging folders with copied runtime libraries. A separate strict ONNX Runtime probe used the same models, optimisation level, input shapes and batch overrides with synthetic tensors. Every provider-tagged kernel event belonged to the requested provider on each model. DirectML fused more operations, so event counts cannot be compared as work. The actual CUDA process also loaded the NVIDIA provider, cuBLAS and cuDNN libraries.

A negative control exposed a release issue. A copy of the CUDA executable with only DirectML.dll and a system-only PATH still reported CUDA in both doctor and the background stage. Module sampling found no CUDA libraries. The doctor label is chosen at compile time in `src/doctor.rs`. In `src/onnx.rs`, provider registration can fail silently under the pinned ort defaults and a successful session can receive the requested provider's label. Require registration errors to surface before trying the next provider, report the selected fallback and regression-test an absent DLL before advertising automatic CUDA detection.

## Reproduction

Use the [Windows preview plan](windows-preview-plan.md) for build commands. Use the same commit and a locked release build on the Mac. For every trial, supply one target config with the matching input paths and the same camera, crop, calibration and look settings across systems.

```text
darkroom run --work NEW_DIRECTORY --config TARGET.toml --force --stars keep
```

Check the logged frame counts, GPU backend, inference times and export dimensions. Compare decoded TIFF samples before interpreting visual differences in JPEGs. Keep paths, original logs and observing data private.

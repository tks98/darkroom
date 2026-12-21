# Ubuntu desktop and engine validation

21 December 2026 · [Linux preview](../../linux/) · [Mac and Windows reference runs](windows-gpu-benchmark.md)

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

The native window opened the finished M81 project. Both exports via GTK's save dialog matched the project files byte for byte. A nine-exposure Orion session exposed a cancellation issue. A graphics warning replaced the cancellation message after the helper stopped. The revised build at `b232290` showed per-stage progress and elapsed time, stopped the helper and confirmed cancellation on the review screen.

On the revised build, selecting a folder with a space in its name identified M42, nine 30-second exposures and the nebula look. The helper kept all nine and calibrated with 776 stars. The app displayed the finished photograph. Both the JPEG and the 16-bit TIFF saved through the native dialogs matched the corresponding project files byte for byte.

## Before a public beta

- Exercise first-run model downloads, interrupted transfers and Gaia cache misses on a networked clean install.
- Test Vulkan stacking on physical hardware and check actual CUDA selection and fallback with a CUDA build.
- Add a project library and recovery, including a test with a disconnected source drive. The current app opens completed projects only.
- Choose a distribution format and verify desktop integration, runtime dependencies and third-party notices on a second distribution.

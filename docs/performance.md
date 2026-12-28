# Performance

This page describes what makes darkroom fast on a Mac and on a Windows PC, and why. Each section names the change, what it does, how much it saved and whether it changed the output. The [benchmarks](benchmarks.md) give the full timings, and the [history](history.md) gives the order of the changes.

The two machines are:

- **Mac:** Apple M1 Max (10 CPU cores, 32 GPU cores, 32 GB of unified memory), macOS 27.
- **PC:** Intel Core i7-10700K (8 cores, 16 threads), NVIDIA GeForce RTX 3080 Ti (12 GB) and 32 GB of dual-channel DDR4-3200, with Windows 11 Pro. The subs are on a Samsung 970 EVO NVMe SSD.

All times are for the gallery's settings on three sessions from a ZWO Seestar S30 Pro: M81/M82, M42 (816 subs) and M31 (1,467 subs). Each sub is 3840 × 2160 pixels.

## Where the time goes now

Seconds from `run --to stretch`, measured on 10 December 2026 after the changes on this page. StarNet is not installed on the PC, so the table stops at `stretch`.

| Stage | M81, Mac (261 subs) | M81, PC (191 subs) | M42, Mac | M42, PC | M31, Mac | M31, PC |
|---|---|---|---|---|---|---|
| `stack` | 2.4 | 2.8 | 11.9 | 10.7 | 18.2 | 24.3 |
| `bge` | 1.0 | 2.4 | 0.9 | 2.0 | 0.9 | 2.1 |
| `color` | 0.2 | 1.7 | 0.4 | 0.6 | 0.2 | 0.4 |
| `denoise` | 11.4 | 9.0 | 9.6 | 6.9 | 10.3 | 7.4 |
| `deconv` | | | | | 14.3 | 5.8 |
| `stretch` | 0.8 | 1.4 | 0.7 | 1.0 | 0.7 | 1.1 |
| **total** | **15.8** | **17.3** | **23.4** | **21.2** | **44.7** | **41.1** |

The PC has only the first session of M81, so its M81 column has fewer subs. With `sky_strength`, denoise uses one inference pass to write two strengths. Deconvolution runs inference on both images. The Mac's M42 `stack` took 9.6 s in an earlier run the same day. In this run pass 1 took 4.9 s instead of 3.3 s. Probably part of the subs came from the SSD, not from the file cache. `deconv` is faster on the PC: DirectML on the RTX 3080 Ti against CoreML on the M1 Max.

## How `stack` works

`stack` has three parts:

1. **Pass 1 (CPU).** It reads every sub, calibrates it (master dark, flat, bad pixels), measures its stars and background, and packs it to half-precision floats (f16) in RAM.
2. **Registration (CPU).** It matches the stars of each sub to a reference sub and rejects the worst subs. The nearest-star search uses a spatial grid and preserves source order when distances tie. In the benchmarks above, registration took 0.2 to 2.4 s.
3. **The stack phase (GPU).** The output image is split into horizontal strips. For each strip, the GPU debayers and warps a window of every kept sub, then runs a winsorized sigma-clipped mean over all of them.

![How stack is built: pass 1 on the CPU, registration, and the GPU stack phase](images/diagrams/stack_overview.png)

The default frame budget is a quarter of physical memory, capped at 16 GB. On Linux with a standard cgroup v2 mount, Darkroom also considers the smallest visible `memory.max` in the process hierarchy before taking that quarter. When memory detection fails it uses 2 GiB. The cap holds up to 964 full-size Seestar S30 Pro subs as f16. When a session exceeds the budget, pass 1 uses up to half of it to retain calibrated frames. The stack phase rereads the remaining kept subs and calibrates the rows it needs.

`DARKROOM_STACK_RAM_GB` overrides the frame budget in decimal GB. Leave room for read-ahead, output images, calibration, registration and GPU buffers. With `DARKROOM_PROFILE=1`, the stack log reports logical FITS bytes reread after pass 1 (including calibration margins), rows repacked (excluding margins) and bytes read from the temporary cache. These counts include repeated requests even when the OS serves the bytes from memory.

Building a master from a folder now combines corresponding row bands across the frames. The target for decoded bands and raw input buffers together is 128 MiB, with a minimum of one row per frame. The output plane, optional bias and median samples use additional memory. Large flat sets need a separate pass to measure each bias-corrected frame's normalization across the whole image. This pass reads at least one complete frame at a time. A supplied master skips construction. See the [Phase 4 measurements](beta-4-audit.md#phase-4--low-memory-stacking-and-screen-readers).

## Changes that help both machines

darkroom has one GPU code path: the WGSL shaders in `shaders/stack.wgsl`, which `wgpu` runs on Metal on the Mac and on Vulkan on the PC.

### GPU stacking

| Change | What it does | When |
|---|---|---|
| Larger strips and read-ahead | Strips can use up to 1 GB of GPU memory instead of 256 MB. With 1,178 frames, 256 MB gave 7-row strips. Each frame's source window for a strip is 30 to 40 rows, so every source row was read and debayered about 5 times. Each frame also keeps a read-ahead block of rows, so the frames are read about once, in large pieces. M31: 80 s to 42 s on the Mac, 228 s to 104 s on the PC. Output identical. | tks98/darkroom#35 |
| One debayer kernel | The two RCD debayer passes became one kernel. A 16 × 16 workgroup loads a 22 × 22 tile of the raw mosaic into workgroup memory, and its 18 × 18 tile of green. So the green pass does not go through GPU memory. | tks98/darkroom#40 |
| Batches of 8 frames | Debayer and warp run on 8 frames per dispatch, with one parameter buffer for all frames and dynamic offsets. This removed hundreds of thousands of small buffer and bind-group allocations. | tks98/darkroom#40 |
| f16 tiled strip layout | The original implementation stored warped frames as f16 RGB (8 bytes per pixel), in tiles of 32 pixels × all frames. The stack kernel's 32 threads read one tile together. This halves the memory traffic and doubles the strip height. [Algorithm 7](#gpu-rejection-precision) keeps the layout and changes the encoding. | tks98/darkroom#40 |
| Sigma clipping without divisions | The winsorized mean used Welford's running mean, which divides once per frame. It now sums the differences from the first value and their squares, which needs only multiply-adds. Output differs by at most 0.00006, at a few pixels. | tks98/darkroom#45 |
| 32 × 8 workgroups for warp and drizzle | A row of 32 threads writes 32 neighbouring output pixels. So each group of 32 threads (a SIMD group on Apple GPUs, a warp on NVIDIA) writes one contiguous block. | tks98/darkroom#45 |
| Drizzle stack on all colours at once | The drizzle stack reads R, G and B of a frame in one load, instead of reading the frame three times. 2× drizzle on M81's 261 subs: 14.0 s to 5.7 s on the Mac, with the other changes in that PR. | tks98/darkroom#45 |
| Double-buffered readback | Two sets of readback buffers take turns. The CPU copies strip *n − 1* to the output while the GPU stacks strip *n*. The stack bind group and its parameter buffer are made once per stack. | tks98/darkroom#45 |
| Direct upload | Rayon threads write the raw rows of each frame straight into wgpu's upload buffer (`Queue::write_buffer_with`), so there is no extra copy on one thread. There are two raw-row buffers, one per strip in turn. | tks98/darkroom#46 |

The GPU loop overlaps the CPU and the GPU. While the GPU works on strip *n*, the CPU threads fill the upload buffer for strip *n + 1* and copy strip *n − 1* to the output image:

![The CPU fills and copies strips while the GPU stacks the current strip](images/diagrams/gpu_strip_loop.png)

The stack kernel is not where the time goes now. On M42 the whole stack phase takes about 3.5 s on the PC and 5 s on the Mac. The CPU waits less than 1 s of that for the GPU.

A Metal System Trace of the M31 stack on the M1 Max recorded 52 uploads of raw rows and their frame parameters. These blits occupied 1.13 s of GPU time. Only 0.05 s fell outside other darkroom GPU activity, because the upload blits overlapped the previous strip’s stack. The traced stack phase took 16.66 s, with 13.12 s spent preparing uploads on the host. That host timer includes FITS reads, calibration and packing. Instruments also recorded 52 large staging buffer allocations, totalling 30.6 GB over the run and peaking at 1.78 GB live at once. These are Metal allocation sizes. The copy timing makes a shared buffer ring more interesting as a memory experiment than as a stack speed change.

An isolated shared-buffer prototype filled the Metal storage buffers directly through wgpu. On the same M31 data, the staged path peaked at 15.72–15.90 GB of process memory footprint. The two-slot ring peaked at 13.81–13.86 GB and the three-slot ring at 14.40–14.45 GB. Wall times were 20.59–34.34 s staged, 18.20–19.79 s with two slots, and 17.87–29.83 s with three. The wider timing ranges showed up in host preparation. Waiting to map the upload buffers added about 3.6 s with two slots and 0.6–0.7 s with three. All nine FITS files, including the warm-up, matched byte for byte.

The two-slot ring is the default for regular GPU stacking on Apple Silicon. Other platforms and drizzle use staged uploads. Set `DARKROOM_STACK_UPLOAD=staged` to use staged uploads for comparison or troubleshooting. If a shared upload fails to map or the GPU reports a validation or allocation error, darkroom finishes outstanding work and retries with staging. A frame read error stops the stack immediately. The regular M42 stack (816 input frames) and a small M81 stack (24 input frames) matched the previous build byte for byte. A synthetic regression test also verifies two strips with five groups each and a staged retry after a shared upload fails.

The final M31 release-build run on the M1 Max used the default ring for 52 upload groups across 52 strips. Peak process memory footprint was 13.87 GB, saving 1.85–2.03 GB (11.8–12.8%) against the three staged runs above after warm-up. The full stack took 23.32 s wall time, including 14.87 s in the GPU stack phase. All bytes of `stack.fit` matched the staged reference.

### Pass 1 and rereading the subs

| Change | What it does | When |
|---|---|---|
| Scratch buffers per thread | Each Rayon worker keeps its read, frame and luminance buffers for all the subs it handles. Before, each sub allocated about 70 MB, about 105 GB in total for M31. | tks98/darkroom#40 |
| Sampled statistics | The background median and MAD of each colour come from a 16-pixel grid (32,000 to 65,000 samples per colour) instead of a 4-pixel grid. The linear stack came out 2% darker on M31. After colour calibration all three colours are 2.3% lower by the same amount, so the colour is unchanged. | tks98/darkroom#46 |
| Bad-pixel median | The median of the 4 neighbours of a bad pixel uses a fixed min/max network instead of a sort. Output identical. | tks98/darkroom#46 |
| Pass 1 in blocks of rows | See below. Output identical. | this change |
| Reread the subs instead of a temporary file | See below. Output identical. | this change |

#### Pass 1 in blocks of rows

Pass 1 used to work on each sub in whole-frame steps: decode the 16-bit FITS data to f32, calibrate, measure, then pack to f16. Each step read the whole 33 MB f32 frame from RAM and most wrote it back. With the master dark, that is about 250 MB of memory traffic per sub.

Before, with four whole-frame steps:

![Pass 1 before: four whole-frame steps through a 33 MB frame in RAM](images/diagrams/pass1_before.png)

After, in blocks of 32 rows:

![Pass 1 after: a loop over 32-row blocks that stays in the CPU cache](images/diagrams/pass1_after.png)

Now pass 1 decodes, calibrates, samples the statistics, bins the luminance and packs 32 rows at a time. 32 rows with their margins are about 0.6 MB, which stays in the CPU cache, so each pixel goes through RAM about once. Only star detection still works on the whole frame, and it uses the 2 × 2 binned luminance, a quarter of the size. Bad-pixel repair reads 2 rows above and below, so each block also calibrates a 2-row margin (`calibrate_cfa_rows`). This gives the same result as calibrating the whole frame.

The stack phase reads the subs again in the same way. It reads a window of about 440 rows of each sub from the file in one piece. Then it decodes, calibrates and packs the window 32 rows at a time.

The output is bit-for-bit the same as the whole-frame steps. A unit test compares the two, and `DARKROOM_PASS1=whole` still runs the old steps.

| | before | after |
|---|---|---|
| M42 pass 1, PC | 11.9 s | 5.0 s |
| M31 pass 1, PC | 19.4 s | 7.8 s |
| M31 stack phase, PC | 21.6 s | 13.4 s |
| M42 pass 1, Mac | 6.6 s | 3.3 s |

#### Frames over the RAM budget

![What stack does when the frames do not fit the RAM budget](images/diagrams/overflow.png)

When the frames do not fit the RAM budget, there are two choices. Pass 1 can write them to a temporary file next to the output, or the stack phase can read the subs again. On the PC, writing M31's 24 GB took 89 thread-seconds and made pass 1 91 s long, so the PC always read the subs again. On the Mac, APFS wrote the file at SSD speed, and the temporary file was faster at the time.

With the block-wise reread, reading the subs again became faster on both machines. M31's `stack` takes 17 to 21 s instead of 26 s on the Mac, and 23 s instead of 108 s on the PC. Rereading uncached subs is the default everywhere, and `stack` writes nothing to disk except its output. `DARKROOM_STACK_OVERFLOW=tempfile` still selects the temporary file.

#### Partial RAM cache for large stacks

The FITS reader reuses raw and decoded scratch across concurrent readers. Only calibrated read-ahead windows stay attached to individual frames. On an overflow run, retaining some frames from pass 1 also avoids rereading and recalibrating them.

On the M1 Max, a profiled M31 stack with 1,467 inputs and 1,178 kept frames took 21.14 s against 23.59 s before the change. FITS window reads dropped from 6,188 to 3,212. Peak process memory footprint rose from 13.1 to 15.8 GB as the process retained more calibrated frames. The output FITS files were byte-identical.

#### Sizing the frame cache to the machine

On 12 December 2026 I compared the fixed 16 GB budget in `11219b4` with the automatic budget on a 32 GiB M1 Max. Both release builds used the two-slot Metal ring. These are single runs with the same settings and inputs. The time is the full stack stage from the pipeline timing summary. The peak is the macOS process memory footprint reported by `/usr/bin/time -l`.

| Target | Kept / total | Fixed time | Automatic time | Fixed peak | Automatic peak |
|---|---:|---:|---:|---:|---:|
| M31 | 1,178 / 1,467 | 18.3 s | 16.4 s | 13.86 GB | 8.85 GB |
| M42 | 703 / 816 | 10.8 s | 10.6 s | 15.06 GB | 9.00 GB |

Both FITS files matched byte for byte. Peak footprint fell by 36% and 40%. A repeat with the final release build took 16.1 s at 8.85 GB for M31 and 8.5 s at 8.95 GB for M42. Both outputs again matched the originals byte for byte. The timing differences need more paired measurements before drawing conclusions about speed. In particular, M42's GPU loop rose from 5.14 to 6.31 seconds as it reread frames. The automatic budget kept 258 frames during pass 1 for both targets. Read-ahead uses up to a quarter of the frame budget, capped at 4 GB. A request can need a larger window, which is released after that read.

The budget covers the frame cache. The output image, GPU buffers and scratch space also need memory. CPU stacking now warps each source band before releasing it. For 1,500 rotated frames and 3,406 output columns, 13 rows of warped RGB and weights occupy 1.06 GB. The previous calculation held 21.95 GB of source RGB at an eight-row strip for rotations from −10° to +10°. Those are calculated buffer sizes. CPU drizzle splits large source windows across the output width.

### Star counts

`inspect` measures star shape and counts stars in the same detection pass. It uses up to 200 stars from the first 400 candidates for shape, then continues counting up to 2,000 accepted stars. Stacking does the extra counting when `keep_stars` is below 100 or you request a [framing report](tuning.md#preview-the-crop-and-frame-selection).

On 24 M81 subs on the M1 Max, the median time reported by `inspect` fell from 61.5 to 49.4 ms over five warm pairs with alternating run order. All JSON fields except elapsed time matched. This measures inspection on a small, warm set.

### Framing preview

`stack --report-only` reuses calibration, star detection and registration. It skips packing and caching calibrated frames, GPU uploads and integration. In one release run per target on the 32 GiB M1 Max, including `--report-frames` and redirecting stdout to a file, `/usr/bin/time -l` measured the following wall times and peak process memory footprints.

| Target | Subs | Kept | Preview time | Peak memory |
|---|---:|---:|---:|---:|
| M31 | 1,467 | 1,178 | 6.06 s | 375 MB |
| M42 | 816 | 703 | 3.42 s | 372 MB |

With `stack --report` the stack runs as usual. On both targets, Metal produced byte-identical `stack.fit` files with and without the report and against the saved outputs from `20dfebc`. The report holds registration fixed. To integrate the wider rectangle, use `--framing coverage`.

In a separate Metal check the coverage stacks retained 1,178 frames on M31 and 703 on M42. M31 grew from 1714 × 3376 to 1732 × 3388 (+1.41%) and M42 from 1499 × 3481 to 1671 × 3487 (+11.67%). Both stacks had finite pixels throughout and no empty RGB pixels. Peak process memory was 8.85 GB on M31 and 8.94 GB on M42, each measured once. The default `min` outputs still matched `20dfebc` byte for byte.

After aligning by canvas offset, every M31 sample in the common field was identical. M42's extra sky changed the minimum used for global scaling. On a 0–1 scale the largest difference was 0.0000195. After fitting one scale and offset across all channels the largest residual was 0.0000000631.

### Coverage and rejection maps

On 12 December 2026 I compared the merged framing change (`08f2dff`) with [diagnostic maps](tuning.md#coverage-and-rejection-maps) off and on. These are medians of three release runs per case on the 32 GiB M1 Max with the default Metal upload ring, `min` framing and the same inputs. Run order varied. Time covers the full stack stage, including writing the files. Memory is peak process footprint from `/usr/bin/time -l` in decimal MB.

| Target | Merged main | Maps off | Maps on | Peak MB, main / off / on | Extra FITS on disk |
|---|---:|---:|---:|---:|---:|
| M31, 1,178 of 1,467 | 15.5 s | 15.5 s | 15.3 s | 8,854 / 8,855 / 8,872 | 278 MB |
| M42, 703 of 816 | 8.5 s | 8.3 s | 8.7 s | 8,986 / 9,001 / 9,029 | 250 MB |

Timing ranges overlapped for each target. Enabling maps raised median peak footprint by 17 MB on M31 and 28 MB on M42. The GPU counts rejections in the final clipping loop. The writer streams strips into four planar FITS files. With maps off the GPU has no diagnostic buffer or readback.

All 18 `stack.fit` files matched their respective merged baselines byte for byte. The four maps also matched across repeats and on an additional M42 run with staged uploads. Every colour sample in the default crops accounted for all selected frames when adding accepted, low and high counts. With `--framing coverage` on M42, 700 frames covered the whole crop and the other three overlapped different areas. Each pixel received 701 to 703 frames before clipping.

### Measured coverage crop

[`stack --crop-coverage 95`](tuning.md#crop-by-measured-coverage) integrates the full bounding box. Each strip supplies the minimum pre-clipping frame count across RGB for every pixel with an accepted sample in each colour. A single 32-bit count per pixel survives readback. A histogram search finds the largest qualifying upright rectangle in linear time with one row of scratch space. The crop copies rows in place. No diagnostic FITS files are needed.

Each field had one paired release run on Metal with the default shared ring and map files off. Times cover the stack stage. Peaks are macOS process footprints from `/usr/bin/time -l` in decimal GB.

| Target | Default | 95% crop | Default peak | Cropped peak | Area gained |
| --- | ---: | ---: | ---: | ---: | ---: |
| M31 | 15.4 s | 20.1 s | 8.86 GB | 8.86 GB | 9.08% |
| M42 | 9.1 s | 10.9 s | 8.99 GB | 8.76 GB | 16.75% |

On the 32 GiB M1 Max, the default FITS and skip records for both fields matched the previous build byte for byte. Each 95% crop matched the corresponding slice of the full `max` image exactly. Saving maps gave identical cropped files, and staged uploads also matched on M42.

Both crops contained the entire default field. The added area had a median effective count of 1,146 frames on M31 and 696 on M42, averaging the colours at each pixel. The original area had medians of 1,149 and 697. Every pixel in the new rectangles had an accepted sample in every colour.

I compared 32 × 32 sky tiles entirely inside the new strips with tiles in the outer 160 pixels of the original field, all from the same linear image. I used the darker half of tiles by median green intensity and measured the median absolute deviation of adjacent differences in green. Median variation was 2.3% higher in the added area on M31 (203 new tiles, 762 original) and 0.8% higher on M42 (360 new, 659 original). Sky structure and noise both affect this comparison.

A 64-sub M42 sample exercised the mosaic plate-solving path on a single pointing and, separately, 2× drizzle with `pixfrac = 0.8`. Both retained 55 frames. The mosaic crop at 95% kept 1695 × 3449 pixels and preserved the shifted WCS. This did not test separate mosaic pointings. In drizzle the weakest colour peaked at 32 samples. At 25% every pixel in the 3692 × 7393 crop had at least eight samples per colour before clipping. At 95% no 2 × 2 patch qualified. The command returned an error and left the previous FITS intact.

### AI models

A strength-only M42 denoise rerun took 1.68 s using the saved prediction and 9.22 s with fresh CoreML inference. The target and sky FITS files were byte-identical.

The prediction cache now verifies its header and pixels with SHA-256. In an M42 release check, changing one finite float in the file caused a fresh prediction. Both output files matched the clean reference byte for byte. Deconvolution checks the sky FITS header and data length before starting the target. A truncated M42 sky file previously caused 32 target calls on each of two graphs. It now fails before either graph runs.

| Change | What it does | When |
|---|---|---|
| Denoise stride 192 | `denoise` steps its 256-pixel tiles by 192 pixels instead of 128 and blends the overlap with a cosine weight. That is about half as many tiles, and half the time. The finished image differs from stride 128 by about 1 level out of 255, as even grain. | tks98/darkroom#42, default since tks98/darkroom#44 |
| Overlap the CPU and the model | While the model runs on batch *n*, other threads blend batch *n − 1* into the output and prepare batch *n + 1*. `deconv` does the same per tile. `denoise` writes its two outputs at the same time. Saves about 0.5 s per stage. Output identical for `denoise`. For `deconv` it differs by at most 0.000003. | tks98/darkroom#45 |

## Mac (Apple Silicon)

### Memory bandwidth

The M1 Max has about 400 GB/s of memory bandwidth, about ten times the PC's. So whole-frame passes cost little on the Mac. Before the block-wise change, the CPU work of pass 1 was 6 to 8 times faster per sub than on the PC. Working in blocks still saved about half of pass 1 on M42.

### NEON

| Change | What it does | When |
|---|---|---|
| f16 packing | `pack_cfa_f16_neon` clamps to the f16 range and converts 8 floats per loop with the `fcvtn` and `fcvtn2` instructions. It rounds to nearest even, as the scalar `half` code does. A unit test checks that the two agree bit for bit. It runs when the CPU reports the `fp16` feature. | tks98/darkroom#45 |
| FITS decoding | Unsigned 16-bit FITS data is byte-swapped (`vrev16q_u8`), offset and divided by 65535 eight values at a time. The division is IEEE-exact, so the result is the same as the scalar code. | tks98/darkroom#45 |

### Hardware SHA-256

Apple Silicon builds use the Arm SHA-256 instructions through RustCrypto. On the M1 Max, verifying both cached deconvolution model files took about 0.30 s against 1.68 s with the software path. In comparable warm runs, M31 deconvolution took 11.11 to 11.55 s against 12.44 s. The digests and FITS outputs matched byte for byte.

### CoreML

On macOS, `bge` uses ONNX Runtime's CPU provider for its single 256-pixel tile. `denoise` and `deconv` use ONNX Runtime's CoreML execution provider with these settings:

- `MLProgram` model format, and `CPUAndGPU` compute units. The Neural Engine was no faster for these models.
- Static input shapes, `FastPrediction` and low-precision accumulation on the GPU. Together with the model cache, they cut the warm load from 1.1 s to 0.3 to 0.4 s (tks98/darkroom#40).
- A model cache under darkroom's cache folder, so later runs skip CoreML's 2 to 3 s compile (tks98/darkroom#35). The cache is keyed by the model's path, size and date.
- A fixed batch size of 8 for `denoise` (1 on Macs with at most 8 GiB of physical memory in Beta 4 development) and a dimension override of 3 for `deconv`'s symbolic batch size, one entry for each color channel of the tile.

The `deconv` override is important. CoreML runs only models with fixed shapes. Without the override, ONNX Runtime ran the whole deconvolution model on the CPU, and the stage took 187 s instead of 15 s. The log still said CoreML (tks98/darkroom#43). After any change to an ONNX session, compare the time per tile in the stage log with the time before.

`denoise` on CoreML is limited by the GPU: the model takes nearly all of the stage's time. Other compute units, batch sizes of 4 and 16 and other CoreML options were not faster (tks98/darkroom#35).

#### CoreML deconvolution upsampling

To verify the graph numerically with an already installed upstream model, run `cargo test --release --locked deconv_cpu_parity -- --ignored --nocapture`. This offline test checks both model hashes and compares finite CPU outputs on texture, bright edges and an impulse. The maximum absolute error on the M1 Max was 2.24 × 10⁻⁷ against a tolerance of 10⁻⁵.

Darkroom replaces the five stride-two 4 × 4 transposed convolutions in GraXpert object deconvolution 1.0.1 for CoreML. Each replacement uses four 2 × 2 convolutions with different padding, then interleaves the four outputs with ONNX `DepthToSpace`. The rewrite reorders the original weights by output pixel position and reuses the biases.

| Deconvolution on the M1 Max | Original | Four-phase rewrite |
|---|---:|---:|
| M31, target and sky | 16.02 s | 11.26 s |
| M42, target and sky | 14.21 s | 10.31 s |

The tests used warm CoreML model caches, strength 0.5 and a fixed 3.2 px PSF. Both target and sky FITS files matched byte for byte on both inputs. ORT kept the rewritten graph in one CoreML partition. A second rewrite packed the four phases into a single convolution with a crop per phase. It took 11.83 s on M31, with identical output. In a separate warm M31 pair, peak process memory footprint was 2.46 GB for the original and 2.49 GB for the four-phase rewrite. The table uses the prototype build. The release build automatically derives the same graph and verifies the model hashes. On M31, deriving the graph took 1.8 s, the first run with an empty cache took 14.54 s, and a warm run took 12.16 s.

On DirectML the prototype took about 5.5 s against 5.8 s for the upstream graph. The largest pixel difference was 9.54e-7 on a 0–1 scale. DirectML uses the upstream graph.

### Metal through wgpu

The Mac runs the same WGSL shaders as the PC, through wgpu's Metal backend. Several of the shader changes above target Apple GPUs. The 32-pixel tiles and the 32 × 8 workgroups match the 32-thread SIMD groups of the M1. They also suit NVIDIA's 32-thread warps.

## Windows PC

### What profiling showed

`DARKROOM_PROFILE=1` adds up the time of each step of pass 1 and of the GPU loop. With the whole-frame pass 1, it showed these times per sub, in milliseconds of one thread. The PC numbers are from M42, and the Mac numbers from M81's 261 subs.

| Step | PC | Mac |
|---|---|---|
| read FITS | 85 | 22 |
| calibrate | 51 | 7 |
| stars and statistics | 42 | 6 |
| pack to f16 | 63 | 7 |

The GPU was not the limit: the CPU waited 0.9 s for it on M42 and 1.7 s on M31. Three tests then found the cause:

- **Threads.** Pass 1 on M42 took 12.3 s with 4 threads, 11.0 s with 8 and 11.9 s with 16. More cores did not help, so the work was not limited by computation.
- **CPU-specific build.** A build with `-C target-cpu=native` (AVX2, FMA, F16C) took 12.5 s against 12.8 s. Only packing got faster.
- **Disk.** One thread read all 816 M42 subs (12.6 GB) in 2.4 s, at 5 GB/s from Windows' file cache. Windows Defender's real-time scan was on and did not slow the reads.

![The three tests that showed pass 1 on the PC was limited by memory bandwidth](images/diagrams/pc_diagnosis.png)

So pass 1 on the PC was limited by memory bandwidth. Dual-channel DDR4-3200 gives at most 51 GB/s, and about 200 GB went through it for M42. The block-wise pass 1 fixed this (see above).

### F16C packing

The default x86-64 target does not include the F16C instructions, because some older CPUs do not have them. So the `half` crate converted to f16 in software, which took 63 ms per sub. `pack_cfa_f16_f16c` now uses `vcvtps2ph` on 8 values at a time when the CPU reports AVX and F16C at run time. It clamps first and rounds to nearest even, so it agrees with the scalar code bit for bit. Other CPUs use the scalar code. This keeps the release binary working on any x86-64 CPU.

### GPU and AI backends

- wgpu picks the Vulkan backend for the RTX 3080 Ti. `stack` and `doctor` reject software adapters such as WARP: they are slower than the CPU stacker, and WARP crashed in the stack shaders on GitHub's runners (tks98/darkroom#43).
- The AI models run on DirectML by default. The CUDA build (`--features cuda`) was no faster on this card, so the release binary uses DirectML. The RTX 3080 Ti runs `denoise` about 1.5 times as fast as the M1 Max and `deconv` about 2.5 times as fast.
- The DirectML build links against `DirectML.dll`. If the DLL is not next to `darkroom.exe`, Windows loads its own copy from System32. On the test PC that copy is version 1.15.6, which works.

### Disks

Before these changes, the first PC runs had the subs and the work folder on a SATA hard disk. Pass 1 took 32 s for M81 and 127 s for M42, against 3.4 s and 15 s from the NVMe SSD. M31 took 521 s with the temporary file on the hard disk. The stack now reads the subs twice when they are over the RAM budget, so the disk's speed counts twice. Keep the subs on an SSD.

## Tried and not kept

| Idea | Result |
|---|---|
| Native Metal backend with its own shaders (tks98/darkroom#47) | About 0.45 s faster on M81's stack, but slower with 2× drizzle (6.0 s against 5.5 s). It also needed a second copy of every stacking shader. Closed. |
| Deconvolution with two or four tiles per model call | Warm M31 runs on CoreML took 16.1 s with one tile, 16.0 s with two, and 42.4 s with four. Two tiles increased peak memory footprint from 2.5 to 3.9 GB. Four increased it to 9.0 GB. The stage keeps one tile per call and reuses the input buffers. |
| Skipping the deconvolution of the sky version (tks98/darkroom#47) | Saved about 7 s on M31, but stars outside the galaxy came out softer than stars inside it. Closed. |
| `-C target-cpu=native` on the PC | No gain once memory bandwidth was the limit. Not used: the release binary must run on any x86-64 CPU. |
| Faster drizzle | 2× drizzle shows no new detail on Seestar data, where stars are about 3.8 pixels wide at 3.68″ per pixel. Not worth more work. |
| GPU timestamp queries | Not added. The CPU waits only 1 to 2 s for the GPU in a whole stack. |
| Other CoreML compute units and batch sizes for `denoise` | No faster. Static shapes and `FastPrediction` alone made `denoise` slower in tks98/darkroom#35, but help together with the model cache. |

## How to measure

- `DARKROOM_PROFILE=1` prints the time of each step of `stack`, added up over all threads. A step that runs on 16 threads can add up to 16 s per second.
- `DARKROOM_PASS1=whole` runs pass 1 in whole-frame steps, to compare.
- `RAYON_NUM_THREADS=N` limits the CPU threads. If fewer threads are as fast, the work is limited by memory or by the disk.
- `DARKROOM_STACK_RAM_GB` and `DARKROOM_STACK_OVERFLOW` change the RAM budget and what happens beyond it.
- On macOS, `sample <pid>` shows where a running `darkroom` spends its time. The changes in tks98/darkroom#46 came from it.
- For `denoise` and `deconv`, compare the time per tile in the stage log. A model that falls back to the CPU still says CoreML or DirectML in the log. Each tile then takes 10 or more times as long.

### Optional colour smoothing

With `[finish] chroma` enabled, the filter works on the cropped image and holds three extra float32 values per pixel, about 53 MB for the 1714 × 2571 M31 export. It visits at most 81 neighbours per pixel. On the M1 Max one release finish run on M31 took 1.2 s at 0.6, compared with 1.1 s with the filter off. These are single runs including export. At zero the allocation and filtering are skipped.

### macOS live drafts

The Mac workspace estimates slider changes on the last completed image. Full-resolution finishing and export still use the Rust pipeline. On an M1 Max, the prototype took 1.7–3.6 ms per warm draft across M31, M42, M81 and M110. The range covers the median of 12 runs for each field and slider, including GPU readback. It excludes initial shader compilation, source upload and SwiftUI presentation.

For each control, compare the draft with a full Rust render using the same change from the saved settings. Resample both to 256 × 512 in sRGB and take the mean absolute difference over RGB, on a 0–255 scale. This is a whole-field check. It can miss conspicuous errors at individual stars.

| Control change | Mean absolute difference across the four fields (range) |
| --- | ---: |
| Midtone level +0.05 | 0.31–0.75 |
| Saturation +0.25 | 0.16–1.71 |
| Colour noise reduction +0.60 | 0.12–0.20 |
| Black point +0.02 | 2.22–2.62 |
| Green removal +0.15 | 0.02–0.20 |

A display-space sharpening estimate was farther from the full result than the unchanged image on all four targets. Star gamma and highlight compression also failed that comparison on some targets. Those controls use the full renderer only. The remaining approximations were closer than the unchanged image in these trials. Reversing an earlier change, especially saturation or smoothing, can be less accurate because the displayed image has already lost information.

## Beta 1 editing previews

The Mac helper keeps one Rust experiment for repeated local edits. Its key includes resolved Finish parameters and SHA-256 digests of the stretched and optional starless TIFFs. It checks them again after a fresh Finish render. The base is rounded to TIFF16 precision in memory before editing. Each request writes one preview TIFF. The regular pipeline still writes both TIFF and JPEG. Automatic masks are calculated only when needed. The 192 MiB retention limit covers the reference and two masks, excluding transient allocations, the app's image and output buffers.

On the development Mac, an alternating Alpha 14 and Beta 1 comparison used finished M31 and M42 projects from multi-night samples and M81 and M110 from linear stacks. Each row gives one first Beta render and the median of seven subsequent requests with the same Finish settings. The seven requests included neutral, curves, inverted mask, subject detail, subject light, mask display and crop. Times include helper communication, rendering, writing and reading the TIFF. They exclude SwiftUI debounce, decoding and display. The Beta helper was already running. These are single-session measurements.

| Project | First Beta render | Alpha 14 median | Beta 1 median |
|---|---:|---:|---:|
| M31 | 358 ms | 427 ms | 44 ms |
| M42 | 304 ms | 390 ms | 37 ms |
| M81 | 298 ms | 434 ms | 65 ms |
| M110 | 270 ms | 451 ms | 62 ms |

All 40 TIFF comparisons matched byte for byte, including a change to Finish saturation and a return to the previous settings. A first automatic mask or a change to Finish still costs more than moving a curve on a cached frame. On M81, the first request requiring automatic masks took 192 ms.

### Beta 1 processing previews

On macOS the processing page reuses a selected exposure thumbnail during stacking. A separate utility-priority helper samples completed RGB FITS products at stage transitions. It reads one row per output row per channel, averages horizontal bins and applies a temporary linked stretch to linear data. The longest side is at most 512 pixels. The helper uses one Rayon worker and returns a JPEG through a pipe. It writes no preview files. Newer previews supersede unfinished ones, and the pipeline never waits for them.

On an M1 Max with the 1,499 × 3,492 M42 sample, standalone helper invocations took 0.56 seconds for the first launch and about 0.10 seconds each thereafter, with 10–12 MB peak resident memory per process. An instrumented Mac workspace run with 36 lights showed the first exposure, stack, background correction, colour calibration, denoise and stretch in 13.6 seconds overall. The final TIFF matched build 16 byte for byte. This measures one run, not the difference in processing time with previews disabled.

### Automatic mosaic framing

Only automatic mosaics need the extra depth pass for framing. Integration reuses the diagnostic strip to accumulate one 32-bit count per canvas pixel. No diagnostic FITS files are written unless requested. A second 32-bit count per wide-crop pixel records the weakest sample support across the rotation kernel. Both arrays are released before RGB resampling. On the 4,126 × 3,408 Heart canvas these two arrays total about 84 MB while they coexist. This excludes the strip and the image buffers.

The [Heart check](history.md#s50-colour-and-shallow-mosaic-edges) reduced denoise work from 208 to 140 tiles at stride 192. Single fields and explicit `mosaic_crop` modes `rotate`, `rect` and `none` keep their previous processing paths. An explicit `crop_coverage` still takes precedence and uses its own measured upright crop.

## Windows CPU denoising on low-memory systems

The Windows CPU path and CPU fallback now run one GraXpert 3.0.2 tile per inference. DirectML and CUDA still use eight. On the i7-10700K, the same 12-frame M42 SPCC input (180 tiles, stride 192, forced CPU) gave these process peaks, sampled every 250 ms.

| Tiles per batch | Peak working set | Peak private bytes |
|---|---:|---:|
| 8 | 8.87 GB | 10.41 GB |
| 1 | 1.43 GB | 1.50 GB |

These are single runs. Compilation overlapped both runs, so the timings do not establish a speedup. Both denoised FITS images differed by at most 2.99 × 10⁻⁸ in linear sample value. After stretching and finishing, the maximum absolute change was 2 out of 65,535 and the mean was 0.0064 or less. Windows denoise records use version 4 to account for the rounding change.

## Linux CPU denoising

On the [Ubuntu test VM](releases/linux-engine-validation.md), the eight-tile M81 denoise process hit the 4.5 GiB job limit on the first batch. One tile per batch let the same saved colour result finish. Denoising took 580.1 s for 220 tiles, including model setup. The resumed job peaked at about 2.37 GiB in the memory controller. This does not include stacking. The failure gives a lower bound on the original memory requirement and no completed runtime for a speed comparison.

Linux uses the single-tile CPU shape for automatic CPU selection, explicit CPU selection and the fallback after CUDA fails to initialise. Successful CUDA sessions retain eight tiles. The [Intel Vulkan stack test](releases/linux-engine-validation.md#intel-vulkan) covers real exposures. The [WSL 2 test](releases/linux-engine-validation.md#cuda) exercised NVIDIA inference with CPU stacking.

## Beta 2 engine measurements

The local comparison used release builds on a 32 GiB M1 Max against the preceding input-protection build (`8212a4f`). Each command ran in a separate process. Memory is the peak process footprint from macOS `/usr/bin/time -l`, in MiB. It does not isolate GPU allocations.

### Denoise and stretch

The same saved linear colour image went to both builds for each target. These are independent stage checks, separate from the full-session stacks below. A first CoreML run at stride 192 populated the prediction cache. The table gives medians of three alternating runs per build with target strength 0.6, sky strength 0.85 and deconvolution off.

| Target and operation | Previous time | Beta 2 time | Previous peak | Beta 2 peak |
| --- | ---: | ---: | ---: | ---: |
| M31 cached denoise | 0.45 s | 0.19 s | 514.1 | 150.5 |
| M42 cached denoise | 0.43 s | 0.18 s | 461.9 | 140.3 |
| M31 dual stretch | 0.74 s | 0.53 s | 481.5 | 330.7 |
| M42 dual stretch | 0.66 s | 0.48 s | 552.0 | 298.1 |

Denoise checks the prediction before fetching the model, releases the input planes after conversion and streams the blends into the atomic FITS writer. Each writer converts at most 1,048,576 samples at a time. The first inference still dominates memory. Single uncached runs peaked at 4,054 and 3,902 MiB on M31 and 3,954 and 3,890 MiB on M42, previous and updated builds respectively.

Dual stretch keeps two display images, blends into the target and preserves FITS row order on output. It skips two intermediate float FITS and two 16-bit TIFF files. The denoised target and sky files, stretched FITS, TIFF, JPEG, mask and both previews matched byte for byte. Both final JPEG and TIFF exports also matched with `--stars keep`. At zero strengths, pixels matched exactly and the history now records that inference was skipped.

### Stack memory

The two-slot Metal upload ring remains unchanged. Debayer scratch now uses up to eight frames per dispatch according to the largest required band and the device binding limit. A 3840 × 2160 full-height band needs 63.28 MiB per slot. A 128 MiB binding fits two. A rotated synthetic Metal test forced eight, two and one slot with identical pixels and all four diagnostic maps. The engine selects CPU before processing strips if even one band or output row cannot fit. I/O failures still surface as errors.

Three alternating runs per release executable used the same multi-night S30 Pro lights, standard quality cuts, 1× minimum framing, automatic RAM budgeting, Metal shared uploads, profiling and a fresh work directory. Each repeat matched its own build's stack file byte for byte. The table gives median wall time and process footprint.

| Field | Retained | Previous wall | Beta 2 wall | Previous peak (MiB) | Beta 2 peak (MiB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| M31 | 1,178 / 1,467 | 15.65 s | 15.25 s | 8,447 | 8,412 |
| M42 | 703 / 816 | 8.51 s | 8.49 s | 8,594 | 8,549 |

The M31 runs ranged from 15.22 to 16.95 seconds across builds. These small differences do not establish a stacking speedup. The main measured savings came during strength changes and stretching. Both builds used the same available 30-second dark. It was 9.4 °C warmer than the median M31 exposure and 11.9 °C warmer for M42. The comparison checks engine consistency with fixed calibration.

## GPU rejection precision

Stack algorithm 7 keeps the eight-byte scratch and strip slots. Most RGB samples now use three signed 19-bit values with one six-bit exponent and a format flag. Separate half floats still encode extreme channel ratios, missing pixels and feather weights below one. The CPU computes the small diagonal terms of the warp relative to the identity in double precision. The GPU interpolates from the fractional displacement before adding it to the integer pixel index. Calibrated CFA storage, the upload ring and drizzle are unchanged.

The nine-light M42 check isolated two sources of rounding. Simulating both intermediate half-float writes on CPU reduced disagreements with the old Metal rejection counts from 27,380 to 2,898. With the original CPU as reference, higher precision RGB alone left 1,412 differences. Computing the displacement on GPU reduced that to 1,048. Subtracting the identity component before narrowing the coefficients reduced it to 235. This uses the union of the low and high count differences from `stack --maps`, counting each colour separately.

Release builds on M1 Max used the same inputs in new work directories. The short tests used five warm alternating runs each without maps. Median wall time rose from 215 to 224 ms on M42 and from 252 to 265 ms on M31. For the full sessions below, each Metal build ran once with the same dark, quality cuts and minimum framing as in [the previous memory check](#stack-memory). The timings cover the stack phase after registration. Peak process footprint changed by less than 7 MiB on each field.

| Field | Retained | Metal phase, 6 → 7 | Mean absolute difference from CPU × 10⁶, 6 → 7 | Samples differing by more than 0.0001, 6 → 7 |
| --- | ---: | ---: | ---: | ---: |
| M42 | 703 / 816 | 5.38 → 5.67 s | 0.617 → 0.012 | 319 → 3 of 15,654,057 |
| M31 | 1,178 / 1,467 | 9.32 → 9.85 s | 0.403 → 0.009 | 118 → 3 of 17,359,392 |

These are individual RGB samples from the linear FITS files. The largest remaining absolute differences were 0.000273 on M42 and 0.000276 on M31. The extra precision cost about 5–6% in the Metal phase in these runs. End-to-end stack time varied in both directions. See the [finished M42 comparison](releases/beta2-desktop-checks.md#rejection-follow-up-on-stack-algorithm-7) and [mosaic measurements](releases/mosaic-validation.md) for the limits of the improvement.

## Import and desktop responsiveness after the Beta 2 candidates

The following measurements compare a local optimization branch with the [Beta 2 installer source](https://github.com/tks98/darkroom/tree/15d5aff7562ab52f7266f51d0d241682fcfca45d). They use release builds on the M1 Max above. The draft installers do not contain these changes.

### Opening an exposure folder

CLI inspection and desktop import now use the stacker's 32-row calibration code. Only bad-pixel repair needs the two extra rows on either side. Inspection builds the 2×2 luminance samples once for both star counts and thumbnails. Callers that request the original calibrated sensor pixels still receive them. Quality scoring, duplicate detection and the selection digest cover the same inputs.

The private helper can limit the review response. Mac keeps individual frame reports and JPEGs. Linux requests first, middle and last previews with the original frame indices. Windows requests the totals without frame reports or images. This has no effect on which frames go into the stack.

| 96 full-size lights | Previous scan | Full review | Linux request | Windows request | Peak footprint, previous → full |
|---|---:|---:|---:|---:|---:|
| M31 | 630 ms | 500 ms | 500 ms | 480 ms | 581 → 263 MiB |
| M42 | 720 ms | 540 ms | 540 ms | 540 ms | 608 → 299 MiB |

Each value is the median of three warm helper processes after one initial pass per mode, reversing the order each round. M31 used no dark and M42 used a 30-second master. These are Mac helper timings, including process launch and writing the response. The Windows and Linux columns measure their respective requests on the same Mac. The complete results matched, including every preview, metric and flag. On M31 the response fell from 1,005,579 bytes to 31,767 for Linux and 616 for Windows. All shared fields and requested thumbnails matched.

Two additional passes per build opened each complete multi-night session with its 30-second dark. The full helper response matched byte for byte. M31 had 92 flagged exposures out of 1,467. M42 had 15 out of 816. The following ranges show both runs because filesystem caching can make a large difference.

| Full review | Previous seconds | Updated seconds | Previous peak (MiB) | Updated peak (MiB) |
|---|---:|---:|---:|---:|
| M31 | 5.42–5.58 | 4.33–4.35 | 678–712 | 340–361 |
| M42 | 3.00–3.09 | 1.79–2.81 | 657–658 | 315–319 |

On the 96-frame selections, the standalone `inspect --json` command took 180 → 130 ms for M31 and 290 → 170 ms for M42. These are medians of three alternating warm runs after an initial pass. The JSON reports matched after excluding elapsed time.

### Processing and editing

Background extraction releases the planar FITS data after conversion and corrects the interleaved pixels in place. Gaussian filters visit contiguous pixels in the original tap order. The box filter maintains one running sum per column instead of transposing the frame twice. Finish avoids a copy with HDR off and skips a target mask when keeping stars with neutralization off.

| Standalone command | Previous time → new | Previous peak → new |
|---|---:|---:|
| M31 background extraction | 490 → 410 ms | 859 → 711 MiB |
| M42 background extraction | 410 → 390 ms | 777 → 655 MiB |
| M31 finish | 530 → 510 ms | 710 → 649 MiB |
| M42 finish | 420 → 410 ms | 566 → 518 MiB |

These are medians of five alternating pairs after warmup, using the process footprint from macOS `time -l`. Each stack used nine 30-second S30 Pro exposures without a dark or StarNet. Finish used HDR 0.5 and chroma 0.6. Background maps, corrected FITS, JPEGs and TIFFs matched byte for byte. Timing ranges overlap. The memory savings were more consistent.

The same two projects ran through the persistent editing helper with a fresh process for each sequence. Median time to the first HDR preview fell from 459 to 438 ms on M31 and from 360 to 342 ms on M42. Changing saturation after a mask and subject detail edit took 414 and 321 ms respectively, down from 444 and 347 ms. Five warm sequences per build produced identical 16-bit previews. These times include the helper writing the TIFF and exclude UI scheduling and display.

Full CLI runs used the galaxy and nebula presets with stars kept, Metal stacking and Core ML denoising. Three alternating pairs per target forced every stage with the prediction cache removed. All 12 runs completed. Every checked FITS, TIFF and JPEG matched byte for byte. M31 median wall time went from 14.00 to 13.98 s and M42 from 11.27 to 11.17 s. Denoising accounted for about 84% of the time. These differences do not establish an end-to-end speedup.

Before those repeats, one optimized M42 process aborted inside Apple MPSGraph during its first Core ML prediction with a shape and stride rank assertion. Resuming from the saved colour stage succeeded and reproduced the files. The inference code, model and batch shapes were unchanged. The cause is unresolved. A recurrence warrants comparing the same input on both builds with a separate, fresh Core ML cache.

On the M1 Max, six fresh helper processes replayed denoise from the same nine-exposure M42 colour result, alternating the regular cache and a separate initially empty model cache. Each run removed the saved prediction before inference (stride 192, batch 8). All six denoised FITS files matched byte for byte. None reproduced the abort.

The Mac app now retries once in a fresh helper after a denoise-stage SIGABRT with the specific MPSGraphTensorData rank assertion. This uses the normal exposure-project resume checks. It does not change CLI inference or retry single-image imports. A separate test injected that signal and diagnostic at the denoise stage, then ran the real helper again. Stacking and colour calibration each ran once. All 14 FITS, TIFF and JPEG files matched an uninterrupted run byte for byte. This tests recovery, not the cause of the original abort.

### Desktop behavior

- The Mac submits a queued render on slider release instead of waiting out the 180 ms coalescing interval. It decodes ordinary preview TIFFs on the render queue and reuses the image on Apply. TIFFs larger than 96 MiB keep lazy decoding. The histogram samples off the main thread and reuses its bins across redraws. A synthetic 2,000 × 3,773 RGB16 test measured about 26 ms of image preparation and sampling moved off the UI thread. This is component time, not a frame rate.
- Windows loads library thumbnails when their rows appear. Elapsed text updates on timer ticks and phase changes while the progress bar still follows individual updates.
- Linux reads library records and decodes finished photos on a worker. The main loop receives completion directly instead of waiting for the next 200 ms progress tick. In a GLib harness on Mac, the median wait after 11 synthetic jobs fell from about 103 ms to under 1 ms.

On 26 December 2026, [Linux Build 17](https://github.com/tks98/darkroom/actions/runs/51971841862) from `a526b77` passed an installed desktop test on an offline Ubuntu 24.04 x86-64 VM. The installed client and helper matched the build artifacts. This was a CPU test with models and colour data staged in advance. It used nine 1024 × 1280 central crops of 30-second S30 Pro M42 exposures, without a master dark or StarNet.

After cancellation, Resume requested the disconnected exposure folder. Reconnecting it resumed at colour calibration with an unchanged stack. Both exports matched the project's JPEG and 16-bit TIFF byte for byte. With the source offline again, the app reopened the saved photograph after relaunch from a library containing the real project and 200 synthetic entries. The library directory and record had permissions 0700 and 0600. Removing the package preserved the original crops, stack, project marker, finished files, exports and library record.

On the RTX 3080 Ti PC, Windows Build 14's helper used Vulkan stacking and DirectML for background extraction and denoising on nine 1024 × 1280 M42 crops. A second build with a fresh Rust target directory produced byte-identical stack, background-corrected, colour-calibrated, denoised, stretched, JPEG and TIFF files. Both helpers rejected an incorrect recovery ID, a concurrent writer and a truncated TIFF. They regenerated a missing TIFF byte for byte without touching the stack timestamp.

The Windows packaging script previously waited on the entire Cargo process tree. On one build it stayed blocked after Cargo reported success and exited, with an MSVC background process still running. Waiting for Cargo itself and streaming its JSON records to the notice checker let both builds finish. An invalid manifest stopped packaging before an MSI was produced.

On the offline Windows 11 Enterprise LTSC x64 VM, a standard account installed Build 14 after an administrator installed the Microsoft runtime. We cancelled M42 after background correction, restarted and tried to resume with the exposures offline. The app requested the missing folder. After reconnection, processing finished in 47 seconds on CPU with unchanged stack and background timestamps and hashes. Both exports matched their project files.

In a 201-entry library (one real project and 200 test records), the first thumbnail stayed blank on Builds 14 and 15. Changing the order moved the problem to the new first project. Build 16 loads the first preview when the dialog opens and the remaining previews as rows appear. After upgrading through Build 15 to 16, the first and last previews appeared, including after rapid scrolling. A broken JPEG left its own preview blank. With the exposure folder offline, M42 reopened and exported both formats byte for byte. The library record was unchanged.

A new Build 16 project processed the same nine crops in 53 seconds on the VM's CPU. Its finished JPEG and TIFF matched the offline exports of the upgraded project byte for byte. Removing the app preserved the checked stack and background files, both exports, the original project record and all nine source hashes. All 514 files in the Build 16 MSI matched the staged files. These were offline, passive MSI installs with local models and catalogue data. The [candidate checks](releases/beta2-desktop-checks.md) describe the earlier builds.

## Beta 4 frame review and preview rendering

Compared the Phase 1 source at `2b3ceb1` with the Phase 2 release-mode workspace helper on one M1 Max, 32 GiB, local APFS. The [audit fixtures and reproduction steps](beta-4-audit.md#repeating-the-measurements) describe the synthetic inputs. These measurements cover the Rust helper and the local caller. They exclude native display, input handling and slider delays. Installed Windows and Linux performance remains unmeasured.

### Frame inspection

Windows requests a summary and Linux requests three sample images. Both can subsequently request a complete contact sheet. The first pass now builds the cards while the calibrated luminance is in memory. The clients still receive only the requested detail. Opening Review repeats discovery, header and calibration checks. A cache hit avoids decoding all the exposures and repeating star detection. Mac already requests a complete first scan.

The [review cache](../src/import/review.rs) keeps one replaceable `frame-review.bin` in the local Darkroom cache. This file contains small monochrome JPEGs and captions including observation timestamps and quality warnings. It omits file paths and raw FITS headers. It can remain after closing the app. Delete it with the app closed to clear those previews. The input folder, master files, project and saved versions do not depend on it.

The entry is limited to 48 MiB and 4,096 frames. The ordered light group includes excluded frames. Source metadata, file change stamps and the matched master fingerprint bind the sheet to the reviewed inputs. This does not hash every light's pixels. A filesystem that conceals all changes to identity and timestamps can defeat metadata-based invalidation. Missing, mismatched or damaged entries fall back to inspection. The cache never authorizes a stack, a recovery or a saved edit. The [desktop smoke test](../tests/desktop_smoke.py) exercises the helper across processes.

| Frames | Operation | Phase 1 seconds | Phase 2 seconds | Phase 1 peak MiB | Phase 2 peak MiB |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1,500 | Initial scan | 3.94 | 3.92 | 277 | 293 |
| 1,500 | Open Review | 3.57 | 0.26 | 332 | 48 |
| 3,000 | Initial scan | 8.53 | 8.38 | 278 | 318 |
| 3,000 | Open Review | 7.96 | 0.56 | 415 | 83 |

At 1,500 frames these are medians of four paired sequences in alternating build order, two starting with summary and two with samples. Review cache hits ranged from 0.25 to 1.84 seconds. At 3,000 frames these are single samples → review sequences on the same files. Every compared response matched byte for byte. These APFS clones isolate repeated processing and cannot characterize an external drive.

The first scan still costs more memory even if Review is skipped. Writing the sheet one card at a time reduced the 3,000-frame initial peak from 359 MiB in the first prototype to 318 MiB. The full 31.79 MiB review response still crosses the client boundary. The next check is time to the first visible card and memory in the native client.

### Editing

The shared editor keeps the decoded intermediate images for the duration of one request. Each look starts with the same source pixels. The source hashes from the project revision are checked against the finish record and verified again before returning a re-rendered gallery. The HDR guided filter reuses its moment buffers for the linear coefficients. The [filter regression](../src/finish.rs) compares the result bit for bit with separate buffers.

Fresh helpers on a synthetic 2,160 × 3,840 image, with one warm-up discarded. Median times use six trials per preview and three for the gallery. Peak resident memory comes from separate single calls.

| Operation | Phase 1 ms | Phase 2 ms | Phase 1 MiB | Phase 2 MiB |
| --- | ---: | ---: | ---: | ---: |
| Midtone | 327 | 282 | 427 | 396 |
| Compare to original | 367 | 324 | 430 | 397 |
| Background light | 198 | 200 | 300 | 301 |
| Five looks | 897 | 626 | 746 | 618 |

Opening the editor and changing the background alone were effectively unchanged. Synthetic comparison, mask-free previews, both galleries including a cropped selective edit, JPEG and TIFF exports matched exactly.

For the Mac worker, the reference already passes through TIFF16 rounding. Storing the rounded samples directly reduces the reference from 12 to 6 bytes per pixel. The two masks still use 8 bytes per pixel combined. The 192 MiB retained-pixel budget now covers up to 14,380,470 pixels, previously 10,066,329. Larger frames still render without reuse. This budget does not include transient rendering buffers.

| Alternating background light, reused worker | Phase 1 median ms | Phase 2 median ms |
| --- | ---: | ---: |
| 2,160 × 3,840 | 62.2 | 50.5 |
| 2,456 × 4,096 | 73.9 | 61.0 |
| 2,460 × 4,096 | 297.0 | 61.4 |

Each row used a discarded warm-up and 12 pairs of fresh and reused workers, alternating order. Both settings produced distinct TIFFs. Those TIFFs matched across builds, fresh and reused workers, and the shared full-resolution export.

### Real project checks

These are single baseline-first observations on isolated copies of existing QA projects with stars kept. They indicate the scale of the change. They cannot establish a general speedup across machines.

| Five-look gallery | Phase 1 ms | Phase 2 ms | Phase 1 MiB | Phase 2 MiB |
| --- | ---: | ---: | ---: | ---: |
| M31 | 1,321 | 1,141 | 667 | 577 |
| M42 | 1,163 | 936 | 592 | 511 |
| M81 | 1,721 | 1,358 | 912 | 810 |
| M110 | 1,642 | 1,324 | 855 | 753 |

On all four targets the gallery images, comparison and mask preview responses matched the baseline. Full-resolution JPEG and TIFF exports matched byte for byte after a midtone change to 0.345, background light +0.10, subject colour −0.20 and trims of 3% left and 5% bottom. Export timings varied. For example, the M31 JPEG took 596 ms before and 657 ms after in this run. No general export speedup is claimed.

## Beta 4 low-memory Mac denoising

The [Phase 5 checks](beta-4-audit.md#phase-5--storage-independent-calibration-and-recovery) found a low-swap termination on an 8 GiB Sonoma guest. The smaller batch limits simultaneous inference work. It does not cap total process memory. A changed batch uses a separate compiled Core ML graph and invalidates the prediction cache. Allow free disk space for compilation, intermediate images and swap.

We timed a single replay per batch on the **32 GiB M1 Max** using identical colour-stage inputs, no saved prediction and stride 192. A test build selected the small batch on the larger machine. Tile time divides the denoiser loop time by the number of tiles. Load is separate. The first run for each shape may include compilation.

| Field | Tiles | Session load, 8 → 1 | Mean per tile, 8 → 1 | Maximum RSS, 8 → 1 |
|---|---:|---:|---:|---:|
| M31 | 200 | 2.7 → 3.6 s | 65 → 99.5 ms | 2.30 → 2.14 GB |
| M42 | 180 | 1.1 → 1.0 s | 52.2 → 56.1 ms | 1.76 → 1.76 GB |

One tile costs throughput on this host. Keep eight on larger Macs. These RSS measurements exclude some GPU allocations. The guest has a virtual GPU, so its absolute timing cannot predict performance on an 8 GiB physical Mac.

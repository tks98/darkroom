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

The PC has only the first session of M81, so its M81 column has fewer subs. The `denoise` and `deconv` times include two passes of the model, because each target uses `sky_strength`. The Mac's M42 `stack` took 9.6 s in an earlier run the same day. In this run pass 1 took 4.9 s instead of 3.3 s. Probably part of the subs came from the SSD, not from the file cache. `deconv` is faster on the PC: DirectML on the RTX 3080 Ti against CoreML on the M1 Max.

## How `stack` works

`stack` has three parts:

1. **Pass 1 (CPU).** It reads every sub, calibrates it (master dark, flat, bad pixels), measures its stars and background, and packs it to half-precision floats (f16) in RAM.
2. **Registration (CPU).** It matches the stars of each sub to a reference sub and rejects the worst subs. This takes 0.2 to 2.4 s.
3. **The stack phase (GPU).** The output image is split into horizontal strips. For each strip, the GPU debayers and warps a window of every kept sub, then runs a winsorized sigma-clipped mean over all of them.

```mermaid
flowchart TD
    SUBS[("subs on disk")] --> P1
    subgraph P1["1. Pass 1: CPU, all threads"]
        direction LR
        K["each sub in 32-row blocks:<br/>decode, calibrate, sample stats,<br/>bin luminance, pack f16"] --> ST["find stars on the<br/>binned luminance"]
    end
    P1 -- "f16 frames, up to 16 GB" --> RAM[("RAM")]
    P1 --> RG["2. Registration: CPU<br/>match stars, reject the worst subs"]
    RG --> GP
    subgraph GP["3. Stack phase: GPU, one strip at a time"]
        direction LR
        U["upload the rows of<br/>every kept frame"] --> DB["debayer and warp,<br/>8 frames per dispatch"] --> SC["sigma-clipped<br/>mean"]
    end
    RAM --> U
    SUBS -. "frames over the budget:<br/>reread and calibrate" .-> U
    SC --> OUT["stack.fit"]
```

The RAM budget holds 16 GB of f16 frames, about 650 Seestar subs. Beyond that, the stack phase reads the kept subs again and calibrates the rows it needs. M31's frames are 24 GB, so M31 always takes this path.

## Changes that help both machines

darkroom has one GPU code path: the WGSL shaders in `shaders/stack.wgsl`, which `wgpu` runs on Metal on the Mac and on Vulkan on the PC.

### GPU stacking

| Change | What it does | When |
|---|---|---|
| Larger strips and read-ahead | Strips can use up to 1 GB of GPU memory instead of 256 MB. With 1,178 frames, 256 MB gave 7-row strips. Each frame's source window for a strip is 30 to 40 rows, so every source row was read and debayered about 5 times. Each frame also keeps a read-ahead block of rows, so the frames are read about once, in large pieces. M31: 80 s to 42 s on the Mac, 228 s to 104 s on the PC. Output identical. | tks98/darkroom#35 |
| One debayer kernel | The two RCD debayer passes became one kernel. A 16 × 16 workgroup loads a 22 × 22 tile of the raw mosaic into workgroup memory, and its 18 × 18 tile of green. So the green pass does not go through GPU memory. | tks98/darkroom#40 |
| Batches of 8 frames | Debayer and warp run on 8 frames per dispatch, with one parameter buffer for all frames and dynamic offsets. This removed hundreds of thousands of small buffer and bind-group allocations. | tks98/darkroom#40 |
| f16 tiled strip layout | The warped frames for a strip are stored as f16 RGB (8 bytes per pixel), in tiles of 32 pixels × all frames. The stack kernel's 32 threads read one tile together. This halves the memory traffic and doubles the strip height. | tks98/darkroom#40 |
| Sigma clipping without divisions | The winsorized mean used Welford's running mean, which divides once per frame. It now sums the differences from the first value and their squares, which needs only multiply-adds. Output differs by at most 0.00006, at a few pixels. | tks98/darkroom#45 |
| 32 × 8 workgroups for warp and drizzle | A row of 32 threads writes 32 neighbouring output pixels. So each group of 32 threads (a SIMD group on Apple GPUs, a warp on NVIDIA) writes one contiguous block. | tks98/darkroom#45 |
| Drizzle stack on all colours at once | The drizzle stack reads R, G and B of a frame in one load, instead of reading the frame three times. 2× drizzle on M81's 261 subs: 14.0 s to 5.7 s on the Mac, with the other changes in that PR. | tks98/darkroom#45 |
| Double-buffered readback | Two sets of readback buffers take turns. The CPU copies strip *n − 1* to the output while the GPU stacks strip *n*. The stack bind group and its parameter buffer are made once per stack. | tks98/darkroom#45 |
| Direct upload | Rayon threads write the raw rows of each frame straight into wgpu's upload buffer (`Queue::write_buffer_with`), so there is no extra copy on one thread. There are two raw-row buffers, one per strip in turn. | tks98/darkroom#46 |

The GPU loop overlaps the CPU and the GPU. While the GPU works on strip *n*, the CPU threads fill the upload buffer for strip *n + 1* and copy strip *n − 1* to the output image:

```mermaid
sequenceDiagram
    participant CPU as CPU threads
    participant GPU
    CPU->>GPU: submit strip n (raw rows in buffer A)
    par GPU works on strip n
        GPU->>GPU: debayer, warp, sigma-clip strip n
    and CPU works meanwhile
        CPU->>CPU: fill buffer B with rows for strip n+1
        CPU->>CPU: copy strip n-1 from readback set B to the image
    end
    CPU->>GPU: submit strip n+1 (buffer B), readback into set A
```

The stack kernel is not where the time goes now. On M42 the whole stack phase takes about 3.5 s on the PC and 5 s on the Mac. The CPU waits less than 1 s of that for the GPU.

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

```mermaid
flowchart TD
    r1["u16 sub, 17 MB"] --> d1["decode"] --> m1[("f32 frame, 33 MB, in RAM")]
    m1 <--> c1["calibrate"]
    m1 --> s1["statistics and luminance"]
    m1 --> p1["pack to f16"] --> o1["f16 frame, 16 MB"]
```

After, in blocks of 32 rows:

```mermaid
flowchart TD
    r2["u16 sub, 17 MB"] --> b2["next 32 rows, plus 2-row margins<br/>about 0.6 MB, stays in the CPU cache"]
    b2 --> d2["decode, calibrate, sample statistics,<br/>bin luminance, pack to f16"]
    d2 -- "more rows" --> b2
    d2 --> o2["f16 frame, 16 MB"]
```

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

```mermaid
flowchart TD
    Q{"f16 frames fit<br/>DARKROOM_STACK_RAM_GB?"}
    Q -- yes --> A["keep all in RAM,<br/>GPU reads them per strip"]
    Q -- no --> O{"DARKROOM_STACK_OVERFLOW"}
    O -- "subs (default)" --> S["keep what fits in RAM,<br/>reread the rest from the subs<br/>in 32-row blocks per window"]
    O -- tempfile --> T["write the rest to a temporary f16 file,<br/>read it back per window"]
```

When the frames do not fit the RAM budget, there are two choices. Pass 1 can write them to a temporary file next to the output, or the stack phase can read the subs again. On the PC, writing M31's 24 GB took 89 thread-seconds and made pass 1 91 s long, so the PC always read the subs again. On the Mac, APFS wrote the file at SSD speed, and the temporary file was faster.

With the block-wise reread, reading the subs again is faster on both machines. M31's `stack` takes 17 to 21 s instead of 26 s on the Mac, and 23 s instead of 108 s on the PC. It is now the default everywhere, and `stack` writes nothing to disk except its output. `DARKROOM_STACK_OVERFLOW=tempfile` still selects the temporary file.

### AI models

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

### CoreML

`bge`, `denoise` and `deconv` run GraXpert's ONNX models with ONNX Runtime's CoreML execution provider, with these settings:

- `MLProgram` model format, and `CPUAndGPU` compute units. The Neural Engine was no faster for these models.
- Static input shapes, `FastPrediction` and low-precision accumulation on the GPU. Together with the model cache, they cut the warm load from 1.1 s to 0.3 to 0.4 s (tks98/darkroom#40).
- A model cache under darkroom's cache folder, so later runs skip CoreML's 2 to 3 s compile (tks98/darkroom#35). The cache is keyed by the model's path, size and date.
- A fixed batch size of 8 for `denoise`, and a dimension override of 3 for `deconv`'s symbolic batch size.

The `deconv` override is important. CoreML runs only models with fixed shapes. Without the override, ONNX Runtime ran the whole deconvolution model on the CPU, and the stage took 187 s instead of 15 s. The log still said CoreML (tks98/darkroom#43). After any change to an ONNX session, compare the time per tile in the stage log with the time before.

`denoise` on CoreML is limited by the GPU: the model takes nearly all of the stage's time. Other compute units, batch sizes of 4 and 16 and other CoreML options were not faster (tks98/darkroom#35).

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

```mermaid
flowchart TD
    T["pass 1 is slow on the PC"] --> A{"faster with more threads?"}
    A -- "no: 4 threads as fast as 16" --> B{"faster with a build for this CPU?"}
    B -- "no: 12.5 s against 12.8 s" --> C{"disk or Defender slowing the reads?"}
    C -- "no: 5 GB/s from the file cache" --> D["limited by memory bandwidth"]
```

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

# Benchmarks

For the December 19 comparison through JPEG and TIFF export, see [Windows and Apple silicon](releases/windows-gpu-benchmark.md). The original timings below retain their stage boundaries.

The [stack measurements](#stack-time-and-memory-on-the-mac) compare two frame cache budgets on the same Mac. The [full pipeline measurements](#full-pipeline-on-the-mac) cover three real sessions. The later sections compare the Mac and a Windows PC and the Rust and Python versions. Those earlier comparisons used `main` after tks98/darkroom#35 and StarNet2 2.6.2 on 9 and 10 December 2026.

## The data

All three are from a ZWO Seestar S30 Pro: 30 s subs at gain 200, 3840 × 2160 one-shot colour, calibrated with one 5-frame master dark. They are the sessions in the [gallery](gallery.md).

| Target | Subs | Nights | Size on disk | Kept by Rust | Kept by Python |
|---|---|---|---|---|---|
| M81/M82 | 191 | 1 | 3.0 GB | 168 | 167 |
| M42 | 816 | 2 | 12.6 GB | 703 | 714 |
| M31 | 1,467 | 3 | 22.6 GB | 1,178 | 1,207 |

Each run used the target's `darkroom.toml` from the gallery, with the same settings for both versions. M31 also runs the optional `deconv` stage.

## The machines

| | Mac | PC |
|---|---|---|
| CPU | Apple M1 Max, 10 cores | Intel Core i7-10700K, 8 cores / 16 threads |
| GPU | M1 Max, 32 cores | NVIDIA GeForce RTX 3080 Ti, 12 GB |
| RAM | 32 GB | 32 GB |
| OS | macOS 27 | Windows 11 Pro |
| Subs on | internal SSD | NVMe SSD (Samsung 970 EVO); also tried on a SATA hard disk |
| Stacking | wgpu Metal | wgpu Vulkan |
| AI models | ONNX Runtime CoreML | ONNX Runtime CUDA 12.9 + cuDNN 9 (`--features cuda`), or DirectML |
| StarNet | StarNet2 2.6.2 (Apple Silicon, CoreML) for Rust; the older StarNet v2.0.2 for Python | not installed |

## Stack time and memory on the Mac

On 12 December 2026, both builds used the same inputs, settings and two-slot Metal upload ring. The previous build (`11219b4`) used a fixed 16 GB frame budget. The new build chose 8 GiB on this 32 GiB machine.

| Target | Previous stack time | New stack time | Previous peak | New peak | Memory saved |
|---|---:|---:|---:|---:|---:|
| M31 | 18.3 s | 16.4 s | 13.86 GB | 8.85 GB | 36% |
| M42 | 10.8 s | 10.6 s | 15.06 GB | 9.00 GB | 40% |

Each column reports one run per target. Peak includes the whole process during stacking. Both output FITS files matched byte for byte. Timings vary with disk and cache state. See [how the measurements were made](performance.md#sizing-the-frame-cache-to-the-machine) for repeat runs and the CPU memory calculation.

## Full pipeline on the Mac

Seconds for each stage, from the `timings:` line of one `run` on the M1 Max, on 10 December 2026. The build is `main` after the GPU stacking change (tks98/darkroom#40), the deconvolution fix (tks98/darkroom#43) and with `[denoise] stride = 192`, the default since then. Each target used its settings from the [gallery](gallery.md). M81/M82 now has two sessions, 261 subs, so its numbers do not compare with the tables below. Each target sets `sky_strength`. Denoise writes both strengths from one model pass.

| Stage | M81/M82 | M42 | M31 |
|---|---|---|---|
| subs (kept) | 261 (211) | 816 (703) | 1,467 (1,178) |
| `stack` | 5.8 | 17.7 | 37.9 |
| `bge` | 0.9 | 1.0 | 0.9 |
| `color` | 0.2 | 0.4 | 0.2 |
| `denoise`, stride 192 | 11.5 | 9.8 | 10.6 |
| `denoise`, stride 128 | 20.5 | 18.2 | 20.1 |
| `deconv` | | | 14.7 |
| `stretch` | 0.7 | 0.6 | 0.7 |
| `starnet` | 7.6 | 6.5 | 7.3 |
| `finish` | 0.8 | 0.9 | 1.1 |
| **total** | **27.7** | **36.9** | **73.4** |

- With stride 192, `denoise` takes about half as long, and it is no longer the longest stage. The finished images differ from stride 128 by about 1 level out of 255 on average. The difference is spread evenly as grain, with no pattern at the tile edges. Two runs at 128 differ from each other by 0.2 to 0.5 levels, mostly in StarNet's output.
- `stack` varied by up to 4.6 s between runs of the same target.

## Mac: Rust and Python

Seconds for each stage, measured with `/usr/bin/time` around each stage command. The Rust numbers are the faster of two runs, and Python ran once. The first Rust run of M81 and M42 was slower only in `color`, which fetched Gaia stars for that part of the sky (10 to 20 s, once).

| Stage | M81 Rust | M81 Python | M42 Rust | M42 Python | M31 Rust | M31 Python |
|---|---|---|---|---|---|---|
| `stack` | 3.9 | 61.5 | 23.3 | 231.1 | 40.9 | 410.8 |
| `bge` | 1.0 | 9.8 | 1.0 | 7.7 | 1.0 | 7.7 |
| `color` | 0.2 | 17.6 | 0.4 | 21.5 | 0.2 | 24.8 |
| `denoise` | 24.1 | 27.8 | 18.1 | 20.5 | 20.3 | 20.1 |
| `deconv` | | | | | 10.1 | 13.3 |
| `stretch` | 0.3 | 1.3 | 0.3 | 1.6 | 0.3 | 1.6 |
| `starnet` | 8.8 | 52.1 | 6.5 | 37.6 | 7.3 | 38.8 |
| `finish` | 0.8 | 2.6 | 0.9 | 2.9 | 1.1 | 3.4 |
| **total** | **39** | **173** | **50** | **323** | **81** | **520** |
| without StarNet | 30 | 121 | 44 | 285 | 74 | 482 |
| peak memory | 6.2 GB | 6.3 GB | 16.5 GB | 12.4 GB | 8.4 GB | 12.9 GB |

- Without StarNet, the Rust version is 4 to 6.5 times as fast. Most of that is stacking, which is 10 to 16 times as fast. The Python version wrote calibrated, debayered and registered copies of every sub for Siril. For M31 that was about 117 GB of temporary files, which the Rust version does not write.
- The two versions ran different StarNet builds. StarNet2 2.6.2 is native to Apple Silicon and took 7 to 9 s; the older v2.0.2 is an Intel program that runs under Rosetta and took 38 to 52 s. With StarNet2 the Python totals would be about 30 to 45 s lower.
- `denoise` takes about the same time in both, because both run the same model with the same tiles. It is now the longest stage. Almost all of it is the model running on the GPU.
- M31's frames (24 GB as half-precision data) did not fit the 16 GB RAM budget, so the Rust stack kept them in a temporary file next to the output and read them back in large blocks. M42's 13.5 GB fit in RAM, which is why its peak memory is the highest.
- These numbers come from before the CoreML change of 10 December 2026. For some hours after it, M31's `deconv` ran on the CPU and took 187 s. With the fix, it takes 15 s (see [history](history.md#deconvolution-back-on-the-gpu)).
- Python's `color` includes Siril's plate solve and its online catalogue queries. The Rust version solves against its own Gaia store.

### CPU only

`--cpu` on M81, one run before the stacking speed-up, against a GPU run of the same code:

| Stage | GPU | CPU only |
|---|---|---|
| `stack` | 4.8 | 31.8 |
| `bge` | 1.0 | 1.0 |
| `denoise` | 25.8 | 295.6 |

Without the GPU, `denoise` is about 11 times slower. The background model is small, so it makes no difference there.

## PC: CUDA, DirectML and CPU

Seconds for each stage, from the `timings:` line of `run --to stretch`, the faster of two runs. The subs and the work folder were on the NVMe SSD. StarNet is not installed on the PC, so the totals stop at `stretch`. The last rows give the same stages on the Mac, for comparison.

| Stage | M81 | M42 | M31 |
|---|---|---|---|
| `stack` | 6.2 | 29.4 | 107.8 |
| `bge` | 1.9 | 2.7 | 2.7 |
| `color` | 0.3 | 0.6 | 0.4 |
| `denoise` | 15.5 | 12.1 | 13.4 |
| `deconv` | | | 3.4 |
| `stretch` | 0.5 | 0.4 | 0.5 |
| **total, CUDA** | **24.4** | **45.3** | **128.3** |
| Mac, same stages | 29.5 | 43.1 | 72.8 |
| peak memory | 3.7 GB | 14.0 GB | 5.7 GB |

- The RTX 3080 Ti denoises about 1.5 times as fast as the M1 Max, and deconvolves 3 times as fast.
- Stacking is slower than on the Mac. Most of the difference is the first pass, which reads, calibrates and measures every sub on the CPU: 15 s for M42 and 56 s for M31 on the i7-10700K, against 6 s and 11 s on the M1 Max. For M31 that pass also writes the 24 GB temporary file.
- DirectML (`cargo build --release` without `--features cuda`) ran as fast as CUDA, measured before the stacking speed-up: `bge` 2.3 and 2.2 s and `denoise` 14.2 and 11.0 s on M81 and M42, against 1.9, 2.7, 15.6 and 12.2 s with CUDA. So the CUDA build is not needed for speed on this card.
- `--cpu` on M81 took 33.3 s to stack and 439 s to denoise on the i7-10700K, against 31.8 s and 296 s on the M1 Max.

### On a hard disk

The first PC runs had the subs and the work folder on a SATA hard disk (WD Green 4 TB). Reading and calibrating the subs took 32 s for M81 and 127 s for M42 on the first run, against 3.4 s and 15 s from the SSD. Before the stacking speed-up, M31's 24 GB temporary file on the hard disk was read back at about 4 MB/s, and the stack had not finished after 40 minutes. With it, the M31 stack took 521 s on the hard disk: 350 s for the first pass and 169 s for the stack. Keep the work folder on an SSD if you can.

## Do the two versions and the two machines agree?

- **Frames kept.** The Rust version kept 11 and 29 fewer frames than Siril on M42 and M31, and one more on M81 (table at the top). Both drop frames by star size and roundness with the same settings, but each measures the stars in its own way, so the cut falls a little differently.
- **Colour factors.** Both run SPCC against Gaia DR3 spectra, but the Rust version measures its own stars (1,300 to 1,473 against Siril's 934 to 1,723). With blue set to 1, the red and green factors are:

  | Target | Rust | Python (Siril) |
  |---|---|---|
  | M81 | 0.689 / 0.940 / 1 | 0.763 / 1.043 / 1 |
  | M42 | 0.598 / 0.875 / 1 | 0.653 / 0.959 / 1 |
  | M31 | 0.696 / 0.941 / 1 | 0.791 / 1.073 / 1 |

  The Rust factors are 8 to 12% lower in red and green, so its linear colour is a little bluer than Siril's. The finished images differ less, because the stretch and finish set the final tint.
- **Mac against PC.** For M81, the stack, background, colour and denoise outputs from the two machines differ by at most 0.0013 on a 0 to 1 scale, at a few pixels. 99.9% of pixels differ by less than 0.000001 (0.0000044 after denoise). Both machines found the same colour factors to three decimals.

## How to repeat this

Each stage was run on its own, from a work directory that `init` made, with the target's settings:

```sh
for s in stack bge color denoise stretch starnet finish; do
  /usr/bin/time -l darkroom $s --work WORK
done
```

On Windows, `run --to stretch --force` was timed as a whole, and the stage times come from the `timings:` line it prints at the end. Peak memory is the process's peak working set, sampled every 0.3 s. The DirectML build is `cargo build --release`, and the CUDA build adds `--features cuda`.

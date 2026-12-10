# Benchmarks

How long darkroom takes on three real sessions, on a Mac and on a Windows PC, and how the Rust version compares with the earlier Python version (Siril and GraXpert). I measured everything on 9 December 2026 with the code in `main` at that date.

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

## Mac: Rust and Python

Seconds for each stage, measured with `/usr/bin/time` around each stage command. The Rust numbers are the second of two runs. The first differs only in `color` on M42, which fetched the Gaia stars for that part of the sky (19.7 s instead of 0.4 s). Python ran once.

| Stage | M81 Rust | M81 Python | M42 Rust | M42 Python | M31 Rust | M31 Python |
|---|---|---|---|---|---|---|
| `stack` | 4.8 | 61.5 | 32.1 | 231.1 | 75.4 | 410.8 |
| `bge` | 1.0 | 9.8 | 1.0 | 7.7 | 1.0 | 7.7 |
| `color` | 0.2 | 17.6 | 0.4 | 21.5 | 0.2 | 24.8 |
| `denoise` | 25.8 | 27.8 | 19.9 | 20.5 | 27.5 | 20.1 |
| `deconv` | | | | | 10.1 | 13.3 |
| `stretch` | 0.3 | 1.3 | 0.3 | 1.6 | 0.3 | 1.6 |
| `starnet` | 51.6 | 52.1 | 36.2 | 37.6 | 42.1 | 38.8 |
| `finish` | 0.5 | 2.6 | 0.7 | 2.9 | 0.9 | 3.4 |
| **total** | **84** | **173** | **91** | **323** | **157** | **520** |
| without StarNet | 33 | 121 | 54 | 285 | 115 | 482 |
| peak memory | 5.4 GB | 6.3 GB | 13.8 GB | 12.4 GB | 3.5 GB | 12.9 GB |

- Stacking is 5 to 13 times faster. The Python version wrote calibrated, debayered and registered copies of every sub for Siril. For M31 that was about 117 GB of temporary files, which the Rust version does not write.
- `denoise` and `starnet` take about the same time in both, because both run the same models. They are now most of the time.
- M31's frames (24 GB as half-precision data) did not fit the 16 GB RAM budget, so the Rust stack kept them in a temporary file next to the output. That is why its peak memory is lower than M42's. M42's 13.5 GB fit in RAM.
- Python's `color` includes Siril's plate solve and its online catalogue queries. The Rust version solves against its own Gaia store.

### CPU only

`--cpu` on M81, one run, against the GPU run above:

| Stage | GPU | CPU only |
|---|---|---|
| `stack` | 4.8 | 31.8 |
| `bge` | 1.0 | 1.0 |
| `denoise` | 25.8 | 295.6 |

Without the GPU, `denoise` is about 11 times slower. The background model is small, so it makes no difference there.

## PC: CUDA, DirectML and CPU

Seconds for each stage, from the `timings:` line of `run --to stretch`, the second of two runs. The subs and the work folder were on the NVMe SSD. StarNet is not installed on the PC, so the totals stop at `stretch`. The "Mac" row is the same stages on the Mac, for comparison.

| Stage | M81 CUDA | M81 DirectML | M42 CUDA | M42 DirectML | M31 CUDA |
|---|---|---|---|---|---|
| `stack` | 7.3 | 7.3 | 44.3 | 44.1 | 228.4 |
| `bge` | 1.9 | 2.3 | 2.7 | 2.2 | 2.8 |
| `color` | 0.3 | 0.3 | 0.6 | 0.6 | 0.4 |
| `denoise` | 15.6 | 14.2 | 12.2 | 11.0 | 13.4 |
| `deconv` | | | | | 3.4 |
| `stretch` | 0.5 | 0.5 | 0.4 | 0.4 | 0.5 |
| **total** | **25.5** | **24.6** | **60.2** | **58.3** | **249.0** |
| Mac, same stages | 32.1 | | 53.6 | | 114.5 |
| peak memory | 3.6 GB | 3.6 GB | 14.0 GB | 14.0 GB | 2.6 GB |

- The RTX 3080 Ti denoises about 1.7 times as fast as the M1 Max, and deconvolves 3 times as fast. DirectML was as fast as CUDA here, so the CUDA build is not needed for speed on this card.
- Stacking M81 and M42 is about as fast as on the Mac. Stacking M31 is 3 times slower: reading and calibrating the subs took 73 s, and stacking from the temporary file took about 150 s, against about 60 s on the Mac. The temporary-file reads are slow on Windows. This is a known problem to fix.
- `--cpu` on M81 took 33.3 s to stack and 439 s to denoise on the i7-10700K, against 31.8 s and 296 s on the M1 Max.

### On a hard disk

The first PC runs had the subs and work folder on a SATA hard disk (WD Green 4 TB). Reading and calibrating the subs took 32 s for M81 and 127 s for M42 on the first run, against 3.4 s and 15 s from the SSD. M31's 24 GB of calibrated frames went to a temporary file on the hard disk, which stacking read back at about 4 MB/s. It had not finished after 40 minutes, and I stopped it. Keep the work folder on an SSD.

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

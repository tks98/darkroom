# Beta 2 mosaic checks

25 December 2026 · Rust CLI on Apple M1 Max, Metal shared uploads. These checks cover detection of multiple pointings, registration, stacking, cropping and FITS coordinates. They stop before background extraction, denoising or editing.

## Observations

The original 10-second Seestar S50 lights came from [Markus Pössel's Seestar collection](https://doi.org/10.5281/zenodo.17843622), licensed under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/). Both sessions used gain 80, GRBG and 1080 × 1920 pixels. M81 used IRCUT on 18 February 2025. The Heart Nebula (IC 1805) used LP on 8 February 2025. No matching master dark was supplied with the selections.

All 477 archive members matched the SHA-256 digests in the existing research selections. The sparse and deep sets are disjoint. In each group of ten M81 lights, the sparse set took the first light and the deep set took the last eight, including the available lights in the last partial group. For IC 1805 the corresponding counts were one and three out of five. We left the second light in each group out of this test. All 409 tested copies retained their original hashes.

## Results

Darkroom detected the camera and enabled mosaic mode for every set. All submitted frames registered. The normal quality cuts then selected the retained frames. Inspection flagged two of the 120 IC 1805 lights for low star counts. No lights were manually excluded.

| Set | Distinct pointings | Retained / submitted | Mean fit RMS | Rotation clockwise | Automatic crop | Area retained from wide crop | Minimum depth, wide → auto |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| M81 sparse | 28 | 24 / 28 | 0.416 px | 0° | 1350 × 3397 | 80.3% | 1 → 2 |
| M81 deep | 184 | 186 / 221 | 0.422 px | 0° | 1481 × 3351 | 73.5% | 1 → 6 |
| IC 1805 sparse | 40 | 32 / 40 | 0.453 px | 33° | 2756 × 1936 | 82.3% | 1 → 2 |
| IC 1805 deep | 102 | 100 / 120 | 0.463 px | 31.75° | 2562 × 2007 | 74.8% | 1 → 5 |

Depth counts samples per colour **before** rejection. In the sparse wide crops, 5.86% of M81 pixels and 4.72% of IC 1805 pixels had just one sample in at least one colour or interpolation tap. Automatic cropping removed these thin edges from both images. Quick stretches of the full canvases and crops showed no obvious brightness seams. The cropped corners still had more noise than the centres. M81 and M82 both remained in view.

## CPU and Metal comparison

We replayed each set on the CPU and compared Metal before (`f522fda`, stack algorithm 6) and after the precision change (algorithm 7). The selected frames, orientation, crop dimensions and minimum depths above stayed the same. Each row compares the two Metal results with the same CPU reference.

| Set | Full-canvas samples with different rejection counts, before → after | Cropped samples differing by more than 0.0001, before → after | Cropped mean absolute difference × 10⁶, before → after |
| --- | ---: | ---: | ---: |
| M81 sparse | 13,865 → 3,935 | 9,481 → 2,479 | 0.951 → 0.533 |
| M81 deep | 52,847 → 16,213 | 1,708 → 617 | 0.842 → 0.466 |
| IC 1805 sparse | 21,986 → 6,438 | 11,729 → 3,435 | 2.043 → 0.239 |
| IC 1805 deep | 44,674 → 14,270 | 2,591 → 910 | 1.340 → 0.154 |

Count each colour sample once if either low or high rejection counts differ. Across the four automatic crops, 7,441 of 60,078,993 linear FITS samples differed from CPU by more than 0.0001, down from 25,509. Individual outliers remain. The largest absolute difference in sparse M81 stayed near 0.00725.

After the change, CPU and Metal disagreed about whether six pixels in the full canvases had coverage. All six fell outside the automatic crops even with a three-pixel margin for interpolation. A user working with the uncropped canvas can still encounter these edge differences.

## Repeat the checks

Use a fresh work folder per set. Run `darkroom inspect --subs LIGHTS`, then `darkroom init --subs LIGHTS --work WORK --no-dark`. Confirm `mosaic = true`. Compare `darkroom stack --work WORK --maps` with `darkroom stack --work WORK --mosaic-crop rotate --out wide`.

1. Reconstruct the pre-rejection sample count per colour on the full canvas by adding the coverage, rejected-high and rejected-low maps. Take the smallest count across RGB. For a rotated crop, project pixel centres through the FITS coordinate transforms and take the minimum over all 16 taps of the cubic interpolation kernel.
2. Check the full canvas, the automatic crop and all four corners. Each automatic crop was finite with no blank pixels. Every sample matched the corresponding window of the wide stack exactly. The reference pixel moved by the crop offset and the orientation stayed the same.
3. For the CPU reference, run `darkroom stack --work WORK --cpu --maps --out cpu`. Compare the two rejection maps on the full canvas and the linear RGB values on the matching automatic crops.
4. Run `cargo test --locked --lib mosaic::tests` for synthetic checks including a rotated, uneven-depth strip. These tests require no observation files.

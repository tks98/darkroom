# Beta 4 performance and usability audit

[Beta 4 release notes](releases/desktop-beta.4.md) · [Final upgrade and hardware checks](releases/beta4-desktop-checks.md)

**Decision.** Fix how the editors handle failed and superseded requests first. Keep the existing processing algorithms, GraXpert default and export protections. Measure the native apps before choosing a new worker architecture.

The audit baseline was [Desktop Beta 3](releases/desktop-beta.3.md) at [94e5a4e](https://github.com/tks98/darkroom/tree/94e5a4ec41c96a386e37bfa80a5c058cb9629a49). The published installers remain unchanged. No Windows or Linux desktop was timed in this audit. Three reviewers separately traced the Rust engine, shared editor and Mac, and WinUI and GTK. Each challenged the others' priorities. All three agreed on the order below after reviewing the measurements.

## Priorities

| Order | User problem | Evidence | First change to test |
| --- | --- | --- | --- |
| P0.1 | Export stays unavailable after a failed project switch on Mac | Reproduced in Swift with a delayed failure | Reconcile any pending edit on return to the same project |
| P0.2 | Undo skips the last valid crop after a failed preview on Windows and Linux | Reproduced through the shared helper, native path traced | Restore the last accepted draft before stepping back again |
| P0.3 | Commands appear to do nothing during a preview. An obsolete render can delay the next edit | Native code review | Make pending actions explicit and test cancellation and close across all clients |
| P1.1 | Reviewing frames can repeat almost the entire import | Measured on synthetic full-size exposures | Avoid repeat inspection while retaining the fast path for users who skip review |
| P1.2 | Large previews and look selection are slow and memory intensive | Measured on the packaged helper | Measure native interaction and bound concurrent work before changing render resolution |
| P1.3 | Some edits require a pointer. Feedback and recovery differ across apps | Native code review | Complete keyboard paths and preserve the current review through setup |
| P1.4 | Long sessions and raw calibration can exceed available resources | Source and size calculations | Qualify low-memory systems in parallel with P1.1–3 |
| P2 | Worker reuse, stack read-ahead changes and accelerated Linux inference | Conditional opportunities | Prototype separately only where native measurements justify the change |

P0 blocks a Beta 4 candidate. These are failures of the editing workflow. We found no evidence in these cases of deleted originals, overwritten saved versions or a stale preview bypassing export checks.

## Phase 1 follow-up on the development branch

The observations and line numbers below describe Beta 3. The following changes are local development work. The processing algorithms and export formats are unchanged.

- **Project switching on Mac.** When the library becomes idle, it retries a pending render only if the same request, project and settings are still current. The [Mac integration suite](../macos/tests/main.swift) holds the library busy past the slider deadline, checks that the recovered TIFF matches a direct render byte for byte, then exercises an unavailable project, another edit, cancellation and a successful switch. Selective edits keep the previous frame during an update in the same view. Apply still requires the new frame.
- **Rejected drafts on Windows and Linux.** The [Rust editor](../src/editor/mod.rs) restores the current accepted entry on the first Undo after a rejected draft. The clients flag failed previews so a failed render with otherwise valid controls can also be retried. The [history tests](../src/editor/tests.rs) and [desktop smoke test](../tests/desktop_smoke.py) cover recovery. Replaying the 1,920 px case with the release-mode helper gave 768 px after the first Undo, 1,920 after the second and 768 after Redo. The invalid crop never became a history entry.
- **Preview scheduling.** Windows and Linux disable conflicting commands while work is pending. Only slider changes schedule a 90 ms delay. Other actions request a render immediately. Each editor waits for its previous helper to finish before starting the next render. Closing can cancel Looks and suggestions. Saving and exporting stay separate. The 90 ms delay is a first setting to evaluate on real desktops.

### Checks and remaining work

The Rust suites, helper smoke test and Mac integration suite ran on Apple Silicon. The model-dependent deconvolution parity test was skipped. Two additional checks used temporary harnesses.

| Check | Result | Scope |
| --- | --- | --- |
| Ubuntu 24.04 arm64, GTK under Xvfb | 13 Linux unit tests passed. A deliberately slow preview was superseded. Ten rapid reversals produced one replacement request and the final frame in about 140 ms. Closing Looks reaped its helper in about 2 ms. Undo, Redo, reset and reopen passed. | The native editor used recorded Rust responses and a delayed test process. A process lock detected no overlap. Times describe a single scheduling check and exclude real image processing. |
| Windows editor on the Mac build host | The editor sources compiled against WinUI references. The .NET reader cancelled 10 active and 100 queued requests, with 10 successful replacement previews from the Mac Rust helper. | The process test ran on macOS. It exercised neither Windows process termination nor the installed WinUI interface. |

Before qualifying a candidate, run the interaction sequence below on installed WinUI and GTK with real projects. Visually check Mac mask transitions and comparison during continuous edits. Record time to the last visible frame, concurrent helpers, peak memory and close latency. Keep these measurements separate from the Beta 3 helper timings.

## Phase 2 follow-up on the development branch

The [helper benchmarks and output checks](performance.md#beta-4-frame-review-and-preview-rendering) cover the repeated frame inspection in P1.1 and large previews in P1.2. Windows and Linux can reuse one local contact sheet after validating the exposure group and dark. Look previews share decoded sources within a request. The Mac preview worker keeps more pixels under the same budget by storing the already rounded TIFF16 reference.

The remaining usability questions are how quickly the first cards appear on external storage, how responsive the desktop stays while decoding the full gallery and how often a larger mosaic exceeds the worker budget. Check these on installed builds before considering streaming the gallery or introducing more persistent workers.

## Phase 3 · Keyboard access and large projects

The Beta 4 candidates cover the following interactions.

- **Mac.** Select curve points and move or resize an ellipse from the keyboard. The draft outline moves locally until confirmation. The Mac test suite passed, including cropped-mask round trips. On a Sonoma 14.6.1 VM, the packaged app launched and a separate AppKit harness using its helper passed the layout and keyboard tests. These tests dispatch key events to hosted views. They do not grade spoken output.
- **Linux.** On Ubuntu 24.04 with Wayland, open a synthetic project, add a night, then review 1,500 lights. AT-SPI reported focus on the Exposure slider. Right moved from frame 1 to 2, End reached 1,500 and Tab then Space changed the count to 1,499. Escape discarded the change. Reopen, exclude frame 2, apply, cancel setup and reopen. The selection still had 1,499 kept. A separate 2,160 × 3,840 standalone edit reached Compare by keyboard. Six Right presses moved its labelled divider from 50% to 56% without another render.
- **Windows.** The [review checks](../windows/tests/Program.cs) cover indexing a synthetic 3,000-frame reply, cancellation and elapsed hours. A separate test helper emitting a partial 33 MB reply exposed a JSON error on cancellation. A cancelled read now waits for exit and skips parsing the truncated line. Invalid JSON on an active request still fails.

The first Windows 11 installation reproduced a navigation defect. Right and End worked, but Page Up left the slider at exposure 2. The revised MSI handles page keys before the surrounding scroll view can consume them. The [installed review check](../windows/test-review.ps1) passed twice. Right reached 2, Page Up reached 12, Page Down returned to 2, End reached 1,500 and Tab then Space toggled inclusion. Escape returned focus to Review frames. The slider became accessible in 1.63 s and 1.24 s from activation, including automation delays. Lifetime app peak working set reached 279.3 and then 333.7 MiB. These peaks exclude the child helper. The system folder picker was automated separately from this keyboard check.

The [candidate builds](https://github.com/tks98/darkroom/actions/runs/52187866825) passed after moving WiX out of the cached Rust target directory. The final Ubuntu package contained byte-identical GTK and workspace executables to the installed package used above.

### Mac keyboard response on real images

On the 32 GiB Apple silicon host, the [keyboard fixture](../macos/tests/Layout.swift) hosted the drawing surface in a 900 × 680 offscreen AppKit window. Each run loaded a disposable copy of a finished project processed with stars kept. Alternate Right and Left for movement, then repeat with Shift for width. For each series discard two warm-ups and time 30 events from dispatch through the observed draft change and layout. Poll the run loop at 0.5 ms and allow 16 ms between events. Verify one change per event, the expected position or width, and no committed renders. All 240 measured events passed.

| Project | Move median / p95 | Resize median / p95 |
| --- | ---: | ---: |
| M31 | 1.24 / 2.27 ms | 1.89 / 3.99 ms |
| M42 | 1.42 / 3.51 ms | 1.03 / 2.45 ms |
| M81 | 1.50 / 3.02 ms | 1.40 / 3.51 ms |
| M110 | 2.02 / 2.89 ms | 1.67 / 2.78 ms |

The longest observed update took 6.86 ms. This measures the draft state and layout only. It excludes compositor presentation, preview inference and the final edit after Return.

### Low-memory import and review

Run `python3 tests/desktop_smoke.py path/to/workspace --large-review` against a release helper with 9 GiB free in the temporary directory. It creates an isolated cache and 1,500 synthetic 1,920 × 1,080 Bayer exposures with distinct header IDs and identical pixels. It checks counts and previews and removes its own temporary directory. It includes Python JSON decoding in the reported times. For the separate guest measurements below, time the installed helper through exit, then parse the result. Run `samples` first and pass its group and digest to `review`. The 5.8 GiB logical input used APFS clones on Sonoma and separate files on the two x64 guests.

| Guest | Initial inspection | Review | Peak helper memory, inspection / review |
| --- | ---: | ---: | ---: |
| Sonoma, 8 GiB, repeat | 91.50 s | 0.90 s | 109.9 / 40.7 MiB |
| Ubuntu, 7 GiB | 5.79 s | 0.27 s | 49.1 / 36.6 MiB |
| Windows 11, 7 GiB, first package | 11.83 s | 1.24 s | 66.9 / 46.9 MiB |
| Windows 11, 7 GiB, revised package | 20.97 s | 1.16 s | 51.1 / 46.7 MiB |

Windows repeated the scan after reboot and reinstall, reusing the files on disk. The first run immediately followed file generation. The two Unix guests report maximum RSS. Windows sampled peak working set every 25 ms, so it can miss an allocation immediately before exit. These are single observations on different virtual hardware, with different disk caches. The times do not establish a platform ranking or a speedup over Beta 3. The script on the 32 GiB Mac host took 1.39 s and 0.32 s including JSON decoding.

The first Sonoma attempt took 94.71 s and 1.63 s. The repeated inspection spent 5.09 s in user code and 18.50 s in the kernel. A separate sequential read of the same files into the null device took 54.07 s. The guest had only about 2 GiB disk headroom and reported zero swap use. Slow reads alone can dominate this workload. Establish a fresh storage baseline before changing the scanner.

The Ubuntu app reached a peak RSS of 305 MiB across three review openings. The first dialog was accessible about 1.6 s after the action, including a 250 ms settling delay and accessibility polling. Its systemd unit peaked at 1.70 GiB including cache and children, with no swap. The separate large editor check peaked at 403 MiB app RSS.

These tests exercise large import, review and selected editor interactions. They leave full stacking, raw master construction, mosaic and drizzle pressure in P1.4 open. The synthetic field cannot establish registration success or photograph quality. A full screen-reader listening pass, physical external-drive timings and latency distributions on real projects remain separate checks.

## Phase 4 · Low-memory stacking and screen readers

### Real stacks

Compared the Phase 3 executable with the Phase 4 engine on an M1 Max with 32 GB unified memory. Each run used a fresh work directory, the same inputs, Metal, direct FITS overflow and `DARKROOM_PROFILE=1`. Time covers the stacker's own timer. Peak is the process memory footprint from macOS `/usr/bin/time -l`. GB is decimal throughout. Each pair is one run in each configuration, so small timing differences cannot establish a speedup.

| Project | Registered / input | Kept | Frame budget (GB) | Seconds before → after | Peak GB before → after | GB reread | Rows repacked |
|---|---:|---:|---:|---:|---:|---:|---:|
| M31 | 1,467 / 1,467 | 1,178 | 2 | 15.7 → 15.6 | 4.15 → 4.14 | 30.66 | 6,862,649 |
| M42 | 816 / 816 | 703 | 2 | 8.5 → 8.6 | 4.02 → 4.01 | 14.31 | 3,241,744 |
| M27 | 40 / 42 | 35 | 0.25 | 0.3 → 0.3 | 0.94 → 0.94 | 0.38 | 61,308 |
| IC 1805 mosaic | 200 / 200 | 165 | 0.25 | 2.9 → 2.6 | 3.25 → 3.28 | 10.23 | 4,735,676 |
| M31 2× Bayer drizzle | 36 / 36 | 30 | 0.25 | 0.7 → 0.6 | 1.33 → 1.37 | 0.55 | 126,582 |

Every before/after pair passed a byte comparison of the entire `stack.fit`. The five revised stacks had finite pixels. M31 and M42 used a supplied dark with a temperature warning. [OriginStack M27](https://zenodo.org/records/23896478) used the supplied dark and flat, with a warning about the 62-day interval between flat and lights. The mosaic used no dark. These are regression checks, not endorsements of those calibration choices. [Memory accounting](performance.md#how-stack-works) explains why the frame budget is smaller than the footprint. The mosaic's repeated reads warrant a separate storage test.

**Cache crossover check.** Repeated the full M31 and M42 projects with the same revised executable and budgets of 2, 0.25, 0.25 and 2 GB in that order. All eight files matched the Phase 3 baseline. On M31, peak footprint fell from 4.14 to 2.82–2.84 GB and stack time was 14.9–15.9 s versus 14.9–15.0 s. On M42 the corresponding peaks were 4.01–4.02 and 2.64–2.65 GB, with times of 8.3 s versus 8.1–8.2 s. Retaining 7 frames instead of 60 changed logical rereads from 30.66 to 31.65 GB on M31 and 14.31 to 14.21 GB on M42. The smaller budget also changes read-ahead. Filesystem cache state was uncontrolled. Keep the automatic policy until slower storage is measured.

### Building a master

The local Seestar projects had a master dark but no independent raw dark sequence. For a repeatable stress case we supplied 48 copies of that master as separate input files, then calibrated and stacked 36 real S30 Pro M31 exposures. This exercises the master builder and measures memory. Identical samples make clipping unusually easy. Separate automated tests vary pixels, FITS scaling, flat normalization, bias subtraction and the last band, and check malformed inputs.

- Metal on the 32 GB host used 2.21 GB → 1.26 GB peak footprint for the complete command.
- CPU in an 8 GB Sonoma VM with a 0.25 GB cache used 1.75 GB → 0.60 GB maximum resident memory. At 250 copies, the new implementation completed with 0.50 GB maximum resident memory. Just the previous implementation's decoded input planes would require 8.29 GB at that count. We did not attempt the 250-file baseline in this VM.

Both 48-file pairs produced identical masters and stacks on their respective backends. The 250-file stack matched the revised 48-file CPU stack. The 250-file master records a different input count.

A separate M27 stress case exercised the full bias, dark and flat folder path with 16 copies of each supplied calibration file. The three generated masters and the resulting stack matched the old executable byte for byte. Peak footprint fell from 1.34 to 1.07 GB. The measurements do not separate GPU allocations, establish swap-free operation or qualify 3,000 independent exposures. Independent dark and flat sequences, a 16 GB machine and slow external storage remain useful follow-ups.

### Screen-reader checks

- **VoiceOver, Sonoma.** Opened the packaged app, imported the 36 M31 lights and located Review frames with VoiceOver search. The caption panel read the frame number, warnings, stars, sky, width, roundness, time and selection. Activating the card announced “Excluded”. Cancel returned to Review frames.
- **Narrator, Windows 11.** Installed the x64 MSI in the clean VM. Imported 15 synthetic exposures. Narrator's focus outline followed Open folder, Processing, frame review and the inclusion checkbox. End, Tab and Space excluded frame 15, and Escape returned to Review frames. The [UI Automation regression](../windows/test-review.ps1) passed with Narrator active, including matching quality descriptions. The headless session did not provide a speech transcript or audible verification.
- **Orca, Ubuntu 24.04.** Added 15 synthetic exposures to an existing test project. Orca's speech log announced Recommended stacking, the first and last exposure positions, quality and warnings, the unchecked state, 14 kept and the return to Review frames with one exclusion. The [AT-SPI check](../linux/test-review.py) passed on the slider and checkbox.

The first Ubuntu build lost focus after dismissing the setup confirmation. In the revised package Orca announced Check setup on return, both before and after a frame exclusion. We also fed a copy of the app simulated download updates in the offline VM. AT-SPI exposed the Downloading progress bar at 23% and 58%. Orca 46.1 spoke 57% for the latter, a one-point difference from the displayed value. No models were downloaded. The screen-reader evidence covers these tasks, not a full spoken walkthrough of all controls.

## Phase 5 · Storage, independent calibration and recovery

### Reading over a slower connection

On the M1 Max, we ran two 120-frame M31 selections with a supplied dark, Metal and a 0.25 GB frame cache. All work and temporary files stayed on local SSD. The network input was mounted read-only over SMB. Times are seconds reported by the stacker. Each row gives execution order. The last row revisits selection A.

| Source and selection | Kept | First run | Next run |
|---|---:|---:|---:|
| SSD A | 101 | Direct 1.3 | Temporary 2.0 |
| SMB A | 101 | Direct 20.4 | Temporary 2.9 |
| SMB B | 105 | Temporary 20.4 | Direct 1.7 |
| SMB A again | 101 | Temporary 20.1 | Direct 1.0 |

Within each selection all stack FITS files matched byte for byte. The initial read accounted for about 19 seconds of a 20-second network run. Direct overflow on A reread 1,774,189,440 logical FITS bytes and repacked 404,915 rows. The alternative read 1,819,255,680 bytes of local scratch. Logical reads include cache hits. Changing the run order reversed the apparent winner. We kept direct overflow as the default. We did not flush caches, measure network traffic or test a removable drive.

### Independent raw masters

We used Matthew Craig's [Sample raw images from thermo-electrically cooled CCD](https://doi.org/10.5281/zenodo.3245296), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), Example 2 of the Astropy CCD guide. The archive MD5 matched the published value. No images are redistributed. The 4109 × 4096 monochrome sequence is independent of our Seestar sessions. We combined ten bias frames, ten 90-second darks and ten flats separately, applying the master bias to the flats. None of these masters were applied to Seestar lights.

Compared with the whole-frame builder at `a297729`, all three FITS files matched exactly. In two runs per implementation in ABBA order, maximum resident memory for the three consecutive builds fell from 1.32 GB to 0.30–0.31 GB. Elapsed times were 6.71 and 4.78 seconds before, 5.50 and 5.74 seconds after. The timing ranges overlap. Use separate Cargo target directories for the two source trees and verify the source paths in the build dependency files.

To repeat the hash check, set `DARKROOM_CCD_EXAMPLE` to the directory containing the extracted FITS files and run `cargo test --release --locked --test cli_e2e independent_calibration -- --ignored`. The test uses filename order and requires no network access.

### Beginner workflow and interruption

The [Mac integration check](../macos/README.md#local-checks) hosts the actual SwiftUI workspace, calls the library actions and runs the release helper. It uses a private test index, installed GraXpert models, 0.25 GB stack cache and no star separation. It covers folder drop handling through reopening a saved version. App actions bypass the Finder drag and save dialogs. The data in each field consisted of 18 full-resolution 30-second S30 Pro exposures and a supplied dark. Both runs registered 18 frames and kept 17. The M31 dark temperature warning was common to both storage strategies.

- On the 32 GiB M1 Max, M31 took 20.0 seconds from inspection through a Vivid edit, version save, JPEG and TIFF export and reopen. M42 also completed. The test checks JPEG dimensions and absence of GPS and EXIF dictionaries, byte equality of the TIFF and rendered buffer, and the reopened settings and version.
- We deliberately terminated only the M42 test helper during denoising. The app offered recovery guidance. A new process resumed at denoise, reached both exports and reopened the edited version in 14.2 seconds. Checksums matched for the 19 inputs, stack, background-corrected image, colour image and the stack and colour records.
- On 8 GiB Sonoma, the kernel explicitly logged a low-swap kill of the M31 helper during batch-eight Core ML inference. The first failed run reached 5.64 GB maximum RSS, leaving 181 MiB of disk space. The UI surfaced a backend announcement as the error. Darkroom now gives disk, memory and resume guidance on unexpected termination. Ordinary helper errors retain their diagnostic. Automatic retry remains limited to the known shape assertion.
- After restarting the guest and clearing disposable compiled graphs, the same project resumed under the one-tile helper with 3.0 GiB free. The stage logs confirmed batch 1 and no restart of stack, BGE or colour. Recovery through both exports and reopen took 337.7 seconds. Maximum RSS was 2.77 GB. Swap stayed at zero at the sampled intervals and all 19 inputs passed SHA-256 verification. Disk availability differed between attempts, so this is a recovery result on virtual hardware, not an isolated estimate of the batch effect on a physical Mac.
- A fresh M31 import in the same guest started with 1.6 GiB free and a warm model cache. Processing, a Vivid edit, version save, both exports and reopen took 341.2 seconds. The guest reported 2.92 GB maximum RSS, no swap at the sampled intervals and denoise algorithm 5. The stack, SPCC result, denoised FITS and unedited final TIFF matched the resumed run byte for byte. The two projects used different looks after processing, so this comparison stops before the look edits. All 19 inputs still matched.

## Reproduction and acceptance

### P0.1 · Mac project switch

[Editing.swift](../macos/Editing.swift) 314–336 and 381–411, [Projects.swift](../macos/Projects.swift) 299–345, [Workspace.swift](../macos/Workspace.swift) 229–242 and [Result.swift](../macos/Result.swift) 29–32.

1. Open the 96 × 96 synthetic project from the [Mac integration suite](../macos/tests/main.swift). Let a saturation edit to 1.8 finish. Export is available.
2. Change saturation to 1.6. Immediately open a different recent project. In the isolated harness the second project had a decodable TIFF. A test wrapper delayed just that project's helper information request by 450 ms and returned failure. All other requests used the released helper.
3. The 180 ms timer fires while the library is busy. The render guard returns before clearing the pending request. After the error and another second, the original project was still active, its latest pixels had not arrived, both pending and previewing were true and export remained disabled.

On failure or return from a read-only preview, reconcile only if the same project and edit are still active. If a render is missing, request it. Simply enabling Export risks sharing old pixels. Test fast and delayed success, failure, a second edit during recovery and close. The last edit must render and export without another slider movement. A previous project must never replace the new one.

### P0.2 · Undo after a rejected crop

[Shared history and crop checks](../src/editor/mod.rs) 214–288, [WinUI](../windows/PhotoEditor.cs) 239–282 and [GTK](../linux/src/editor.rs) 194–285.

On a 1,920-pixel-wide project, start with the complete initial control map. Set left trim to 60%, wait for a successful preview, then set right trim to 50%. Each control independently allows this value. The pair is invalid. Keep the last successful history as the clients do and send the displayed edits with step −1.

| Operation | Observed helper response |
| --- | --- |
| Left 60% | 768 px, Undo available |
| Add right 50% | Rejected, no replacement history |
| Undo | 1,920 px, both trims zero |
| Redo | 768 px, left 60% recovered |

The history cursor already points at the last valid state. A further step skips it. Recover that state first or restore it on error, with a visible explanation. Keep the invalid draft out of history. Check first-edit failure, valid → invalid → Undo → Undo → Redo, refining an invalid crop, and source changes during preview. Save and export must still require a current valid render.

### P0.3 · Commands, cancellation and close

- [WinUI](../windows/PhotoEditor.cs) 204–217 and 239–282 and [GTK](../linux/src/editor.rs) 90–108 and 194–240 return early from Looks, suggestions or a history step while a preview is pending. Reset or a version change can supersede a gesture before its result enters history. Disable unavailable actions visibly or queue a deliberate action once. Test a completed drag followed immediately by Undo, Reset or loading a version. Continuous samples need not each become an undo step.
- GTK waits in fixed 180 ms intervals. A change just after a wait starts can take nearly 360 ms to dispatch even with an idle helper. An active request runs to completion before another wait. [GTK process tracking](../linux/src/main.rs) 110–116 only exposes the session child there. Closing the editor can discard the response while the editor helper continues. [WinUI cancellation](../windows/Engine.cs) 22–45 asks the child to exit, without a barrier in the next slider event. Measure actual overlap before assuming a resource leak.
- On [Mac selective edits](../macos/Selective.swift) 42–55 and 160–187, every change clears the result and displayed preview before the 160 ms delay. Comparison can disappear during a drag. Retain the most recent same-project, same-view frame with an updating indicator. Keep Apply disabled until the current result arrives. Never present a mask as edited pixels.

Exercise ten rapid reversals, a slow result finishing after a fast one, mode changes, a failed render, close during Looks and immediate reopen. Require the latest request to win, no silent command drops, no writes from a stale revision and no abandoned helper. Record maximum live renders and time to exit. Keep save and export verification independent of draft scheduling.

## Measurements

Apple M1 Max, 32 GiB, local APFS, ad hoc signed Mac Build 27 from the published disk image. All new inputs were synthetic and isolated. These are helper timings on one host. They exclude native scheduling, display, human interaction and Windows or Linux process overhead. See the [Beta 3 installed tests](releases/beta3-desktop-checks.md) for the separate real-sky and VM evidence.

### Frame review

Each synthetic exposure was 2,160 × 3,840, monochrome 16-bit GRBG with an S30 Pro broadband header and a 30-second exposure. APFS clones had distinct header IDs and shared pixel data. Every frame was retained. The helper read from a local volume with repeated access to the same physical blocks. This deliberately isolates the repeated processing and response cost. It cannot predict external-drive throughput or the cost of diverse skies.

| Frames | Samples | Subsequent review | Full in one call | Review response |
| ---: | ---: | ---: | ---: | ---: |
| 1,500 | 4.05 s | 3.93 s | 3.96 s | 15.90 MiB |
| 3,000 | 7.81 s | 9.13 s | 8.32 s | 31.79 MiB |

One sequence per size, in table order. At 3,000 frames two additional summary → review sequences took 8.19 → 9.13 s and 8.06 → 8.50 s. The summary response was only 911 bytes. Sending the full result by default would shift cost to people who skip Review, including the cost of decoding every thumbnail field. Rechecking calibration after two exclusions took 0.49 s each time. Peak review helper RSS ranged from 353 to 395 MiB across the three 3,000-frame requests, excluding the client.

[WinUI](../windows/MainWindow.xaml.cs) 284–290 and 327 requests summary, [GTK](../linux/src/main.rs) 211 and 1256–1267 requests samples. Both request review separately. [Mac](../macos/Import.swift) 205 expects all previews on the initial scan. [Rust import](../src/import/mod.rs) 483–514 and [inspection](../src/inspect.rs) 170–201 analyze each file in all three modes. A second pass over 3,000 distinct files represents another 49.77 GB of logical pixel input. Calibration already avoids it.

Test retaining bounded inspection results for the active selection and generating visible thumbnails on demand. Compare against a single full scan. First feedback and memory must hold up when Review is never opened. Check exact ordered frame IDs, flags, review images, group digest, changed originals, changed master, exclusions and reconnect before reusing anything. Measure time to first usable card, UI stalls, response bytes and peak memory in both processes. A single 32 MiB response can have additional copies during JSON decoding.

### Editing and the cache limit

The shared editor protocol used by WinUI and GTK launches a fresh process per request. Median milliseconds below include startup, verified input reads, rendering, helper output and local JSON parsing. Each series discarded one warm-up, then measured 12 previews, six opens or three five-look requests. The same process never served two of these requests.

| Image | Open | Unchanged | Midtone | Background light | Compare with original | Five looks |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1,920 × 1,080 | 30.5 | 65.9 | 117.5 | 85.5 | 152.0 | 240.5 |
| 2,160 × 3,840 | 95.5 | 128.8 | 332.1 | 200.2 | 370.1 | 901.8 |

At 8.3 MP separate single calls under the system time utility reported peak helper RSS of 173 MiB unchanged, 427 MiB for midtone, 300 MiB for background light, 428 MiB for compare and 745 MiB for five looks. The latter returns just 34,442 bytes on this fixture. [Editor rendering](../src/editor/mod.rs) 289–346 and 534–546 renders each look at full resolution before shrinking it to 240 pixels. The 180 ms client delay is additional. The timings do not isolate hashing or prove that JSON dominates.

For a controlled test, both arms used the [Mac preview protocol](../examples/workspace.rs) 49–60 with the same full-size TIFF output. Alternate the order of starting a fresh worker and sending to one reused worker, pairing the same request in each round. Exclude the first pair, take 12 pairs per row and time through the reply, excluding process shutdown and checksum checks. Each output matched the other arm and the corresponding shared editor TIFF export byte for byte. The two settings in each series produced distinct outputs.

| Image | Alternating edit | Fresh median | Reused median |
| --- | --- | ---: | ---: |
| 1,920 × 1,080 | Midtone | 72.5 ms | 57.6 ms |
| 1,920 × 1,080 | Background light | 80.2 ms | 14.5 ms |
| 2,160 × 3,840 | Midtone | 257.0 ms | 233.6 ms |
| 2,160 × 3,840 | Background light | 279.2 ms | 53.7 ms |
| 2,456 × 4,096 | Background light | 372.6 ms | 75.1 ms |
| 2,460 × 4,096 | Background light | 334.9 ms | 305.0 ms |

**Four extra columns mattered.** Repeating the final two sizes in reverse order gave 282.4 ms at the larger size and 66.4 ms at the smaller size for the reused worker. [Preview::render](../src/experiment.rs) 194–247 retains the base and masks only through 10,066,329 pixels under its 192 MiB retention policy. These images straddle that cutoff. Background light can reuse a fixed finish and masks. A midtone change invalidates the finish. This comparison measures process and cache reuse together. It does not predict the speedup of moving the other clients to a worker, or the Mac's interactive Metal draft speed.

**Next test.** Time the entire path on each installed app from input through first changed pixel and final verified render. Record median and 95th percentile over at least 30 interactions per case, input-to-paint stalls, bytes read, peak combined memory and superseded work. Use a small frame, 8.3 MP, both sides of the cache limit and a real mosaic. Compare event scheduling alone, reuse for fixed-base edits and a bounded display-size draft separately. Include split view, masks and rapid reversals. Test the first visible look separately from the fifth. Keep full-resolution save and export checks, reject changed sources even with the same timestamp, compare exact export bytes and check that closing frees retained memory.

### Repeating the measurements

- Use the packaged workspace helper and disposable projects, with an isolated cache and no external star separation. For editing, use three-plane big-endian float FITS. For each plane numbered 0–2, sample index i from zero in row-major order and set the sample to ((17 × i + 31 × plane) mod 239) / 239. Import with the [standalone test workflow](../tests/desktop_smoke.py) in stretch-only mode.
- Use the revision from the editor open request. Alternate mid values 0.33 and 0.35 or skyLight values 0.03 and 0.05. Compare used mid 0.33 and the original. Send empty edits for the remaining operations. For the paired worker test, keep the project fixed, use a fresh destination per request and verify each TIFF before cleaning up.
- For scan tests use the camera fields in the [S30 Pro preset](../presets/cameras/seestar-s30-pro.toml), gain 80 and no dark. Generate integers 1,500–1,599 using NumPy default_rng seed 46, signed 16-bit. Add 17 × 17 spots with integer height 14,000 × exp(−r²/6), starting at pixel (50, 50), every 109 columns and 112 rows, ending at least 20 pixels from the edge. Clone locally and vary an integer FRAMEID in the first header block. Verify the selected count. Pass the original group and digest into review. Timings include the helper and writing stdout to a local file, excluding subsequent JSON parsing. Sample and full timings come from separate calls.
- Keep fixture files, photos, project metadata and logs outside Git. Repeat disk tests with independent real files on internal and external drives. These synthetic scans exercise neither stacking nor astronomical fidelity.

## Native usability

| Client | Finding from source | Acceptance test |
| --- | --- | --- |
| Mac | [Curves.swift](../macos/Curves.swift) 16–35, 47 and 94–124 selects 25%, 50% and 75% via drag. Keyboard increments adjust the selected point, initially 50%. Ellipse drawing is pointer-driven. | Select every point and position a mask without a pointer. Verify labelled values and changes with VoiceOver. |
| Windows | [MainWindow.xaml.cs](../windows/MainWindow.xaml.cs) 56 and 426 formats minutes and seconds, dropping elapsed hours. [Engine.cs](../windows/Engine.cs) 41–45 decodes the complete scan line in one operation. | Check 59:59, 1:00:00 and 2:03:04 during and after processing. Verify input responsiveness while loading review and Narrator focus after a failed preview. |
| Linux | [Editor](../linux/src/editor.rs) 290–305 and 599–614 can ask for a destination before rejecting a pending or mask preview. [Setup guidance](../linux/src/main.rs) 625, 754–758 and 826–829 routes users through New photograph, risking a repeated review. | Check availability before opening the picker. After setup, revalidate the selected group and preserve valid exclusions, dark choice and look. Test with Orca. |

For each installed client repeat import, processing interruption, recovery with a disconnected drive, edit, comparison, saved versions, reopening and both exports. Check keyboard-only use, spoken status, high display scaling and short windows. Include two sessions of the same target. A fresh human usability study and actual spoken output remain open. The previous [installer observations](releases/beta3-desktop-checks.md) do not substitute for those tests.

## Engine and resource limits

- **Memory.** [Budget selection](../src/pipeline.rs) 1513–1553 uses a quarter of reported physical memory up to 16 billion bytes by default. This covers frame storage, not total process memory. Check effective limits in containers and on shared-memory GPUs. [Raw master construction](../src/calib.rs) 241–303 retains float planes. At 250 full-size planes the data alone requires 7.72 GiB. This concerns building masters from raw calibrations, unlike the common prebuilt master case.
- **Rereads.** An illustrative 8 GiB case uses a 2 GiB frame budget, all 3,000 frames retained at 2,160 × 3,840, original-size canvas, identity transforms, 16-bit lights and a 1 GiB GPU strip target. [Stack](../src/stack.rs) 783–792 and 1275 allows 64 cached frames and 512 MiB read-ahead for 2,936 streamed frames. [GPU](../src/gpu.rs) 25, 113–124, 435–439 and 756–765 gives 20 output rows per strip and 48 requested rows for interior bands including the warp and CFA margins. An uncached refill reads up to four more rows for calibration. [Frame store](../src/framestore.rs) 168–173 and 306–375 can retain 42 rows. Oversized windows are discarded. This predicts repeated reads across 192 strips. It is a calculation, not an observed device workload. Framing, rotation, rejection, storage limits and backend change it.
- **Qualification.** Exercise 1,500 and 3,000 independent exposures with 8, 16 and 32 GiB limits, separately for normal stacking, raw masters, mosaic and drizzle 2. Record process and GPU peaks, swap, disk headroom, source bytes reread, rows repacked, total time, cancellation and recovery. Check prebuilt and raw masters separately. Compare frame order and output hashes with the same backend. Only pursue a rolling read window or row-banded master builder if the measurements warrant it.
- **Linux inference.** CPU denoising used 432.8 of 452.4 seconds on the [three-core Intel test](releases/beta3-desktop-checks.md#hardware-and-usability). This establishes a bottleneck for that configuration. It cannot establish NVIDIA performance or the value of changing models. Compare CPU and optional acceleration on the same supported machine, with actual provider logs, output checks and fallback tests.

## Decision after cross-review

The reviewers challenged three assumptions. A reused process gives very different gains by edit type. Returning fewer thumbnails does not remove image inspection. Increasing memory limits can harm exactly the low-memory machines that need better responsiveness. Start with regression tests for P0.1–3, then measure native interaction and real storage before choosing further changes. This audit introduces no processing, cache, UI or release changes.

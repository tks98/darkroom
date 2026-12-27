# Beta 4 performance and usability audit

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

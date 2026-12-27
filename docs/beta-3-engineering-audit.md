# Beta 3 engineering audit

**Decision** — Hold the feature set at [Desktop Beta 2](releases/desktop-beta.2.md). Resolve six correctness and recovery issues before shipping Beta 3. Start by reproducing each one in a permanent regression test. Keep GraXpert, the existing stack algorithms and the three native clients as the baseline.

**Scope** — The audit covers main at `cc00559557d6814ee66bc6347b3a8e881304c667` (tag `desktop-beta.2`). The diff from the [installer source](https://github.com/tks98/darkroom/tree/018b44fe3f96a2356aa3311e3549d251e613e41b) contains 20 Markdown changes only. Line references below refer to that tag. This report records the pre-fix review. See [Beta 3 implementation and compatibility](history.md#beta-3-source) for the work that followed.

## Decision record

The Rust and image-quality reviewer, Windows and Linux reviewer, reliability and privacy reviewer, and Mac and integration lead agreed on the **priority tiers** after cross-review. The sequence within each tier is the lead's recommendation, based on potential for lost work or wrong pixels, reach, recoverability and dependencies. There is no field incidence estimate. We found no evidence here that Beta 2 deletes original exposures or requires an emergency rollback.

| Order | ID | User impact | Verification |
| --- | --- | --- | --- |
| 1 | A | A failed Mac autosave can discard the most recent adjustments | Reproduced, independently traced by two peers |
| 2 | B | An interrupted or mismatched photograph can appear ready to export | Reproduced on the shared helper and Mac |
| 3 | C | A damaged intermediate can produce a newly verified wrong photograph | Reproduced on the cached pipeline suffix |
| 4 | D | Frame exclusions can leave the wrong temperature dark selected | Reproduced through calibration |
| 5 | E | A floating-point FITS stack can lose almost all contrast | Reproduced through stretch-only import |
| 6 | F | Valid stretch settings or a mostly black field can yield non-finite pixels | Reproduced in the CLI and engine |
| 7 | G | A complete Windows result can be inaccessible offline | Traced, files remain intact |
| 8 | H | Setup can block the Linux app or leave large Windows partial downloads | Traced |
| 9 | I | Export format can disagree with the button, and externally tagged copies can retain metadata | Traced, restricted paths |
| 10 | J | Linked stretch can miss the selected background on high-pedestal inputs | Measured on the isolated curve |

**P1 covers A–F. P2 covers G–J.** A, B and E can start independently after the audit. Use B's recorded-output checks in C and G. Separate F from J so a numerical guard does not unintentionally change ordinary photographs. Add a regression test with every fix, including the successful control case.

## P1 · Beta 3 release gates

### A · Keep Mac edits pending until the primary save succeeds

[Editing.swift](../macos/Editing.swift) 247–299, [Projects.swift](../macos/Projects.swift) 236–285, [main.swift](../macos/main.swift) 165–170. `finishGesture` records an adjustment in memory before `saveEdits` writes it. A failed write shows an alert. Later, equality with that in-memory entry suppresses another save and navigation or quit can discard the only copy.

In a disposable library we blocked the primary history path, changed `mid` from 0.45 to 0.22, observed the save error, restored write access and returned to the library. Reopening showed 0.45. No retry occurred. Older saved versions survived. Saving a subsequent edit can commit the pending changes, and a backup-only failure leaves a valid primary.

**Acceptance** — Track unsaved changes separately from undo position. On switch, import, close or quit, allow retry, staying or explicit discard. A retry after restored access must persist 0.22 without another slider change. A stale revision must never overwrite another writer. A backup-only warning must still allow navigation. Include undo, redo and named versions.

### B · Use the same finish evidence across import and open paths

[Single-image import](../src/import/single.rs) 182–219 calls finish directly. The [pipeline](../src/pipeline.rs) 682–714 and 1250–1267 normally mark finish incomplete before writing and record both hashes after success. Without a record [finals.rs](../src/finals.rs) 35–60, 99–118 falls back to decoding and matching dimensions. Swapping JPEGs between distinct 256 × 256 standalone imports passed `--validate-finals`.

Separately, [Mac Session](../macos/Engine.swift) 175–188 and the [workspace information request](../examples/workspace.rs) 103–149 read a TIFF and settings without enforcing the recorded finish state. On a valid synthetic pair, the Mac and shared validator accepted the control. Marking finish incomplete or changing only the expected TIFF hash made the helper reject the project. In both cases the Mac opened it with export enabled.

**Acceptance** — Route display, stretch-only and full standalone processing, including restart, through the same Rust finish transaction. Mac open must respect an incomplete record and verify the TIFF it actually displays. Preserve deliberate legacy TIFF-only opening when no record exists. Test interruption between renames, same-size replacement, a stale hash, normal recovery and legacy opening. An explicit legacy open must never certify a pending job as complete.

### C · Verify intermediate pixels before trusting a skipped stage

[Pipeline](../src/pipeline.rs) 697–714, 1010–1145, 1230–1267. Stack and finish have content checks. Middle stages largely rely on paths, parameters and times. After a successful synthetic stretch and finish, a reviewer replaced `stretched.tif` with a newer valid 128 × 128 TIFF. The cached run skipped stretch and repeated finish. The first final sample moved from 0.04733 to 0.749996 and the new final passed validation. Truncation instead made finish fail twice. Explicit regeneration restored 0.04733.

This needs an altered intermediate with a surviving record and a reused upstream path. Missing files, newer inputs and a rerun upstream already cause work to repeat. Ordinary cancellation alone was not shown to cause this failure.

**Acceptance** — Record size and digest for intermediates consumed downstream, starting with the stretched TIFF and linear inputs. Verify before reuse and invalidate from the first mismatch. Cover preserved timestamps, both sky and target outputs, legacy records and an unchanged warm run. Measure extra reads on large projects. Avoid hashing unrelated display thumbnails on every resume.

### D · Match the dark to the lights that survive review

[Import](../src/import/mod.rs) 249–252, 284–315, 388–399, 435–450. The survey and dark search run before manual exclusions. With two 5 °C lights, three 25 °C lights and matching masters, review chose 25 °C. Excluding every warm frame still wrote the 25 °C master to the recipe. The pipeline reported a 20 °C mismatch. The fixture stopped at low-star registration, so the visual effect was not measured.

**Acceptance** — Preserve review indices against the full group. Recompute the recommended master and temperature difference from the retained lights plus prior nights, and show any change before processing. Bind the choice, retained selection and master identity to the reviewed request and recovery record. Verify mixed temperatures, additions, missing masters, explicit no-dark and legacy resume. Preserve the existing desktop single-master policy.

### E · Interpret FITS scaling and guard linear input units

[FITS parsing](../src/fits.rs) 137–142, 287–294, 426–470 and [single-image scan and processing](../src/import/single.rs) 94–145. Two separate faults require separate tests.

- A 100–355 floating-point ramp with `BSCALE=1.0D-4` produced one output level. Replacing D with E produced 256. The current parser defaults a failed scale parse to one. Use one FITS numeric parser, support D exponents and reject present malformed or non-finite scaling. Preserve defaults for absent cards. Verify both BSCALE and BZERO.
- A 256 × 256 float RGB ramp at 1200–1455 produced two levels with a median near 1. Dividing the fixture by 65535 produced 256 levels and a median near 0.111. The display path checks range, while linear paths accept detector counts. Detect clearly incompatible units during scan and process, explain the required scale and avoid guessing a divisor. Preserve legitimate modest negative values and bright outliers.

All clients offer the shared standalone workflow. Ordinary integer Seestar light folders follow a different path. The exact loss above was measured in stretch-only mode. Test full processing separately.

### F · Keep the stretch finite at its endpoints

[Linked autostretch](../src/stretch.rs) 216–261 and [configuration](../src/config.rs) 809. With `--shadows 0` on a normalized RGB ramp, half the pixels became non-finite. A fixture with 60% black and 40% at 0.01 also failed. A zero midtone and zero clipped input cause a zero denominator.

**Acceptance** — Define finite behavior for degenerate distributions or reject an impossible target before writing. Test black, white, constant, mostly black and ordinary fields with both default and boundary settings. Preserve ordinary output until J. Apply stage versioning to changes that affect output, record numerical impact and compare M31 and M42.

## P2 · Resolve before stable

### G · Recover a finished result after an interrupted library update

[Windows](../windows/MainWindow.xaml.cs) 380–415, 471–500, 580–587 and [Linux](../linux/src/main.rs) 223–237, 707–709, 897–903. If the helper finishes and the user cancels verification or the app closes before the library update, Windows can require the offline originals even on direct Open. Linux has a manual Open workaround. Mac also has a separate [carry-edits step](../macos/Import.swift) 494–520.

**Acceptance** — First provide a verified read-only open that leaves Resume intact. Only clear Resume with evidence bound to this run, its recovery ID, recipe, inputs and final hashes under the project lock. Test termination after helper success, disconnected originals, active writer, wrong ID, stale previous finals and pending carried edits. A valid prior photograph alone cannot prove a new run completed.

### H · Make setup cancellation safe and predictable

[Linux](../linux/src/main.rs) 90–93, 721–729, 1194–1203 only registers session jobs for cancellation and prevents closing while setup runs. [Windows](../windows/Engine.cs) 23–27 can kill a download before [Rust cleanup](../src/models.rs) 205–265. Repeated late cancellations could leave roughly one model's worth of temporary data each time. No disk-fill incident was reproduced.

**Acceptance** — Offer cooperative cancellation and a bounded exit path. Clean up only files attributable to the stopped operation, as in [Mac setup](../macos/Setup.swift) 15–39, 114–125. Use a throttled local test stream, stop during file two, retry, and verify partials from other jobs, completed models, library and versions are intact. Allow model-free work. Check that cold-cache review and resume explain required downloads.

### I · Keep the requested format and sharing guarantees

[GTK project export](../linux/src/main.rs) 934–954 copies the selected format regardless of suffix. [GTK editor](../linux/src/editor.rs) 586–603 passes only the path and [Rust](../src/editor/mod.rs) 592–607 chooses the encoder by suffix. Renaming a requested 16-bit TIFF to a JPEG suffix can therefore produce a mislabeled TIFF on one screen and a lossy JPEG on the other.

[Windows](../windows/MainWindow.xaml.cs) 617–631 and [Linux](../linux/src/main.rs) 269–308 copy original JPEG bytes. A copied or externally tagged pair without fingerprints can retain location metadata. Ordinary Darkroom encoders produce clean JPEGs. No leak from an untouched Seestar project was demonstrated.

**Acceptance** — Pass format explicitly, supply missing extensions and reject conflicts. Verify bytes, bit depth and no overwrites on both surfaces. With a synthetic tagged legacy pair, distinguish original copy from a metadata-free share. Preserve exact copies of clean originals and keep source hashes unchanged.

### J · Calibrate the background target separately

[Stretch](../src/stretch.rs) 227–261 fits the midtone to median minus clip but applies it after dividing by one minus clip. With target 0.10, shadows −2.5 and 255 equal-channel samples spaced by 0.00001, the isolated curve yielded medians 0.1098, 0.1290 and 0.1562 for floors 0.10, 0.25 and 0.40. This measures the curve alone.

**Acceptance** — Fit in the same normalized coordinates used at application. Verify the analytic median and monotonicity on nondegenerate ramps. Inspect real background, cores and colour before accepting a deliberate visual change. Bump the stage version and document differences.

## Performance and engineering work alongside the fixes

### Measure the whole editing path

The WinUI and GTK editors launch a helper per settled preview. [PhotoEditor.cs](../windows/PhotoEditor.cs) 251–265 and [editor.rs](../linux/src/editor.rs) 210–240 feed [Rust](../src/editor/mod.rs) 300–316, 360–376, 423–450. Revision checks read source files, and changed finish controls create a fresh renderer. The Mac uses a [persistent worker](../macos/Preview.swift) with a different output contract.

For a local baseline we exercised the **Windows and Linux helper protocol on Apple M1 Max** using the release build. We enlarged the [synthetic editor fixture](../examples/workspace.rs) 164–194, used `stars = "keep"`, opened once and alternated fresh `--editor` processes for unchanged controls and `mid` moved from 0.45 to 0.33. We discarded one pair and measured nine more per size. Times include process startup, revision verification, rendering, histogram, JPEG response and local JSON parsing. Peak resident memory is the largest helper process observed in each series.

| Synthetic RGB16 dimensions | Unchanged median (range) | Changed median (range) | Peak resident memory |
| --- | --- | --- | --- |
| 1,920 × 1,080 | 64 ms (64–71) | 115 ms (115–120) | 120 MiB |
| 2,000 × 3,773 | 122 ms (122–123) | 308 ms (306–312) | 396 MiB |

These values exclude UI scheduling, display and native platform overhead. They cannot establish the cost of hashing alone or predict performance on Windows or Ubuntu. Next measure input-to-paint median and 95th percentile, file reads, peak memory and cancellation on each installed client. Include a large mosaic and rapid slider reversals. Prototype a bounded revision-keyed worker only if repeated setup or computation dominates. Require the latest edit to win, no orphaned worker on close and unchanged full-resolution exports. Keep revision checks on save and export.

### Exercise memory limits before changing the stacker

[Frame caching](../src/pipeline.rs) 1479–1519 already scales to host memory. The old fixed 16 GB concern does not describe Beta 2. The frame budget is only part of peak use. [Calibration master creation](../src/calib.rs) 258–301 collects decoded planes. 250 monochrome 3,840 × 2,160 frames at four bytes a sample require about **7.72 GiB** for those planes alone. This is calculated for raw calibration folders, separate from the usual prebuilt desktop master. [Temperature contexts](../src/stack.rs) 704–722 also retain multiple calibrations.

Run 1,500 and 3,000 lights on 8, 16 and 32 GiB configurations, separately testing raw calibration, mosaic and drizzle. Record peak resident and GPU memory, swap pressure, temporary space, time, cancellation and recovery. Consider row-banded master reduction if calibration dominates. Check identical pixels and retained-frame order before adopting it.

### Make failure tests routine

- **Shared engine and native boundaries.** Keep scale interpretation, retained-frame calibration, finish records, revision checks and completion proof in Rust. Native clients own file pickers, accessibility, retry prompts and lifecycle. Keep existing platform libraries readable. No cross-platform library migration is needed for these fixes.
- **Every pull request.** Extend [CI](../.github/workflows/tests.yml) 38–55 beyond the current in-process editor comparison and Windows compile. Feed offline fixtures through `--session`, `--validate-finals` and `--editor` as subprocesses. Include a Windows library state test, Mac primary-save failure, interrupted finish, out-of-space write, disconnected drive, corrupt intermediate, spaces and Unicode paths. Ensure malformed or unreadable sibling [version files](../src/editor/mod.rs) 379–399, 581–590 cannot hide good edits or make a committed save appear to have failed.
- **Private image regressions.** Compare M31 dust lanes, M42 core, M81 sky and M110 faint signal. Include Heart or Rosette for large-field coverage and M37 for dense stars. Keep new fixtures synthetic in Git. Require exact bytes for unchanged deterministic paths. For CPU versus GPU, inspect pixel distributions, rejection and coverage maps, clipping and outliers. The [one-field Beta 2 observations](releases/beta2-desktop-checks.md#final-hardware-and-additional-night-tests) cannot define a universal tolerance.
- **Installed candidates.** Repeat clean install and upgrade with cached and missing models, processing interruption, resume offline, add a night, edit, save, restart and both exports. Test keyboard-only use, focus, short windows and scaling. Verify VoiceOver, Narrator speech and Orca through the advanced controls. Check the pointer-driven comparison dividers in [WinUI](../windows/EditorCanvas.cs) 68–100 and [GTK](../linux/src/editor/canvas.rs) 233–261 with a focusable percentage and keyboard alternative. Verify the release archives, notices, checksums and download links against the [release checklist](releases/README.md).
- **Privacy and agents.** Keep checks for revoked grants, stale proposals, bounded snapshots and unchanged originals. [Snapshot validation](../src/agent/mod.rs) 70–128 checks size, checksum, type and dimensions. The tracked documentation image scan reported no EXIF, XMP or ICC. Avoid attaching user logs, paths or camera headers to public bug reports.

## Evidence and limits

The [main CI run](https://github.com/tks98/darkroom/actions/runs/52064489333) succeeded. The audit reran the locked Rust suite locally, with 173 passing and one optional test skipped. The skipped upstream-versus-derived CPU deconvolution parity test passed separately using the pinned local model. The workspace example test, locked release build and compiled Mac integration suite passed. The Mac suite used its normal temporary home and synthetic data. Two earlier custom harness locations failed path assumptions during setup and were corrected before the successful run.

The independent probes used disposable inputs and temporary libraries. The Mac probes exercised application state directly. Windows and Linux findings here come from code review and [prior Beta 2 checks](releases/beta2-desktop-checks.md), with no fresh installed-client or hardware runs on those platforms. No real sky was reprocessed, no model was trained and no benchmark establishes production incidence. Retain the existing release until the priority gates and installed-candidate checks have evidence.

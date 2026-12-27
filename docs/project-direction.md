# Darkroom project direction

**Baseline** · [Desktop Beta 3](releases/desktop-beta.3.md) with Mac Build 27, Windows Build 21 and Linux Build 20, December 2026. This is the product plan, separate from the [release history](history.md). Keep this file current when priorities change. Mark a milestone complete only after the workflow works end to end. The alpha numbers below describe order, not delivery dates.

## The promise

A smart telescope owner drops in last night’s observations, gets a photograph worth sharing, learns what they captured and adds another night next month without losing their favourite edit. An experienced photographer can inspect, reproduce and refine each decision. An agent can do the same work without operating a window.

Prioritise the common deep-sky colour workflow. Aim for the ease of Photos, the library and reversible editing of Lightroom, the processing depth of PixInsight where it matters, and the sense of discovery of Stellarium. Keep desktop clients native. Keep the Rust engine usable from the CLI on macOS, Windows and Linux and leave room for other native applications.

## Desktop processing defaults

All three apps use the verified GraXpert 3.0.2 denoiser for Beta 3. Keep strength controls and existing project settings. Setup downloads missing model files, and processing runs locally. Leave StarNet optional.

Keep experimental denoisers out of the beta. Reconsider a second choice after testing on independent observations, including stars on bright nebulosity, diffuse detail and dim backgrounds. Compare finished photographs blind and check time, memory and project replay on supported Macs before changing the default.

## Platform commitments

Beta 3 protects saved edits, verifies stage outputs and keeps interrupted projects recoverable. Follow the [shared editor contract and release checks](desktop-editor.md). Treat a feature as shared only after exercising it through the native clients. Keep a list of platform differences with the release checks. Test the [Linux app](../linux/) on more hardware, especially a native NVIDIA desktop with Vulkan and CUDA. iOS and Android are longer-term possibilities.

- Keep image maths, measurement, recipes, validation, version semantics and job decisions in portable Rust. Make operations callable in process with typed inputs and results. The CLI, JSON, MCP and shared desktop workspace helper are adapters. A phone must be able to use core operations without subprocesses, a terminal, a listening server or a writable desktop project tree.
- Keep file pickers, sandbox permissions, lifecycle, accessibility, colour-managed display and OS integrations native. Pass authorised data or scoped handles across the boundary. Use versioned, path-independent formats. Avoid baking Swift types, absolute paths or platform-specific model caches into recipes.
- Keep accelerators replaceable. Prefer measured fast paths such as Metal and Core ML on Apple hardware, DirectX or Vulkan and suitable inference providers on Windows, and Vulkan or CPU on Linux. Probe capabilities, retain CPU fallbacks and report the backend actually used. Audit dependencies and model support before mobile work, including a build without desktop-only dependencies.
- Benchmark end-to-end latency, copies, peak CPU and GPU memory, throughput, power and sustained thermal behaviour on representative hardware. Bound caches, allow cancellation and scale previews to the device. Check parity on identical inputs before promoting a fast path. Document numerical tolerances when byte identity is impossible.
- Before starting a second client, exercise the same edit and version round trip from two adapters. Introduce a narrow binding layer when needed, with explicit ownership and cancellation across the boundary. Avoid a second implementation of the pipeline.

## Where we are

[Windows Beta 3](../windows/README.md) uses the shared Rust engine from import through export. Keep Mac polish first. Repeat clean x64 installation, online setup and recovery checks before promoting the beta to stable.

The [Mac beta](../macos/README.md) already offers setup, import, frame review, smart stacking, progress and recovery, a project library, looks, interactive comparison, cropping, recommendations, versions, multi-night revisions, sky identification, automatic selective edits and masked RGB curves. The [Rust pipeline](pipeline.md) also includes calibration, GPU and CPU stacking, drizzle, mosaics, coverage and rejection diagnostics, plate solving, Gaia colour calibration, denoising and optional deconvolution. Engine support does not imply every feature is exposed in the app.

Current limits include a beginner import path aimed at original S30, S30 Pro and S50 lights, different desktop history formats, a separate Mac Finish settings interface and full-resolution TIFF transfer for previews. Automatic masks can confuse compact cores, halos and faint nebulosity. We have no controlled evidence of parity with competing tools.

## What to learn from other tools

| Reference | What to bring into Darkroom |
| --- | --- |
| [Seestar](https://www.seestar.com/blogs/tutorial/deep-sky-stack) | Immediate first result and an obvious benefit for transferring data to a computer |
| [Siril](https://siril.org/tutorials/seestar/) | Transparent processing, scripting and entry at different stages |
| [PixInsight workflows](https://adamblockstudios.com/learning-path/pixinsight-core/) and [RC Astro](https://www.rc-astro.com/stand-alone-rc-astro-tools/) | Inspectable decisions, faithful detail restoration, masks and repeatable processes. Evaluate separately licensed tools separately |
| [Astro Pixel Processor](https://www.astropixelprocessor.com/) | Integration across nights, local normalization and mosaic seams |
| [Seti Astro Suite Pro](https://www.setiastro.com/seti-astro-suite-pro) | Guided setup, calibration matching and reusable histories |
| [GraXpert](https://graxpert.com/) | Effective background and noise correction with minimal setup |

## Release sequence

### Alpha 9 · Shared engine and agent access

The [working preview](agent-workflow.md) covers opt-in project discovery, automatic updates, six regional controls, matched inspection sheets, background comparisons and a proposal inbox in Versions. Standalone snapshots still work. Raw processing jobs, richer provenance, cross-client history and durable job recovery remain open.

**Acceptance task** — Find an authorised M31 project, inspect the current edit and masks, try three dust-lane treatments, compare identical areas, explain the choice and save a candidate the photographer can open in the native Versions menu. No screenshots, UI scripting or writes to the source photographs.

- Share Rust operations between the app, structured CLI and a local [MCP](https://modelcontextprotocol.io/specification/2025-11-25/server/tools) server over standard input and output. Keep the existing CLI and [editing skill](../skill/SKILL.md). Publish tool schemas, defaults, units, bounds, version information, structured errors and examples. No separate runtime or network listener.
- Start with a selected project, metrics, direct image previews, masks, matched crops and disposable experiments. Allow file-based CLI use and inline image results for compatible clients. Return measurements with the image. Limit response size.
- Add project discovery, settings, version proposals and human review. Preserve Alpha 7 and 8 histories. Share a version model with parent revision, source identity, settings, engine version, author, time, explanation, thumbnail and measurements. Reject stale writes. Keep drafts separate from current edits. Support compare, accept and discard.
- Expand to frame inspection, import, adding a night, processing, job progress, cancellation, recovery, reusable recipes and explicit export. Document which operations require consent. Consider App Intents and Shortcuts after the shared API stabilises.
- Keep decoded buffers, masks, inference sessions and GPU resources only when reusable. Key caches by inputs and relevant settings. Bound memory on 8, 16 and 32 GB machines. Separate thumbnail, draft, native inspection, full validation and export. Avoid recomputing unaffected stages.
- Validate M31 variants, M42 highlight protection, M81 detail, M110 background and byte-identical native handoff. Measure time, peak memory, calls, bytes transferred and stages reused. Test concurrent editing, stale revisions, malformed requests, interruption and recovery.

### Alpha 10 · Open existing photographs and process approved sources

The [Mac import guide](../macos/README.md#import-a-photograph) and [agent workflow](agent-workflow.md) share one Rust import path. Source access is a separate launch grant for one new project. It covers frame review, processing, same-session cancellation and recovery, selective experiments and new exports. Adding a night through MCP, reconnecting to interrupted jobs and reusable recipes remain follow-ups.

**Scope and follow-up**

Accept original observations, supported linear stacked FITS from Seestar or other tools, linear and stretched TIFFs, JPEG/PNG and existing projects. Detect colour layout, linearity, orientation and metadata, ask when ambiguous and show the chosen entry stage. Never silently double-stretch, recalibrate or restack an integrated image. Validate S50 compatibility on real data before advertising it. Provide clear guidance for unsupported mono, Bayer or missing calibration data. Begin controlled comparisons with Siril and Seti Astro Suite Pro.

### Alpha 11 · Guided finishing and visual experiments

[Guided finishing](../macos/README.md#guided-finishing) compares the current edit with one reversible treatment at a time. Shared Rust measurements drive regional suggestions and fixed inspection locations for the app and agents. The Mac app also offers global adjustments, synchronized views, a matched inspection sheet, a clipping warning and one-step undo. It leaves the edit alone when there is no clear suggestion.

**Follow-up** — Evaluate automatic gradient, framing and oversharpening advice. The current detail tile uses local contrast. Recognising dust lanes or faint structure specifically needs more evidence. Assess core colour alongside clipping on bright nebulae.

### Alpha 12 · Detail and restoration

The [Detail control](../macos/README.md#detail-and-restoration) adds opt-in multiscale local contrast and fine luminance smoothing to the shared Rust editor. The Mac app and agents can compare independent treatments before accepting an edit. Existing processing defaults stay unchanged.

**Follow-up** — Evaluate PSF-aware restoration on linear data separately. Investigate star-mask boundaries, residual colour noise and gradient modelling on more fields. Check star profiles and faint structure at native scale before increasing default strength.

### Alpha 13 · Explore the sky

[Explore the sky](../macos/README.md#explore-the-sky) uses verified plate solutions for interactive catalogue labels, bright stars, constellation figures and boundaries, field of view and annotated JPEGs. The CLI and source-based agents share the Rust projection code.

**Follow-up** — Test more wide fields and mosaics, carry geometry through finish-stage crops, add optional coordinate grids and build a personal atlas with integration totals across nights. Investigate weak colour-stage solutions separately before changing calibration defaults.

### Alpha 14 · Advanced controls

[Curves and levels](../macos/README.md#curves-and-levels) adds an interactive sampled histogram, RGB and individual channel curves, black and white points and one feathered ellipse. The same Rust edits work in agent experiments. Basic controls and processing defaults stay unchanged.

**Validation.** Re-rendered finished M31 and M42 projects from multi-night light samples and M81 and M110 projects from linear stacks. All four neutral TIFFs matched byte for byte. Inside and outside adjustments preserved protected pixels. The agent and Mac helper agreed on measured results. A deliberately lowered white point of 99.51% clipped 45 additional channel samples on M81 and 37 on M110. Keep the default at 100%. The Sonoma VM exercised M31 through reopen, comparison, undo, redo and TIFF export. Local Mac tests covered mouse drags on a synthetic image.

### Beta 1 · Reliability and editing

Keep new editing surfaces, the personal atlas and additional stacking options on hold while we test a beginner's first session.

- [History protection](../macos/README.md#edit-history-and-recovery) now covers damaged files, missing primary histories, incompatible settings, stale saves and supported same-volume renames. Test cross-volume moves and explicit recovery from a user backup next.
- [Preview reuse](performance.md#beta-1-editing-previews) eliminates the intermediate TIFF and unused JPEG. The app and agents use the shared Rust experiment renderer. Measure drag-to-display latency and peak memory on smaller Macs before adding more caching.
- The Rust edit contract supplies the 27 local control names, defaults, limits and integer constraints to the native app and bounds to MCP. The [workflow](../.github/workflows/tests.yml) now includes native integration checks. Finish controls, undo and version persistence still need a portable representation before a second client.

**Next, check the automatic result on independent nights.** Beta 1 build 16 improved M81’s weak Gaia solution and uneven background. Check for lost faint colour around galaxies, sparse-field failures and excess smoothing on longer integrations. Compare the automatic export with a carefully edited one at the same scale. A beginner should get a usable result without discovering curves or diagnosing a plate solution.

**Interface review.** [Build 18 findings and test checklist](beta-ui-review.md) cover first launch, opening folders, review, editing and export. Keep the native layout checks in CI and verify accessibility on hardware.

**Exit test.** Observe new users importing one night, returning with another, recovering a cancelled job, comparing versions and exporting privately without guidance. Record where they stop, time to first image, mistakes and recovery. Prioritise repeated problems. Revisit advanced stretch, gradient tools, stage history, diagnostics, drizzle and reusable recipes only with a demonstrated user need.

### Beta and 1.0

Beta 1 focuses on beginner usability, crash recovery, migration, accessible keyboard and small-screen workflows, public beta testing and external feedback. Build 24 is ad hoc signed. Beta 2 expands hardware, storage, operating system and compatibility testing. Plan for Developer ID signing, notarization and a downloaded install on another Mac before the stable release. Ship 1.0 when a new user can import, finish, resume, add observations and export reliably.

## Evidence and safeguards

- Use M31 for dust lanes, M42 for the Trapezium, M81 for small spiral structure, M110 for faint signal and M13 for crowded stars. Add emission nebula, light-polluted, short-integration and multi-night mosaic cases. Keep real data outside Git. Follow [repository rules](../AGENTS.md), including the StarNet restrictions.
- Compare Seestar, automatic and manually refined Darkroom, Siril and Seti Astro. Add PixInsight and APP with appropriate licences. Record exact inputs, versions, hardware, operator time, decisions, time to first image, total runtime, peak RAM and temporary storage. Separate default workflows from expert tuning.
- Inspect matched native crops blind. Report background level, gradient and noise, chromatic scatter, clipping, stellar width, eccentricity and colour, local contrast, halos, faint structure, registration, coverage and rejection. State measurement limits. Avoid a universal quality score.
- Keep originals and masters read-only. Scope agent access explicitly. No arbitrary shell, automatic publishing, implicit licence acceptance or destructive export. Keep paths, site and device metadata private. Rebuild previews from pixels. A remote agent may receive returned images, so support measurements-only use. Require explicit permission for external sharing.
- Defer general PixelMath, a new scripting language, mono/LRGB, planetary workflows, mount and observatory control, generative detail synthesis and training foundation models. Reopen stacking performance work for measured user impact or regressions.

# Notes for AI agents

This file is for coding agents that read `AGENTS.md`. People should start with the [README](README.md), [tutorials](tutorials/) or [documentation index](docs/).

## Choose the right interface

- Use the [agent workflow](docs/agent-workflow.md) for MCP grants, snapshots and shared Mac projects. Check permissions and revisions before proposing edits. For CLI automation, see [agent setup](docs/agents.md). The stable CLI predates MCP.
- The desktop apps use the Rust workspace helper under `examples/workspace`. Keep image maths, scan decisions, checkpoint validation and stage reuse in Rust. The Windows helper is private to the app. Use a separate CLI build for shell commands.
- Desktop Beta 3 supports standalone import, editing, versions and additional nights on all three platforms. See the [shared desktop editor](docs/desktop-editor.md). Define looks, control bounds, rendering and draft history in Rust under `src/editor/`. Preserve Mac history and agent grants. Never assume project libraries across platforms are interchangeable.
- Put shared beginner instructions in the README, illustrated walkthroughs in `tutorials/`, requirements and setup in [installation](docs/install.md), and current platform details in the corresponding app guide. Preserve dated benchmarks and release records. Stage new documentation and run `python3 docs/check_links.py` to check local links, images and heading anchors.

## Processing images

To stack, process, tune or debug an image with darkroom, follow [skill/SKILL.md](skill/SKILL.md). The skill is for any agent that can run shell commands. It covers these topics:

- what to check after each stage
- how to compare variants before you choose a setting
- the known failures

If your agent loads skills from a folder, link `skill/` into that folder. Use `bash setup.sh --skill-dir <your agent's skills folder>`.

[skills/](skills/README.md) holds general astrophotography editing skills. They cover these topics:

- how to tune and measure an image
- a lookup from a symptom (such as haze around a galaxy) to its cause and fix
- background and noise
- stretch and contrast

They apply to any editing tool. Where darkroom has a setting for a fix, they name it.

## Working on the code

- The SwiftUI app lives in `macos/`. Run `bash macos/test.sh` on Mac. See [Mac build instructions](macos/README.md#build-from-source) and the [release checklist](docs/releases/README.md). Desktop tags use `macos-*`, `windows-*` and `linux-*` for individual builds and `desktop-beta.*` for the combined release. The CLI release workflow owns `v*`.
- The [Linux client](linux/) uses GTK 4 and libadwaita. Build and test its separate crate and the Rust workspace helper together. Check import, cancellation, project recovery and both exports on a Linux desktop. Protect the private XDG library index. Build the Ubuntu package with `bash linux/package-deb.sh`. Review the compiled dependency list and licences before changing `linux/notices.sha256`. Follow the [candidate checklist](docs/releases/README.md#linux-candidate-checklist). Keep CPU validation separate from Vulkan and CUDA claims.
- The native Windows client lives in `windows/` and uses WinUI 3 and .NET 8. Follow [the build guide](windows/README.md#build-the-installer) and [Windows release checklist](docs/releases/README.md#windows-release-checklist). Test changes to the installed workflow on a Windows desktop. Use `windows/test-recovery.ps1` with a separate test project when changing recovery. Distinguish clean-machine installation checks from hardware GPU benchmarks.
- Keep Windows recovery records in `%LOCALAPPDATA%\darkroom\library` intact. Never delete the whole cache parent to fix a model download. Never commit credentials, raw test frames, QA disks or app library records.
- **Rust engine**: darkroom uses a single Rust crate (`Cargo.toml`, MSRV 1.86) with zero Python, Siril, or GraXpert CLI dependencies.
- Build and test with `cargo test` and `cargo build --release`. The Rust unit tests use synthetic arrays and need no external image data, ONNX models or network access.
- GitHub runs `cargo test --locked`, `cargo test --locked --example workspace` and `cargo build --release --locked` on every pull request and push to `main` or `beta-*` across `ubuntu-latest`, `macos-latest`, and `windows-latest` ([workflow](.github/workflows/tests.yml)). Run `cargo build --locked --example workspace` and `python3 tests/desktop_smoke.py target/debug/examples/workspace` (append `.exe` on Windows) to exercise the helper protocol on disposable inputs. The desktop checks compile WinUI and run the Linux and Mac suites. They do not exercise the Windows installer.
- `darkroom doctor` shows whether the `wgpu` GPU, `ort` ONNX execution providers, ONNX models, SPCC database, Gaia XP cache, and optional StarNet are usable on this machine. The full pipeline needs real subs, the models and one to three minutes on a fast machine (see `docs/benchmarks.md`). Do not run it to check a code change, unless the change is to a stage.
- Layout:
  - `src/`:
    - `editor/` provides the shared desktop edit contract. Keep the private workspace adapter thin. Test the same edits through both helper paths.
    - `cli.rs` and `pipeline.rs` parse arguments, resolve stages, manage skip records, and orchestrate the pipeline.
    - `config.rs` resolves settings and embeds `presets/cameras/*.toml` and `presets/looks/*.toml` via `include_str!`.
    - `fits.rs` and `image_io.rs` handle FITS, 16-bit TIFF, JPEG, Gaussian blur, morphology, and connected components.
    - `calib.rs`, `darks.rs`, `stars.rs`, `register.rs`, `gpu.rs`, `stack.rs`, and `mosaic.rs` handle calibration, master dark/bias/flat stacking, star detection, registration, `wgpu` GPU + CPU stacking, and mosaic plate-solving/cropping.
    - `models.rs` and `onnx.rs` handle SHA-256-verified ONNX model + SPCC DB downloads and `ort` inference for `bge`, `denoise`, and `deconv`.
    - `gaia_xp.rs` and `color.rs` handle the local HEALPix Gaia XP spectra cache, TAN-WCS local plate solving, and SPCC.
    - `stretch.rs`, `starnet.rs`, `star_reduce.rs`, and `finish.rs` handle `asinh`/`ghs` stretching, external StarNet invocation, star reduction, and final grading/cropping.
    - `plan.rs`, `archive.rs`, `get_starnet.rs`, `doctor.rs`, and `paths.rs` handle auxiliary commands and cross-platform cache paths.
  - `shaders/stack.wgsl` holds the cross-platform WGSL compute shader (Metal / DX12 / Vulkan) for 2-pass RCD debayering, clamped Catmull-Rom bicubic warping, and Winsorized sigma stacking.
  - `presets/` holds the camera and look presets (embedded into the binary at compile time).
  - `docs/` holds the user documentation.
  - `plans/` holds Seestar plan files for nights already shot. A unit test loads each one.
- Settings have five sources. In order of priority, highest first, they are: flag, `darkroom.toml`, look preset, camera preset, built-in default. A new setting needs three things:
  - an entry in `config::schema()`
  - a flag in `cli.rs`
  - a line in [docs/configuration.md](docs/configuration.md)

  The built-in defaults must stay equal to the shipped presets. A test checks this.
- The skip logic records the settings of each stage in `<work>/logs/<stage>.params.json`. Record a new setting only when it differs from its default so existing work directories stay up to date.
- Each stage has an algorithm version in `pipeline::algorithm_version`. Changes that alter the output of a stage for the same inputs and settings must bump the algorithm version of that stage.
- CoreML runs only models with fixed input shapes. When a model has a symbolic dimension (such as a batch size), give it a dimension override in `build_session`. If you do not, ONNX Runtime runs the whole model on the CPU and the log still says CoreML. After you change an ONNX session, compare the time for each tile in the stage log with the time before the change.
- To find slow steps in `stack`, set `DARKROOM_PROFILE=1`. The log then shows the time of each step of pass 1 and of the GPU loop, summed over all threads. `DARKROOM_PASS1=whole` runs pass 1 over whole frames, which gives the same numbers as the default block-wise pass. [docs/performance.md](docs/performance.md) describes the speed work so far and what did not help. Add to it when you change the speed of a stage.
- Changes to the image maths should keep the M31 and M42 results consistent, unless the change is a deliberate fix. For a fix, state how much it moves the output in the commit and in [docs/history.md](docs/history.md).

## Privacy

FITS and TIFF headers from these cameras contain the latitude and longitude of the observing site and the device ID of the telescope. Logs and `darkroom.toml` contain local paths.

- Never commit FITS, TIFF, logs or work-directory configs. `.gitignore` blocks them.
- Images for the docs must be JPG or PNG rebuilt from pixel data. They must have no EXIF, XMP or ICC metadata.
- The diagrams in `docs/images/diagrams/` are drawn from the Mermaid sources in `docs/diagrams/`. The GitHub mobile app does not draw Mermaid, so the docs embed PNGs. After you change a source, render it with `mmdc` (`@mermaid-js/mermaid-cli`, `-b white -s 2 -w 900`) and rebuild the PNG from pixels.
- When you replace a doc image, give the new file a new name (the date of the change, for example `m31_final_2026-12-10.jpg`) and update every link to it. GitHub and its apps cache images by path, so a file with the old name can show the old image for a long time.
- The README images are built from the gallery's final images. When a gallery image changes, rebuild the README images from it in the same change.
- Do not put home-directory paths, usernames or coordinates in any committed file.

[Sharing results](docs/usage.md#sharing-results) gives the privacy rules for people who share images.

## Seestar plans

`darkroom plan qr` uploads a plan to ZWO's server. The shared plan is public to anyone with its link, and nobody can delete it.

- Never pass `--yes` to `darkroom plan qr` unless the user approved this upload in this conversation.
- Run `plan qr` once per plan. Each run makes a new share.
- `darkroom plan check` needs the site. Take it from the user or `DARKROOM_SITE`. Never write the site into a plan file, a doc or a commit.

## StarNet

StarNet's licence allows darkroom to run the StarNet command line. The licence allows this only after the user downloads StarNet from the official site and accepts its terms. Therefore, obey these rules:

- Never put StarNet, its weights or its output images in any of these:
  - the repository
  - the Docker image
  - a test fixture
  - a reference result

  Its licence forbids the use of its output to test or validate other software.
- Never accept its licence on the user's behalf. For example, never pass `--accept-license` to `darkroom get-starnet`. Show the terms to the user. Let the user accept them.
- Never pass `--allow-unpinned` to `darkroom get-starnet` on the user's behalf. This option skips the check that the download is the file that StarNet's authors released.
- The old StarNet v2.0.2 for macOS is unsigned. Whether to clear its quarantine flag is the user's decision. Explain the decision to the user. Never run `xattr` on it yourself.

[StarNet](docs/install.md#starnet) describes how `get-starnet` installs StarNet2 and what the licence allows.

## macOS security checks

`darkroom get-starnet` marks its download as quarantined, as a browser does, so that Gatekeeper judges it. Keep this behaviour:

- Never remove a quarantine flag.
- Never change Gatekeeper settings.
- Never run a quarantined binary that is not notarized. Such a run shows a system dialog.

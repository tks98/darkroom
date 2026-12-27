# Installing Darkroom

[Desktop Beta 2 downloads and checksums](https://github.com/tks98/darkroom/releases/tag/desktop-beta.2) · [Before upgrading from Beta 1](releases/desktop-beta.2.md#before-upgrading)

## Darkroom for Mac

**[Download Beta 2 (Build 25)](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.25-macOS-arm64-adhoc.dmg)** · [SHA-256 file](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.25-macOS-arm64-adhoc.dmg.sha256) · [Release notes and source](https://github.com/tks98/darkroom/releases/tag/desktop-beta.2)

You need an Apple silicon Mac with macOS Sonoma 14 or later. This public beta is ad hoc signed. It has no Apple Developer ID signature or notarization. The stable v2.0.0 download contains the command-line tool. You can also [build from source](../macos/README.md#build-from-source).

1. Back up your projects and [edit history](../macos/README.md#edit-history-and-recovery-in-beta-1). Download the DMG and its SHA-256 file from the same GitHub release.
2. In Terminal, run this command in the folder containing both files. Stop if verification fails.

   ```sh
   shasum -a 256 -c Darkroom-0.1.0-beta.2-build.25-macOS-arm64-adhoc.dmg.sha256
   ```

3. Open the DMG, drag **Darkroom Beta** to **Applications**, eject the disk image and open the installed app.
4. If macOS cannot verify the developer or check the app for malicious software, dismiss the alert. Only if you trust the download, go to **System Settings → Privacy & Security**. Under Security, find **Darkroom Beta** and choose **Open Anyway** if offered. Confirm the prompt for this app only. See [Apple’s instructions](https://support.apple.com/en-us/102445).

Leave Gatekeeper enabled. Stop if macOS reports malware or damage, if the source is uncertain or if the exception is unavailable. A checksum verifies file integrity. It does not establish publisher identity.

![First launch showing Metal support and the background correction, noise reduction and camera profile downloads](images/mac/setup_b22_2026-12-19.png)

Choose **Download files**. Allow about 700 MB plus separate room for projects. Choose **Continue** when all three files are ready. StarNet is optional. Keep an internet connection for the first colour calibration of a new field. See [setup and retry instructions](../macos/README.md#first-launch) or [choose your first folder](../macos/README.md#choose-what-to-open).

## Darkroom for Windows

[Download Beta 2 (Build 20) for Windows 11 x64](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.20-win-x64.msi) · [Checksums and notes](https://github.com/tks98/darkroom/releases/tag/desktop-beta.2)

The Windows app uses DirectML or the CPU. You don’t need the CUDA toolkit or a separate .NET installation.

1. Install or update the [Microsoft Visual C++ v14 Redistributable for x64](https://aka.ms/vc14/vc_redist.x64.exe) if needed. The MSI requires version 14.44 or newer. If setup stops with a Visual C++ message, close setup, install the runtime with administrator approval and reopen the MSI.
2. Download the MSI and its `.sha256` file from the release. The MSI is unsigned. If Edge says it **isn’t commonly downloaded**, check the source and file name. If you trust this release, the download’s **…** menu offers **Keep → Show more → Keep anyway**. Leave protections enabled. Stop if Windows reports malware or your organization blocks the download.
3. Before opening the installer, run `Get-FileHash .\Darkroom-0.1.20-win-x64.msi -Algorithm SHA256` in PowerShell in the download folder. Compare the entire hash with the release. Stop if they differ. A match checks file integrity only. Windows may still warn about an unknown publisher.
4. Open the MSI, review the component terms and install for your account. Launch **Darkroom Beta** from Start and choose **Download missing files**. Allow about 700 MB and keep internet access for first-time Gaia calibration.

Use a local folder of original lights and back up your projects. [Walkthrough and recovery](../windows/README.md)

## Darkroom for Linux

**[Download Beta 2 (Build 19)](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.19-linux-amd64.deb)** · [SHA-256 file](https://github.com/tks98/darkroom/releases/download/desktop-beta.2/Darkroom-0.1.0-beta.2-build.19-linux-amd64.deb.sha256) · [Linux walkthrough](../tutorials/linux.md)

Use Ubuntu 24.04 amd64 with a desktop session. Download the unsigned Debian package and checksum from the same release. In the download directory, verify the package and install only if the check succeeds.

```sh
sha256sum -c Darkroom-0.1.0-beta.2-build.19-linux-amd64.deb.sha256 &&
  sudo apt install ./Darkroom-0.1.0-beta.2-build.19-linux-amd64.deb
```

Open **Darkroom Beta** from Applications. Allow about 750 MB for processing files plus room for the catalogue and projects. The package uses Vulkan stacking where available and CPU inference. The [Linux guide](../linux/) covers recovery, uninstall and the optional CUDA build.

## Command line

The CLI is a native Rust program. You can download a release or build it from source with Rust. It uses the GPU through `wgpu` (Metal, DirectX 12 or Vulkan) to stack, and ONNX Runtime (CoreML, DirectML or CUDA) for the AI models, with a CPU fallback for both. You do not need Python, Siril or GraXpert. On Linux or Windows you can also use the [Docker image](docker.md), which has no GPU access.

| System | Stacking | AI models | Status |
|---|---|---|---|
| macOS, Apple Silicon | Metal | CoreML | full pipeline run on M31, M42 and M81 |
| Windows 11, NVIDIA | Vulkan | CUDA with `--features cuda`, otherwise DirectML | through export on M31, M42 and M81 with StarNet off |
| Linux | Vulkan | CUDA with `--features cuda`, otherwise CPU | [Ubuntu 24.04 CPU through finish](releases/linux-engine-validation.md), StarNet off. Intel Vulkan stacking and [NVIDIA CUDA inference under WSL 2](releases/linux-engine-validation.md#cuda) tested |

See [Mac and Windows timings through export](releases/windows-gpu-benchmark.md) and the [earlier benchmarks](benchmarks.md).

## Download a release

The [stable CLI release](https://github.com/tks98/darkroom/releases/tag/v2.0.0) has a program for each system:

| File | System | GPU stacking | AI models |
|---|---|---|---|
| `darkroom-<version>-aarch64-apple-darwin.tar.gz` | macOS on Apple Silicon | Metal | CoreML |
| `darkroom-<version>-x86_64-pc-windows-msvc.zip` | Windows x64 | DirectX 12 or Vulkan | DirectML |
| `darkroom-<version>-x86_64-unknown-linux-gnu.tar.gz` | Linux x64 with glibc 2.35 or newer (Ubuntu 22.04 and later) | Vulkan | CPU |

For CUDA, or for another system, build from source (below).

1. Check the download against `SHA256SUMS.txt` on the same page: `shasum -a 256 <file>` on macOS, `sha256sum <file>` on Linux, `certutil -hashfile <file> SHA256` on Windows.
2. Unpack it. On Windows, keep the DLLs in the same folder as `darkroom.exe`: they are the DirectML library that the AI models use.
3. macOS may block the downloaded CLI. You can build it from source below.
4. Run `darkroom fetch-models`, then `darkroom doctor`.

Put the folder on your `PATH`, or run the program from it as `./darkroom`.

## Install from source

You need [rustup](https://rustup.rs). The repository pins Rust 1.86 in `rust-toolchain.toml`, and rustup installs it on the first build. Newer cargo releases lay out `target/` differently, and the ONNX Runtime crate darkroom uses then fails to build on Windows.

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
cargo build --release          # the program is target/release/darkroom
./target/release/darkroom fetch-models   # AI models and the SPCC database
./target/release/darkroom doctor
```

The other docs write `darkroom` for the program. Run it as `./target/release/darkroom` until it is on your `PATH`. On macOS and Linux, `cargo install --path .` installs it onto your `PATH`. On Windows, run it from `target\release`: the ONNX Runtime libraries the build copies there must sit next to `darkroom.exe`.

### Windows

1. Install the C++ build tools and rustup. With winget:

   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
   winget install Rustlang.Rustup
   ```

2. Build with `cargo build --release` in a new terminal. This build uses DirectML for the AI models, which works on any DirectX 12 GPU.

### CUDA on an NVIDIA GPU (Windows or Linux)

`cargo build --release --features cuda` makes ONNX Runtime try CUDA first, then DirectML on Windows, then the CPU. The CUDA build needs, at run time:

- CUDA 12 (12.9 was tested). On Windows: `winget install Nvidia.CUDA --version 12.9`. CUDA 13 does not work with the ONNX Runtime version darkroom uses.
- cuDNN 9 for CUDA 12. NVIDIA publishes it as a zip at [developer.download.nvidia.com/compute/cudnn/redist](https://developer.download.nvidia.com/compute/cudnn/redist/cudnn/) (on Windows, `cudnn-windows-x86_64-9.*_cuda12-archive.zip`). Check it against the SHA-256 in the `redistrib_9.*.json` beside it.
- Both `bin` folders on `PATH` before you run darkroom. On Windows:

  ```powershell
  $env:PATH = "C:\Program Files\NVIDIA GPU Computing Toolkit\CUDA\v12.9\bin;C:\path\to\cudnn\bin\x64;$env:PATH"
  ```

Current source builds use `darkroom doctor` to check provider registration. A CUDA build warns if registration falls back to DirectML or CPU. See [troubleshooting](troubleshooting.md#cuda-is-not-used). Model-specific fallback is still possible. Read the stage log, for example `denoise backend: CUDA`, to see the selected session provider.


On Linux, keep `libonnxruntime_providers_shared.so` and `libonnxruntime_providers_cuda.so` beside the executables. Cargo may symlink them to its cache, so copy with `cp -L` when moving the build. With the CUDA 12 and cuDNN 9 libraries on the runtime search path, check for missing dependencies and confirm registration from the binary directory.

```sh
ldd ./libonnxruntime_providers_cuda.so
./darkroom doctor
```

Under [WSL 2](https://docs.nvidia.com/cuda/wsl-user-guide/index.html), use the host NVIDIA driver. Leave Linux display drivers out of the guest. GPU inference and Vulkan stacking are separate capabilities. The Ubuntu desktop package currently includes the CPU inference build.

### setup.sh (macOS and Linux)

`bash setup.sh` does these steps in one go:

1. It builds the release program with `cargo build --release`.
2. It links the agent skill into `~/.claude/skills/darkroom`. Use `--skill-dir DIR` for another agent, or `--no-skill` to skip this step. See [using darkroom with an AI agent](agents.md).
3. It downloads the models and the SPCC database (`darkroom fetch-models`). `--no-tools` skips this step, and `--offline` builds without downloads.
4. It runs `darkroom doctor`. `--starnet-dir DIR` passes a StarNet folder to it.

You can run `setup.sh` again at any time. It only repeats the work that is missing. If the skill link already points to another darkroom checkout, `setup.sh` tells you and does not change the link. `--replace-skill` points the link at this checkout. `darkroom setup` does not exist any more.

## Models and databases: `darkroom fetch-models`

```sh
darkroom fetch-models            # background, denoise, and the SPCC database
darkroom fetch-models --deconv   # also the deconvolution model
```

This downloads GraXpert's ONNX models and Siril's SPCC database of sensor and filter curves directly. It checks the size and SHA-256 of each file. `--bge` is accepted and does nothing, because the background model is always included. The models are GraXpert's, under CC BY-NC-SA 4.0. darkroom does not include them.

If you already use GraXpert or Siril, darkroom also finds the models and the SPCC database in their usual folders. The SPCC database that darkroom downloads is pinned to one commit of Siril's repository (304efb2). darkroom checks a digest of its contents and installs nothing if the download differs. A copy that Siril installed is used as Siril keeps it and is not checked against the pin.

## The star catalogue

`color` needs the Gaia DR3 star spectra for the field. darkroom fetches the part of the sky it needs the first time and keeps it. See [working offline](usage.md#working-offline) for `darkroom catalog`.

## StarNet

```sh
darkroom get-starnet
```

This command does these steps:

1. It finds the current StarNet2 command-line build for your platform on the official StarNet site.
2. It downloads the build.
3. It prints the full licence and asks you to type `accept`.
4. Only after you accept, it unpacks and installs StarNet2 in darkroom's cache. It writes an `accepted.json` that records the version, the download address, the zip's SHA-256 and when you accepted.

If you do not accept, it deletes the download and installs nothing. `--dry-run` shows what it would download. `--list` shows what is installed. `--zip FILE` installs a zip that you downloaded yourself from the StarNet site. `--force` installs again over an existing install.

darkroom checks the 2.6.2 builds for macOS (Apple Silicon and Intel) and Linux against a size and SHA-256 pinned in darkroom. If the site offers a newer build, darkroom has no pinned hash for it. `get-starnet` then does these steps:

1. It prints the name, size and SHA-256 of the file with a warning.
2. If the StarNet site shows a SHA-256 next to the link, it checks the file against that value.
3. It continues only if you type `yes` (or pass `--allow-unpinned`).

Without a terminal and without that flag, it stops and installs nothing. Accepting the licence is a separate step in both cases. `get-starnet` never accepts the licence for you, and no flag does.

StarNet2's licence lets you use it free of charge for astrophotography processing. The licence does not allow redistributing StarNet2 or using its output to train or test other software. Read the full licence when `get-starnet` shows it.

darkroom still runs the older StarNet v2.0.2 if you point `DARKROOM_STARNET_DIR` or `[starnet] dir` at its folder. See [StarNet v2.0.2 and Gatekeeper](troubleshooting.md#starnet-v202-is-blocked-by-gatekeeper).

### macOS security checks

macOS does not mark a file as downloaded when a program downloads it instead of a browser. macOS would then never check that file. `get-starnet` marks the package as downloaded, exactly as a browser does, and asks Gatekeeper about it. If Gatekeeper does not accept it, `get-starnet` tells you. Then neither `doctor` nor the `starnet` stage runs StarNet until you allow it yourself. darkroom never lifts that block for you. If darkroom cannot read the quarantine flag of a program at all, it does not run that program either, and it tells you why.

## Check the setup with `darkroom doctor`

```sh
darkroom doctor
```

`doctor` checks everything that a run depends on and prints a fix for each problem. It checks these items:

- the GPU that `wgpu` finds, for `stack`
- the ONNX Runtime execution providers (CoreML, DirectML, CUDA or CPU)
- the background, denoise and deconvolution models
- the SPCC database
- the Gaia XP star store, and how much of the sky it holds
- whether StarNet is there, and whether macOS Gatekeeper blocks it

A `WARN` is information. For example, a missing StarNet is a `WARN`, because `stars = "keep"` and `star-reduce` work without it. Only a `FAIL` needs a fix before you process anything. `doctor` reports and changes nothing.

Its flags are `--starnet-dir DIR`, to check a StarNet folder, and `--json`, which prints the results for scripts. `doctor` shows paths in your home folder as `~/...`, in the table and in the JSON. You can then paste a report without your user name in it.

## Where darkroom looks for things

These environment variables point darkroom to files and folders. Each has a default.

| Variable | Points to |
|---|---|
| `DARKROOM_CACHE` | darkroom's cache: models, the SPCC database, the Gaia XP store and StarNet. Default: `~/Library/Caches/darkroom` on a Mac, `$XDG_CACHE_HOME/darkroom` or `~/.cache/darkroom` on Linux, `%LOCALAPPDATA%\darkroom` on Windows |
| `DARKROOM_BGE_MODEL` | the GraXpert background model file, if it is not in the cache or in GraXpert's own folder |
| `DARKROOM_GRAXPERT_MODEL` | the GraXpert denoise model file, if it is not in the cache or in GraXpert's own folder |
| `DARKROOM_DECONV_MODEL` | GraXpert's object deconvolution model (1.0.1), for the optional `deconv` stage |
| `DARKROOM_SPCC_DB` | the Siril SPCC database folder |
| `DARKROOM_STARNET_DIR` | a StarNet folder to use instead of the one `get-starnet` installed. `[starnet] dir` and `--starnet-dir` take precedence over it |
| `DARKROOM_STACK_RAM_GB` | frame cache budget in decimal GB. The default is one quarter of physical memory, capped at 16 GB. Zero selects streaming |
| `DARKROOM_STACK_OVERFLOW` | what `stack` does with frames over that: `subs` reads the subs again while stacking, `tempfile` writes them to a temporary file next to the output. Default: `subs` |
| `DARKROOM_SITE` | `LAT,LON` of your site, for `darkroom plan check` |

The Windows app also keeps recovery records under `%LOCALAPPDATA%\darkroom\library`. Keep that directory when clearing downloaded assets. [Project recovery](../windows/README.md#continue-an-interrupted-session)

## Running the tests

[Working on the code](../AGENTS.md#working-on-the-code) in `AGENTS.md` describes how to run the tests. They use synthetic data and need no models, tools or network.

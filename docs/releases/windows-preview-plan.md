# Windows desktop test plan

The [first engine comparison](windows-gpu-benchmark.md) is complete on the development PC. The [native preview](../../windows/README.md) passed a clean Windows 11 x64 installation through export on a CPU-only VM. The NVIDIA desktop workflow and CUDA fallback were tested separately on a development PC. The [Build 9 test](../../windows/README.md#beta-1-verification) covered online setup on a CPU-only VM. A clean install with NVIDIA drivers and the wider reliability matrix remain open.

The packaged helper and native desktop app both completed M42. Use this procedure to test subsequent builds. Keep the [Beta 1 release record](windows-0.1.0-beta.1-build.9.md) separate from newer tests.

The [earlier PC benchmarks](../benchmarks.md#pc-cuda-directml-and-cpu) stopped at stretch. DirectML denoised M42 in 11.0 seconds and CUDA in 12.2 seconds. Repeat with current code before adding a CUDA installation requirement. Stacking uses wgpu independently of ONNX inference.

## 1. Establish the baseline

- Record commit, OS, driver, GPU, RAM, available VRAM, free SSD space and installed runtime versions. Check for active transfers or training. Use a verified SSD for scratch and inputs. Keep the spinning D drive out of timings. Leave downloads and existing projects intact.
- Build both packages from the same checkout in separate target directories. Run the locked tests for each configuration. Include the Rust workspace helper for the app integration check.

```powershell
cargo test --locked --target-dir target/dml
cargo build --locked --release --bin darkroom --example workspace --target-dir target/dml
cargo test --locked --features cuda --target-dir target/cuda
cargo build --locked --release --features cuda --bin darkroom --example workspace --target-dir target/cuda
```

- Stage each package outside the checkout. Record hashes and DLL inventory. Use the [tested CUDA 12 and cuDNN 9 setup](../install.md#cuda-on-an-nvidia-gpu-windows-or-linux) with a process-local PATH. Check provider availability in each actual package. Never assume a CUDA build includes working DirectML fallback.
- Run doctor, then profile a real inference session for each model. Check ONNX Runtime node assignments, GPU activity and tile times. A session can open after provider registration fails silently in the pinned ort version. Count fallback separately and exclude it from GPU timings. Repeat with the CUDA libraries absent from the test environment and verify a working fallback or actionable recovery.

## 2. Compare finished images

- Start with a small M42 session through finish and JPEG and TIFF export without StarNet. Check a CPU reference. Repeat on full M42 for core detail, M31 for long runs and gradients, and M81 for faint structure and colour noise. Keep the verified GraXpert models, input manifest, recipes and wgpu adapter fixed across GPU arms.
- Compare inference on identical saved stage inputs first. Then run the whole pipeline with a new work folder per trial. Separate setup and first launch from three alternating warm trials per backend. Reuse model files and catalogue data, never cached predictions or stage outputs. Include a separate optional deconvolution trial.
- Record median and range for total time, stage and tile timings, peak working set, dedicated and shared GPU memory, and failures. Check frame acceptance, dimensions, finite pixels, per-channel bias, pixel differences, clipped highlights and stellar profiles. Compare identical full-resolution crops blind. Investigate visible shifts or differences beyond repeat-run variation before accepting a backend.
- Proposed release rule — keep DirectML standard. Offer CUDA separately only for a reproducible benefit such as at least 10% lower median end-to-end time on two fields with no quality or reliability regression. Review redistribution terms before bundling any vendor runtimes.

## 3. Prove the native workflow

- Round-trip the same recipe, edit and saved version through the Rust workspace adapter and CLI before building a second UI. Check Windows paths, process cancellation, structured progress and recovery. Keep image maths and history in Rust.
- Exercise the C# WinUI 3 window with folder drop, setup, recommended processing, progress, preview and export. Compare exported pixels with the packaged engine. Close and reopen the project and confirm the saved edit survives.
- Test the installer as a standard user on a clean Windows installation with the NVIDIA driver and no development tools. A second account on the development PC alone cannot exclude system-wide DLLs. Record signing and SmartScreen prompts. Test display scaling, keyboard navigation, Unicode paths, disconnected drives, interrupted downloads, cancellation, low disk space, upgrade and uninstall. Preserve originals, projects and exports.
- Promote to stable only after a clean install through export succeeds, no silent fallback remains, and recovery tests pass. Keep raw files, local paths and logs private. Report the exact hardware tested and any untested configurations.

# Linux Beta 1, Build 15

Darkroom for Ubuntu turns one Seestar Light folder into a finished JPEG and 16-bit TIFF. The GTK 4 app runs the shared Rust engine locally. The [Desktop Beta 1 release](https://github.com/tks98/darkroom/releases/tag/desktop-beta.1) includes the Ubuntu 24.04 amd64 package alongside the Mac and Windows downloads.

## What to try

- [Install the package](../install.md#darkroom-for-linux). Open **Darkroom Beta** and download the processing files. Plan for about 750 MB plus space for your projects and local Gaia catalogue.
- Choose a Light folder with one target, exposure time and filter. The review shows monochrome samples, the recommended look and whether Darkroom found a matching master dark.
- Process the photograph. The percentage applies to the current operation. After the first checkpoint you can cancel and use **Project library → Resume**. Reconnect your drive at its original path first.
- Use **Show project folder** to find the result or export a copy under a new name. Share the JPEG and keep project files private.

## Scope

The package detects Vulkan hardware for stacking and uses CPU inference. CUDA is a separate developer build. The [engine tests](linux-engine-validation.md) describe the hardware and image comparisons. Individual model downloads and the first colour calibration can require internet access. Darkroom leaves the original exposures in place.

This build has no multi-group chooser, manual editing controls or StarNet setup. A changed input selection or modified checkpoint can require a fresh project. Existing photographs created before the library was introduced can be opened through **Open project**.

## Distribution

The package is unsigned. It contains the Rust helper, GTK executable, launcher, icon, application licence, Rust library notices and verified notices for the compiled dependencies including ONNX Runtime. Models, raw exposures, NVIDIA libraries and StarNet are excluded. The name `darkroom-preview` preserves upgrades from previous test packages.

## Tested build

[Build 15 validation and package checksum](linux-engine-validation.md#beta-1-build-15) · [Review exposures](../images/linux_orion_review_beta1_2026-12-21.png) · [Resume processing](../images/linux_orion_progress_beta1_2026-12-21.png) · [Finished image](../images/linux_orion_final_beta1_2026-12-21.png)

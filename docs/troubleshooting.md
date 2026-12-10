# Troubleshooting

Start with `darkroom doctor`. It checks most of the problems below and prints a fix. When a stage fails, read its log in `<work>/logs/` before you change anything.

## `doctor` says the GPU or ONNX Runtime is missing

`doctor` reports the GPU that `stack` found (Metal, DirectX 12 or Vulkan) and the ONNX Runtime execution providers (CoreML on macOS, DirectML on Windows, CUDA only in a `--features cuda` build). Without a usable GPU, `stack` falls back to the CPU by itself, and the AI stages fall back to the CPU too. They still work, but they are slower. `--cpu` on `stack`, `bge`, `denoise`, `deconv` and `run` forces the CPU. Use it to check whether a problem comes from the GPU.

## The models or the SPCC database are missing

`bge`, `denoise` and `deconv` need GraXpert's models, and `color` needs Siril's SPCC database. `darkroom fetch-models` downloads them (add `--deconv` for the deconvolution model). It checks the size and SHA-256 of each file. `doctor` shows which are present. If a model is somewhere else, point `DARKROOM_BGE_MODEL`, `DARKROOM_GRAXPERT_MODEL` (denoise), `DARKROOM_DECONV_MODEL` or `DARKROOM_SPCC_DB` at it.

## `color` cannot get the star catalogue

`color` plate-solves against darkroom's local copy of the Gaia DR3 XP star spectra. The first time it processes a part of the sky, it downloads what that field needs from Siril's public mirrors. It tries the next mirror when one fails. If every mirror fails, the stage stops and says so. Wait, then run the stage again. Do not skip colour calibration.

After darkroom has fetched a field once, colour calibration of that field needs no network. To fetch a field in advance, run `darkroom catalog fetch --ra DEG --dec DEG --radius DEG` while you are online. `darkroom catalog status` shows what is stored and `darkroom catalog clear` deletes it. `doctor` also reports how much of the sky the store covers.

darkroom checks every downloaded star lies in the sky area it was asked for. `coverage.json` records the size and an index digest of each file. If a file is later truncated, damaged or replaced, its area counts as missing and is downloaded again. If `color` says a local Gaia XP file is damaged, run `catalog fetch` for that field again. Stores written before these checks existed are downloaded again once.

If `color` says that its input has no RA/DEC position in the FITS header, it cannot plate-solve locally. The subs need to carry the pointing.

## The master dark does not match the subs

The Seestar's sensor is not cooled, so its temperature changes during the night. During the M31 session it fell from 21.4 °C to 8.6 °C (median 10.9 °C). The only master dark was taken at 21.5 °C, before the session started. That is 10.6 °C from the median of the subs. `init` and `stack` warn when the dark is more than 5 °C from the subs.

For that data the difference was small. With the earlier Python version, a stack without the dark was 2% noisier in the background and kept some isolated hot pixels. On M13, the dark (6.8 °C off) still gave about 4% less noise than no dark at all. When `init` or `stack` warns, also make a `dark = "none"` stack. Compare the noise and the hot pixels of the two stacks before you choose. Darks taken at the end of a session, when the sensor has cooled, would match better.

## StarNet v2.0.2 is blocked by Gatekeeper

This applies only to the old StarNet v2.0.2. StarNet2 2.6, which `darkroom get-starnet` installs, is signed and runs natively on Apple Silicon.

The v2.0.2 command-line version for macOS is an unsigned Intel binary that runs under Rosetta. macOS Gatekeeper blocks it until you choose to allow it. That decision is yours to make.

If you clear the quarantine flag on the StarNet folder, StarNet can run:

```sh
xattr -dr com.apple.quarantine path/to/StarNetv2CLI_MacOS
```

`doctor` reports the flag and never clears it. It never runs a quarantined StarNet that Gatekeeper would block, or a StarNet whose quarantine flag it cannot read. Running one of these would show the macOS warning. Until StarNet is allowed, the `cluster` look and `darkroom star-reduce` work without it. You can also install StarNet2 with `darkroom get-starnet`.

## StarNet is not installed

`doctor` reports that it finds no StarNet. The `starnet` stage needs StarNet to separate the stars from the target.

`darkroom get-starnet` downloads StarNet2 from its official site. It prints the licence and installs StarNet2 only after you type `accept`. Accepting the licence is your decision. darkroom never accepts it for you. [Installing StarNet](install.md#starnet) describes every step of the command.

darkroom looks for StarNet in `--starnet-dir`, then `[starnet] dir`, then `$DARKROOM_STARNET_DIR`, then the newest install from `get-starnet`.

If darkroom has no pinned SHA-256 for the build, `get-starnet` warns you. It prints the file name, size and SHA-256 and continues only if you type `yes`. That decision is also yours.

On macOS, a StarNet2 that Gatekeeper does not accept stays quarantined. darkroom does not run it, and `doctor` prints how to allow it. Allowing it is your decision.

Until StarNet is installed, the `cluster` look (`[finish] stars = "keep"`) and `darkroom star-reduce` work without it.

## A stage stops with NaN or infinite values

`denoise`, `deconv` and `finish` check their result. They refuse to write an image with NaN or infinite pixels, so they do not pass garbage to the next stage. The message is "the result has N NaN or infinite value(s); nothing was written". Look at the output of the previous stage first.

An image with large empty areas is a poor input, for example a mosaic stacked with `mosaic_crop = "none"` or a stack framed with `max`. Crop the stack to the area with data (`mosaic_crop = "rotate"` or `"rect"`, or `framing = "min"`). Then run again. Do not try to bypass the check.

## The shell splits paths with spaces

The Seestar names its folders with spaces (`M 31_sub`). Quote paths in the shell. In zsh, an unquoted variable that holds several arguments is passed as one argument. So write the arguments out.

## The stack runs again after subs were added or removed

The stack's record holds the number of selected subs and a digest of their names. So if you add or remove a sub, the stack runs again. This also happens when the new sub is dated before the last stack. darkroom does this on purpose.

A restack takes a long time, so decide before you add subs. [Re-running](usage.md#re-running) explains how `run` decides what to redo.

## A run does not redo a stage that you expected

`run` skips a stage whose output is newer than its input and whose record in `<work>/logs/<stage>.params.json` matches the settings now in force. Use `--from STAGE` to redo a stage and all the stages after it, or `--force` to redo everything. A stage command such as `darkroom finish --work DIR` always runs.

## The stack needs more disk space than expected

`stack` keeps up to 16 GB of calibrated frames in RAM. When the frames are more than that, it writes a temporary file next to the output, and deletes it when the stack ends. On a drive that is nearly full, set `DARKROOM_STACK_RAM_GB` higher (if you have the RAM), or make room next to the output. A stack that is killed may leave the temporary file behind. You can delete it.

## An unexpected error with a one-line message

darkroom reports an error (for example, a folder it cannot write to, or a value it cannot parse) as one line and exits with a non-zero code. The message names the file and the key when a setting is the cause. For a bug report, include the command, the message, the stage log from `<work>/logs/` and the output of `darkroom doctor --json`. Remove any home paths first.

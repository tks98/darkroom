# Troubleshooting

Start with `darkroom doctor`. It checks most of the problems below and prints a fix. When a stage fails, read its log in `<work>/logs/` before you change anything.

## GraXpert's GPU denoise fails on macOS

GraXpert 3.1.0rc2 cannot run its denoise model on the Apple GPU under macOS 27, because CoreML fails to compile the model. If you force GPU use, it gets no further. Also, GraXpert's bundled onnxruntime is slower on the GPU than on the CPU. This is because it splits the network into over a hundred pieces that move back and forth.

As a workaround, `setup.sh` (or the first denoise) makes a copy of the same model with a fixed batch size. darkroom runs this copy with onnxruntime 1.32, which runs the whole network on the GPU. This takes 23 seconds for M31 instead of about 5 minutes. darkroom does not use GraXpert's own GPU path. `doctor` checks that the copy really runs on the GPU. If `doctor` reports that the check fell back to the CPU, the stage still works, but about 15 times slower. `--cpu` forces the CPU.

## Plate solving fails because the catalogue server is down

Siril downloads star lists for plate solving from VizieR. VizieR was unreachable on every day that darkroom was in development. Plate solving fails without it.

When the `color` stage finds that failure in Siril's log, it does these steps:

1. It fetches the Gaia DR3 star list for the field from ESA's Gaia archive.
2. It puts the list in Siril's download cache.
3. It tries again.

This adds about a minute, mostly Siril's own timeout. The stage output says that it used the fallback. The request contains only sky coordinates. `doctor` shows VizieR being down as a `WARN`. You cannot do anything about it. To disable the fallback, set `[color] catalog_fallback = false` or pass `--no-catalog-fallback`.

If both servers are down, wait. Colour calibration is worth more than the time you save if you skip it.

## Colour calibration stops with "Siril could not download the star spectra"

SPCC compares the stars in the image with Gaia DR3 spectra. Siril downloads these spectra from its own servers, Zenodo first. When Zenodo answers with an error, Siril 1.4.5 logs "Query failed on mirror ..., trying alternatives..." and then crashes instead of trying the next server. macOS may then also show a crash report for `siril-cli`. Siril crashes the same way when it cannot connect at all.

darkroom avoids this problem. It keeps its own copy of the spectra for the fields it processes ([`spcc_local`](configuration.md#spccs-star-spectra-spcc_local)). It fetches the spectra itself, retries, and moves on to the next server when one fails. Then it runs SPCC on the copy. So this error now only appears in two cases:

- darkroom's own fetch also failed on every server. Its output then says "could not download the SPCC star spectra" and lists the error from each server.
- `spcc_local = false` is set.

After darkroom fetches a field once, colour calibration of that field needs no network. To fetch a field in advance, run `darkroom catalog fetch --work DIR` while you are online. `darkroom doctor --work DIR` tells you whether the copy covers the field.

When Siril downloads the spectra itself, the `color` stage recognises the crash and tells you which error the server gave:

- HTTP 500, 502 or 504: Zenodo has problems. On 2026-11-18 it returned these errors for several hours.
- HTTP 429: Zenodo is rate-limiting your machine, usually after several colour calibrations in a row. Wait a few minutes.

Nothing is wrong with the image. Run the stage again later. darkroom does not skip colour calibration. The catalogue fallback for plate solving does not cover this case, because the ESA archive does not have the spectra in the form that Siril reads.

## The master dark does not match the subs

The Seestar's sensor is not cooled, so its temperature changes during the night. During the M31 session it fell from 21.4 °C to 8.6 °C (median 10.9 °C). The only master dark was taken at 21.5 °C, before the session started. That is 10.6 °C from the median of the subs. `init` and `stack` warn when the dark is more than 5 °C from the subs.

For that data the difference was small. A stack without the dark was 2% noisier in the background and kept some isolated hot pixels. On M13, the dark (6.8 °C off) still gave about 4% less noise than no dark at all. When `init` or `stack` warns, also make a `dark = "none"` stack. Compare the noise and the hot pixels of the two stacks before you choose. Darks taken at the end of a session, when the sensor has cooled, would match better.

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

If darkroom has no pinned SHA-256 for the build, `get-starnet` warns you. It prints the file name, size and SHA-256 and continues only if you type `yes`. That decision is also yours.

On macOS, a StarNet2 that Gatekeeper does not accept stays quarantined. darkroom does not run it, and `doctor` prints how to allow it. Allowing it is your decision.

Until StarNet is installed, the `cluster` look and `darkroom star-reduce` work without it.

## The subs folder is read-only

Siril refuses to `cd` into a folder that it cannot write to, although darkroom never writes there. The subs folder can be read-only, for example in the Docker image, which mounts it read-only. In that case `stack` makes `<work>/process/subs/` with a link to each sub and points Siril at that folder instead. You do not need to do anything. This section is here in case you see that folder.

## "Python quit unexpectedly" every time Siril runs

On macOS 27 with Siril 1.4.5, every `siril-cli` run can show a "Python quit unexpectedly" dialog. A darkroom run then shows many of these dialogs in a short time. The crash report names Siril's bundled Python (`Siril.app/Contents/Frameworks/Python.framework/.../Python`) and says `Code Signature Invalid` and `Launch Constraint Violation`.

When Siril starts, it runs the Python in its own virtual environment to check it. That Python is a link to the copy inside Siril.app, and macOS refuses to run it. This is a Siril bug ([free-astro/siril#1957](https://gitlab.com/free-astro/siril/-/issues/1957)). darkroom's results are not affected. Siril's stacking, plate solving and colour calibration do not use that Python, and every stage finishes normally. Siril's own Python scripts cannot run while the bug is there.

As a workaround, point Siril's virtual environment at another Python 3.12, for example Homebrew's (`brew install python@3.12`). Make a backup of the environment first:

```sh
V="$HOME/Library/Application Support/org.siril.Siril/siril/venv"
cp -Rp "$V" "$V.backup"
ln -sfn /opt/homebrew/opt/python@3.12/bin/python3.12 "$V/bin/python3.12"
sed -i '' -e 's|^home = .*|home = /opt/homebrew/opt/python@3.12/bin|' \
          -e 's|^executable = .*|executable = /opt/homebrew/opt/python@3.12/bin/python3.12|' "$V/pyvenv.cfg"
```

On the machine that darkroom is developed on, this stopped the crashes. Four Siril runs and a darkroom stage afterwards produced no crash reports, and Siril kept the change.

A Siril update may rebuild the environment and bring the crash back. If that happens, run the same commands again. If you remove Homebrew's `python@3.12`, the link breaks. Patch upgrades do not break it. To undo the change, move `$V.backup` back to `$V`.

If you prefer not to change Siril's files, `defaults write com.apple.CrashReporter DialogType notification` changes the dialogs into notifications. `defaults delete com.apple.CrashReporter DialogType` undoes it.

## `siril-cli` cannot find the script

Because `siril-cli` starts in `~/Pictures`, it does not find a script that you pass by a relative path. It also does not find relative paths inside the script. darkroom passes everything as absolute paths. This only matters if you run the scripts in `siril/` by hand, or write your own.

When you run a Siril script by hand, pass absolute paths. Also run it with `-i` on a copy of Siril's `config.1.4.ini`. siril-cli saves its settings when a script ends, so this keeps your own settings unchanged (see [Siril settings changed after a run](#siril-settings-changed-after-a-run)).

## Siril settings changed after a run

siril-cli saves its settings when a script ends. So the `set16bits`, `set32bits` and `setext` lines in darkroom's scripts, and the focal length and pixel size of the plate solve, used to stay in Siril's preferences. darkroom now runs every Siril script on a temporary copy of those settings (`siril-cli -i`), so your own `config.1.4.ini` is never written. Siril still finds its download cache, `spcc_mirrors.json` and the SPCC database in their usual locations. If you ran an older darkroom, check Siril's preferences once. The older darkroom may have left processed images at 16-bit, the FITS extension at `.fit`, and the focal length and pixel size of your last target.

## A stage stops with NaN or infinite values

`denoise`, `deconv` and `finish` check their result. They refuse to write an image with NaN or infinite pixels, so they do not pass garbage to the next stage. The message is "the result has N NaN or infinite value(s); nothing was written". Look at the output of the previous stage first.

darkroom handles the cases it knows of without an error. But an image with large empty areas is still a poor input, for example a mosaic stacked with `mosaic_crop = "none"` or a stack framed with `max`. Crop the stack to the area with data (`mosaic_crop = "rotate"` or `"rect"`, or `framing = "min"`). Then run again. Do not try to bypass the check. The known cases are:

- `deconv` leaves tiles of one level as they are.
- `denoise` logs a warning for a channel that is mostly one level.
- `finish` logs when it skips the yellow/blue step (no pixel inside the target mask).
- `finish` logs when it takes the sky colour from the faintest part of the mask (a nebula that fills the frame).

## The shell splits paths with spaces

The Seestar names its folders with spaces (`M 31_sub`). Quote paths in the shell. In zsh, an unquoted variable that holds several arguments is passed as one argument. So write the arguments out.

## The stack runs again after subs were added or removed

The stack's record holds the number of selected subs and a digest of their names. So if you add or remove a sub, the stack runs again. This also happens when the new sub is dated before the last stack. darkroom does this on purpose.

If `<work>/process` still holds the frames of the last run, the stack stops and asks for `--force`. That flag deletes those frames first. A restack takes a long time, so decide before you pass it. [Re-running](usage.md#re-running) explains how `run` decides what to redo.

## Colour calibration crashes in Docker on Apple Silicon

On an Apple Silicon Mac, Siril's colour calibration (SPCC) crashes inside the container with a segmentation fault at the photometry step. It crashes every time, also with a single thread. Plate solving, the step just before it, works.

The same step works natively on the Mac. So this looks like a problem with Siril under Docker's x86-64 emulation. Nobody has tested it on a real x86-64 Linux machine yet, so a Siril problem on Linux is still possible.

To work around it, run the `color` stage with a native darkroom against the same work folder. Then continue in the container:

```sh
darkroom color --work ~/astro/m31
docker/darkroom-docker --work ~/astro/m31 -- run --work /work --from denoise
```

You can also run the image on an x86-64 machine instead. Better still, install darkroom natively on a Mac (see [Installing](install.md)).

## An unexpected error with a one-line message

darkroom reports an unexpected error (for example, a folder it cannot write to, or a value it cannot parse) as one line and exits with code 1. For a bug report, set `DARKROOM_DEBUG=1` to see the Python traceback instead.

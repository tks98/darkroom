# Installing darkroom

On a Mac, install darkroom natively as below. On Linux or Windows, use the [Docker image](docker.md), which contains everything. darkroom has been tested on macOS with Apple Silicon. The native installer also knows the Intel Mac and x86-64 Linux builds, but nobody has tried those on real machines.

## Install

You need Python 3.11 or later. The installer downloads everything else.

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
bash setup.sh                # add --starnet-dir DIR if you already have StarNet somewhere
source .venv/bin/activate    # puts `darkroom` on the PATH
```

`setup.sh` does these steps:

1. It creates `.venv` and installs the package into it.
2. It builds a copy of the GraXpert denoise model that runs on the Apple GPU (see [why](troubleshooting.md#graxperts-gpu-denoise-fails-on-macos)).
3. It links the agent skill into `~/.claude/skills/darkroom`. Use `--skill-dir DIR` for another agent, or `--no-skill` to skip this step. See [using darkroom with an AI agent](agents.md).
4. It runs `darkroom setup`, described next.

You can run `setup.sh` again at any time. It only repeats the work that is missing. If the skill link already points to another darkroom checkout, `setup.sh` tells you and does not change the link. `--replace-skill` points the link at this checkout.

## `darkroom setup`

```sh
darkroom setup
```

This command makes the external tools ready:

1. It looks for [Siril](https://siril.org) 1.4.5 and [GraXpert](https://graxpert.com) 3.1 (release 3.1.0rc2). If you already have working copies (in `/Applications` on a Mac), it uses them and installs nothing. Otherwise it downloads the official build for your platform and checks its size and SHA-256 against values pinned in darkroom. Then it installs the build in darkroom's own tools folder (`~/Library/Application Support/darkroom/tools` on a Mac). It does not touch the rest of your system.
2. It makes GraXpert download its denoise model (`darkroom fetch-models`).
3. If it finds no StarNet, it offers to install StarNet2 with `darkroom get-starnet`. That command shows you StarNet's licence and installs StarNet2 only if you accept.
4. It runs `darkroom doctor`.

`--dry-run` shows what it would download and where, without downloading anything. `--force` installs darkroom's own copy even when a copy is already present. That copy then takes precedence. `--from DIR` installs from official files that you already downloaded. darkroom still checks them against the pinned hashes.

### macOS security checks

macOS does not mark a file as downloaded when a program downloads it instead of a browser. macOS would then never check that file. darkroom marks the apps it installs exactly as a browser does, so macOS's Gatekeeper decides about them as usual.

Siril's Mac build is signed and notarized by Apple. Gatekeeper accepts it, and it runs with no extra step. GraXpert's Mac build is not notarized. Before `setup` installs it, `setup` tells you this and asks you to type `yes` (or pass `--allow-unnotarized`). After the install, macOS blocks GraXpert until you allow it yourself. To allow it:

1. Run GraXpert once.
2. Open System Settings, Privacy & Security.
3. Click Open Anyway.

darkroom never lifts that block for you. `doctor` reports the block until you allow GraXpert.

`darkroom get-starnet` does the same for StarNet2. It marks the package as downloaded and asks Gatekeeper about it. If Gatekeeper does not accept it, `get-starnet` tells you. Then neither `doctor` nor the `starnet` stage runs StarNet2 until you allow it. If darkroom cannot read the quarantine flag of a program at all, it does not run that program either, and it tells you why.

An earlier darkroom installed StarNet2 without this mark. darkroom runs such a StarNet2 only if Gatekeeper accepts it as it is. If Gatekeeper does not accept it, `doctor` asks you to reinstall it with `darkroom get-starnet --force`.

### Where darkroom finds the tools

For Siril and GraXpert, darkroom looks in this order:

1. the environment variable (`DARKROOM_SIRIL`, `DARKROOM_GRAXPERT`), if it is set
2. a copy installed by `darkroom setup`
3. the standard location (`/Applications` on a Mac)

## StarNet

```sh
darkroom get-starnet
```

This command does these steps:

1. It finds the current StarNet2 command-line build for your platform on the official StarNet site.
2. It downloads the build.
3. It prints the full licence and asks you to type `accept`.
4. Only after you accept, it unpacks and installs StarNet2 in darkroom's cache. It writes an `accepted.json` that records the version, the download address, the zip's SHA-256 and when you accepted.

If you do not accept, it deletes the download and installs nothing. `--dry-run` shows what it would download. `--list` shows what is installed. `--zip FILE` installs a zip that you downloaded yourself from the StarNet site.

darkroom checks the 2.6.2 builds for macOS (Apple Silicon and Intel) and Linux against a size and SHA-256 pinned in darkroom. If the site offers a newer build, darkroom has no pinned hash for it. `get-starnet` then does these steps:

1. It prints the name, size and SHA-256 of the file with a warning.
2. If the StarNet site shows a SHA-256 next to the link, it checks the file against that value.
3. It continues only if you type `yes` (or pass `--allow-unpinned`).

Without a terminal and without that flag, it stops and installs nothing. Accepting the licence is a separate step in both cases.

StarNet2's licence lets you use it free of charge for astrophotography processing. The licence does not allow redistributing StarNet2 or using its output to train or test other software. Read the full licence when `get-starnet` shows it.

On Apple Silicon this command installs StarNet2 2.6, which is signed and runs natively. It takes about 10 seconds for the M31 image. The older StarNet v2.0.2 takes 50 to 75 seconds under Rosetta. The result is the same to within 0.01 of an 8-bit level. darkroom still runs v2.0.2 if you point `DARKROOM_STARNET_DIR` or `[starnet] dir` at its folder. See [StarNet v2.0.2 and Gatekeeper](troubleshooting.md#starnet-v202-is-blocked-by-gatekeeper).

## Check the setup with `darkroom doctor`

```sh
darkroom doctor --work path/to/work --subs path/to/lights
```

`doctor` checks everything that a run depends on and prints a fix for each problem. It checks these items:

- Python and its packages
- the Siril and GraXpert versions
- the denoise model (its size and SHA-256 must match GraXpert's model 3.0.2)
- whether the model really runs on the GPU (it times one batch on the GPU and one on the CPU)
- whether StarNet is there, and whether macOS Gatekeeper blocks it
- whether Siril's catalogue server and ESA's Gaia archive answer
- with `--work` and `--subs`, whether there is enough free disk for the stack
- with `--work`, whether darkroom's local copy of SPCC's star spectra covers the field of that target, so that colour calibration can run offline

A `doctor` run on this machine takes about 12 seconds. A `WARN` is information. Only a `FAIL` needs a fix before you process anything. `doctor` reports and changes nothing, with one exception. On the first run, it builds the GPU copy of the denoise model in the cache directory.

Useful flags:

- `--run-starnet` also runs the old StarNet v2.0.2 on its bundled sample. (`doctor` checks StarNet2 without running it on an image.)
- `--offline` skips the network checks.
- `--json` prints the results for scripts.

`doctor` shows paths in your home folder as `~/...`, in the table and in the JSON. You can then paste a report without your user name in it.

## Where darkroom looks for things

darkroom finds the external tools through environment variables. The defaults are the standard macOS install locations.

| Variable | Points to |
|---|---|
| `DARKROOM_SIRIL` | the `siril-cli` executable. Default: inside `/Applications/Siril.app` |
| `DARKROOM_GRAXPERT` | the GraXpert executable. Default: inside `/Applications/GraXpert.app` |
| `DARKROOM_GRAXPERT_MODEL` | the GraXpert denoise model file, if it is not where GraXpert keeps it |
| `DARKROOM_DECONV_MODEL` | GraXpert's object deconvolution model (1.0.1), for the optional `deconv` stage, if it is not where GraXpert keeps it |
| `DARKROOM_STARNET_DIR` | a StarNet folder to use instead of the one `get-starnet` installed. `[starnet] dir` and `--starnet-dir` take precedence over it |
| `DARKROOM_CACHE` | where the GPU copy of the denoise model is built and where `get-starnet` installs StarNet2. Default: `~/Library/Caches/darkroom` |
| `DARKROOM_TOOLS_DIR` | where `darkroom setup` installs Siril and GraXpert. Default: `~/Library/Application Support/darkroom/tools` |

## Running the tests

```sh
.venv/bin/pip install -e '.[dev]'
pytest
```

The tests use synthetic arrays and fakes. They need no image data, no external tools and no network. GitHub runs them on every pull request and every push to `main`. It runs them on Linux with Python 3.11 and 3.13, and on macOS with Python 3.12 (`.github/workflows/tests.yml`).

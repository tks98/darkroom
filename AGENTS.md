# Notes for AI agents

This file is for coding agents that read `AGENTS.md`. People should start with the [README](README.md).

## Processing images

To stack, process, tune or debug an image with darkroom, follow [skill/SKILL.md](skill/SKILL.md). The skill is for any agent that can run shell commands. It covers these topics:

- what to check after each stage
- how to compare variants before you choose a setting
- the known failures

If your agent loads skills from a folder, link `skill/` into that folder. Use `bash setup.sh --skill-dir <your agent's skills folder>`.

## Working on the code

- To prepare the environment, run `bash setup.sh --no-skill`. It installs the package and its test dependencies into `.venv`. To install only these, run `.venv/bin/pip install -e '.[dev]'` in a `.venv` with Python 3.11 or later. You can also build the Docker image instead (see [docs/docker.md](docs/docker.md)).
- Run the tests with `.venv/bin/pytest -q`. The tests use synthetic arrays and fakes. They need no image data, external tools or network, and take about a second.
- GitHub runs the tests on every pull request and every push to `main`. It runs them on Linux with Python 3.11 and 3.13, and on macOS with Python 3.12 (`.github/workflows/tests.yml`).
- `darkroom doctor` shows whether Siril, GraXpert, StarNet and the GPU are usable on this machine. The full pipeline needs real subs and takes minutes. Do not run it to check a code change, unless the change is to a stage.
- Layout:
  - `darkroom/` is the package:
    - `cli.py` and `stages.py` run the stages.
    - `config.py` resolves settings.
    - `siril.py` renders and runs the Siril scripts.
    - `tools.py` finds the external tools.
    - `gaia_xp.py` handles the local copy of SPCC's star spectra.
    - `calib.py` handles bias, flats and masters from raw frames.
    - `plan.py` reads plan files and talks to ZWO's plan-sharing service (`darkroom plan`).
    - `finish.py`, `denoise.py`, `deconv.py`, `star_reduce.py`, `catalog.py`, `darks.py` and `doctor.py` do what their names say.
  - `siril/` holds the Siril script templates.
  - `presets/` holds the camera and look presets.
  - `docs/` holds the user documentation.
  - `plans/` holds Seestar plan files for nights already shot. A test loads each one.
- Settings have five sources. In order of priority, highest first, they are: flag, `darkroom.toml`, look preset, camera preset, built-in default. A new setting needs three things:
  - an entry in `config.SCHEMA`
  - a flag in `cli.py`
  - a line in [docs/configuration.md](docs/configuration.md)

  The built-in defaults must stay equal to the shipped presets. A test checks this.
- The skip logic records the settings of each stage. Record a new setting only when it differs from its default. This way, existing work directories stay up to date. Some keys are in every new record, for example the stack's `subs_digest`. Add each such key to `stages._OPTIONAL_KEYS`. The skip logic then compares the key only when the old record also has it.
- Each stage has an algorithm version in `stages.ALGORITHM`. The record of the stage stores this version, and the skip logic compares it. A record without an algorithm version counts as version 1. Some changes alter the output of a stage for the same inputs and settings. Such a change must increase the algorithm version of that stage. Work directories made before the change then rerun the stage. A change does not need a new algorithm version if it only adds a setting, fixes a crash or keeps the output identical.
- Every Siril script runs on a temporary copy of the user's Siril settings. `siril.run_script` makes this copy. The copy is necessary because siril-cli saves its settings when a script ends. Keep this behaviour. Never run siril-cli without `-i`.
- Changes to the image maths should keep the M31 result, unless the change is a deliberate fix. For a fix, state how much it moves the output. State this in the commit and in [docs/history.md](docs/history.md).

## Privacy

FITS and TIFF headers from these cameras contain the latitude and longitude of the observing site and the device ID of the telescope. Logs and `darkroom.toml` contain local paths.

- Never commit FITS, TIFF, logs or work-directory configs. `.gitignore` blocks them.
- Images for the docs must be JPG or PNG rebuilt from pixel data. They must have no EXIF, XMP or ICC metadata.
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

`darkroom setup` and `darkroom get-starnet` mark their downloads as quarantined, as a browser does, so that Gatekeeper judges them. Keep this behaviour:

- Never remove a quarantine flag.
- Never change Gatekeeper settings.
- Never run a quarantined binary that is not notarized. Such a run shows a system dialog.

GraXpert's Mac build is not notarized. The user decides whether to install it (`--allow-unnotarized` or typing `yes`). The user also decides whether to allow it to run. These are the user's decisions, not yours.

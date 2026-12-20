# Running darkroom in Docker

On Linux and Windows, you can run darkroom from a Docker image. The image holds the darkroom program on Debian 12 (bookworm-slim), and nothing else that darkroom needs: no Python, Siril or GraXpert. On Windows the image runs through Docker Desktop.

The image has no GPU access. `stack` runs on the CPU, and the AI stages (`bge`, `denoise`, `deconv`) run on the CPU through ONNX Runtime. That works, but it is much slower than a native build with a GPU. If your machine has a GPU, build and run darkroom natively (see [Installing](install.md)). On a Mac, do not use the image.

StarNet is not in the image, because its licence does not allow redistribution. You download it once inside the container with `darkroom get-starnet`. That command shows you StarNet's licence and installs StarNet only if you accept. GraXpert's AI models, the SPCC database and the Gaia star catalogue are also downloaded on first use. A Docker volume keeps all of them, so each download happens once.

The wrapper script runs the image as `linux/amd64`, because StarNet2 publishes its Linux build for x86-64 only. On Apple Silicon, Docker would have to emulate it, which is slow. I have not measured the image on any machine.

## Build the image

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
docker build --platform linux/amd64 -t darkroom .
```

The build compiles darkroom with Rust 1.86 in a first stage. The second stage copies the program into a slim Debian image.

## Run it

`docker/darkroom-docker` runs the image with your folders mounted. Inside the container they appear as `/subs` (your light frames, read-only), `/darks` (your master darks, read-only) and `/work` (the work directory). Use those paths in darkroom commands and in `darkroom.toml`:

```sh
docker/darkroom-docker --subs ~/astro/M31_sub --darks ~/astro/darklibrary --work ~/astro/m31 -- \
    init --work /work --subs /subs --dark-library /darks

docker/darkroom-docker --work ~/astro/m31 -- fetch-models
docker/darkroom-docker --work ~/astro/m31 -- get-starnet

docker/darkroom-docker --subs ~/astro/M31_sub --darks ~/astro/darklibrary --work ~/astro/m31 -- \
    run --work /work
```

For bias frames and flats, put the calibration folders under one folder and mount that folder as `--darks`. Then use, for example, `--dark /darks/darks --bias /darks/biases --flats /darks/flats`. Read-only folders are fine, because darkroom never writes into them.

The wrapper passes everything after `--` to `darkroom`. Results appear in the work folder on your machine as usual. The container never runs as root. The default user of the image is an unprivileged user (uid 1000), and the wrapper runs the container as your own user and group (`--user`). So on Linux the files in the work folder are yours. The wrapper stops with a message if `--work`, `--subs`, `--darks` or `--image` has no value, or if the `--subs` or `--darks` folder does not exist.

`docker/darkroom-docker --work ~/astro/m31 -- doctor` checks the setup inside the container.

On Windows, the wrapper runs in WSL or Git Bash. From PowerShell, call Docker directly with the same mounts:

```powershell
docker run --rm -it --platform linux/amd64 `
  -v darkroom-cache:/cache `
  -v C:\astro\m31:/work `
  -v C:\astro\M31_sub:/subs:ro `
  -v C:\astro\darklibrary:/darks:ro `
  darkroom run --work /work
```

In this command there is no `--user`, so the container runs as the user of the image, uid 1000. That is fine with Docker Desktop, which maps the ownership of mounted folders itself. On Linux, pass `--user "$(id -u):$(id -g)"` as the wrapper does. If you do not, the container may not be allowed to write to your work folder.

This Docker workflow has not been tested on Windows. The [native Windows app](../windows/README.md) runs without Docker.

## StarNet

In the image, `darkroom get-starnet` installs the Linux command-line build of StarNet2 into the cache volume. [StarNet](install.md#starnet) describes the steps, the hash checks and the licence.

On a machine without internet access, do these steps:

1. Download the Linux command-line zip from the official StarNet site yourself.
2. Put the zip in the work folder.
3. Install it with `get-starnet --zip /work/<file>.zip`.

You still have to accept the licence.

## The cache volume

The image sets its home directory to `/cache`. The wrapper mounts the Docker volume `darkroom-cache` there. The volume holds GraXpert's models (about 600 MB), the SPCC database, darkroom's copy of the Gaia star spectra (in `/cache/.cache/darkroom/gaia-xpsampled`) and StarNet (about 200 MB). After darkroom fetches a field once, colour calibration of that field needs no network. To start again, remove the volume:

```sh
docker volume rm darkroom-cache
```

`/cache` and `/work` in the image are writable by every user (with the sticky bit, like `/tmp`). So the volume works with any uid that the container runs as. Images from before November 2026 ran as root. A volume used with such an image holds files owned by root, and your user cannot change them. The image then stops with a message that tells you this. You can remove the volume as above, and then the downloads are fetched again. Or you can give ownership of its files to your user once:

```sh
docker run --rm --user 0 -v darkroom-cache:/cache --entrypoint chown darkroom -R "$(id -u):$(id -g)" /cache
```

## What is in the image

`/usr/share/doc/darkroom-image/NOTICE` inside the image lists every component and its licence. The image holds darkroom (GPL-3.0-or-later) and the Debian base packages. It does not hold these, which darkroom downloads at run time into the cache volume:

- GraXpert's AI models (CC BY-NC-SA 4.0), by `darkroom fetch-models`
- Siril's SPCC database (GPL-3.0-or-later), by `darkroom fetch-models`
- ESA's Gaia DR3 XP sampled spectra, on demand
- StarNet2, by `darkroom get-starnet`, after you accept its licence

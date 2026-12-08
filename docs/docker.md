# Running darkroom in Docker

On Linux and Windows, darkroom comes as a Docker image. The image contains darkroom, Siril 1.4.5 and GraXpert 3.1.0rc2 on Debian 13, at versions known to work together. You install nothing else. On Windows the image runs through Docker Desktop.

StarNet is not in the image, because its licence does not allow redistribution. You download it once inside the container with `darkroom get-starnet`. That command shows you StarNet's licence and installs StarNet only if you accept. GraXpert's AI models are also downloaded on first use. A Docker volume keeps both, so each download happens once.

On a Mac, do not use the image. Install natively with `darkroom setup` instead (see [Installing](install.md)). That command downloads the Mac builds of Siril and GraXpert.

The image is x86-64 only, because StarNet2 and GraXpert publish Linux builds for x86-64 only. On Apple Silicon, Docker must emulate it. There the image is about five times slower, cannot use the Apple GPU, and Siril's colour calibration crashes (see below). The image also works on an Intel Mac, but the native install is still faster there.

## Build the image

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
docker build --platform linux/amd64 -t darkroom .
```

The build downloads Siril and GraXpert from their official release pages. It checks each file against a SHA-256 hash pinned in the `Dockerfile`. The Debian base image is pinned by its digest too. The image is about 2.6 GB, and GraXpert takes most of that space.

## Run it

`docker/darkroom-docker` runs the image with your folders mounted. Inside the container they appear as `/subs` (your light frames, read-only), `/darks` (your master darks, read-only) and `/work` (the work directory). Use those paths in darkroom commands and in `darkroom.toml`:

```sh
docker/darkroom-docker --subs ~/astro/M31_sub --darks ~/astro/darklibrary --work ~/astro/m31 -- \
    init --work /work --subs /subs --dark-library /darks

docker/darkroom-docker --work ~/astro/m31 -- get-starnet

docker/darkroom-docker --subs ~/astro/M31_sub --darks ~/astro/darklibrary --work ~/astro/m31 -- \
    run --work /work
```

For bias frames and flats, put the calibration folders under one folder and mount that folder as `--darks`. Then use, for example, `--dark /darks/darks --bias /darks/biases --flats /darks/flats`. Read-only folders are fine, because darkroom stacks them from links in the work directory.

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

Windows support has not been tested yet.

## StarNet

`darkroom get-starnet` does these steps:

1. It finds the current StarNet2 command-line build for Linux on the official StarNet site.
2. It downloads the build.
3. It prints the full licence and asks you to type `accept`.
4. Only after you accept, it unpacks and installs StarNet2 into the cache volume.

darkroom checks the 2.6.2 build against a pinned size and SHA-256. For a newer build darkroom has no pinned hash. It then shows you the size and SHA-256 of the file and asks you to type `yes` first (or pass `--allow-unpinned`). It records the version, the download address and when you accepted in an `accepted.json` file next to StarNet2. If you do not accept, it deletes the download and installs nothing.

StarNet2's licence lets you use it free of charge for astrophotography processing. The licence does not allow redistributing StarNet2 or using its output to train or test other software. Read the full licence when `get-starnet` shows it.

On a machine without internet access, do these steps:

1. Download the Linux command-line zip from the official StarNet site yourself.
2. Put the zip in the work folder.
3. Install it with `get-starnet --zip /work/<file>.zip`.

You still have to accept the licence.

## The cache volume

The image sets its home directory to `/cache`. The wrapper mounts the Docker volume `darkroom-cache` there. The volume holds GraXpert's models (about 600 MB), StarNet (about 200 MB), the GPU copy of the denoise model, and Siril's downloaded star catalogues. Siril keeps the catalogues in its config folder, `/cache/.config/siril/download_cache`. A mosaic's `stack` writes the star lists that it fetches for each pointing to that folder, so they stay in the volume. A second run of the same mosaic finds them all there and fetches nothing.

darkroom's copy of SPCC's star spectra is also in the volume, in `/cache/.cache/darkroom/gaia-xpsampled`. After darkroom fetches a field once, colour calibration of that field needs no network. To start again, remove the volume:

```sh
docker volume rm darkroom-cache
```

`/cache` and `/work` in the image are writable by every user (with the sticky bit, like `/tmp`). So the volume works with any uid that the container runs as. Images from before November 2026 ran as root. A volume used with such an image holds files owned by root, and your user cannot change them. The image then stops with a message that tells you this. You can remove the volume as above, and then GraXpert's models and StarNet are downloaded again. Or you can give ownership of its files to your user once:

```sh
docker run --rm --user 0 -v darkroom-cache:/cache --entrypoint chown darkroom -R "$(id -u):$(id -g)" /cache
```

## Speed

The M31 run (404 subs of 30 s) took these times. So far the image has only run under emulation on an Apple Silicon Mac, which is the slowest way to run it. On a real x86-64 Linux machine it should be several times faster, but that has not been measured yet.

| Stage | Mac, native | Docker, emulated |
|---|---|---|
| stack | 2.7 min | 7.0 min |
| bge | 9 s | 30 s |
| color | 22 s | crashes (see below) |
| denoise | 23 to 38 s (GPU) | 14.7 min (CPU) |
| stretch | 1 s | 2 s |
| starnet | 10 s (StarNet2) | 1.8 min (StarNet2) |
| finish | 2 s | 4 s |

Denoising is the slow part. The image has no GPU support, so denoising runs on the CPU. The result is the same either way. The denoised image from the container differed from the GPU result on the Mac by 0.0000006 on average.

The container made its finished image with StarNet2 2.6.2 and CPU denoising. The native Mac result used StarNet v2.0.2 and GPU denoising. The two images differed by 0.04 of an 8-bit level on average, and side by side they look the same. The container kept the same 346 of 404 frames and chose the same crop.

## Colour calibration crashes under emulation

On an Apple Silicon Mac, Siril's colour calibration (SPCC) crashes inside the container with a segmentation fault at the photometry step. It crashes every time, also with a single thread. Plate solving, the step just before it, works. The same step works natively on the Mac, so this looks like a problem with Siril under Docker's x86-64 emulation. But it has not yet been tested on a real x86-64 Linux machine, so a Siril problem on Linux is not ruled out.

This is one more reason to install natively on a Mac. If you do run the image there anyway, run the `color` stage with a native darkroom against the same work folder. Then continue in the container:

```sh
darkroom color --work ~/astro/m31
docker/darkroom-docker --work ~/astro/m31 -- run --work /work --from denoise
```

## What is in the image

`/usr/share/doc/darkroom-image/NOTICE` inside the image lists every component, its licence and where to get its source. Siril and GraXpert are GPL-3. GraXpert's AI models are CC BY-NC-SA 4.0. The image does not include them, and GraXpert downloads them from its own server.

Two details of the image matter if you build your own:

- Siril's authors ship it as an AppImage, which cannot run itself under emulation. The build unpacks the AppImage instead. `/usr/local/bin/siril-cli` starts Siril through the AppImage's own launcher, because Siril crashes when it runs directly on the newer C library of Debian 13.
- GraXpert's command line still loads its graphical toolkit, so the image includes the X11 client libraries, although no display is used. Without an NVIDIA GPU, GraXpert logs a CUDA error at startup and continues with the CPU. The error is harmless.

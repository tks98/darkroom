# darkroom

Astrophotography editing from the command line, built on Siril, GraXpert and StarNet. Use it directly or through an agent.

Point it at a folder of sub-frames from a night of imaging. [Siril](https://siril.org) stacks them and [GraXpert](https://graxpert.com)'s models remove the sky gradient and the noise. darkroom then calibrates the colour against Gaia star data, separates the stars with [StarNet](https://www.starnetastro.com), and does the final blend itself. It started as my scripts for one night of M31 from a ZWO Seestar S30 Pro.

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-white core, blue outer arms and brown dust lanes. Right: M42, the Orion Nebula, a pink and white cloud with dark lanes and the four Trapezium stars in its centre, with the blue Running Man Nebula above it.](docs/images/m31_m42.jpg)

I took both with a Seestar S30 Pro under a Bortle 6 suburban sky (about 19.3 mag/arcsec²). Left, M31: three nights, 10 h 4 min of 30 s subs. Right, M42: two nights, 5 h 57 min. The [gallery](docs/gallery.md) has the settings, full-size crops and M13.

## Compared with the Seestar's own stack

![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (1 night)": a grey-white galaxy with a soft core and faint, low-contrast dust lanes. Right, labelled "darkroom (3 nights)": the same galaxy with a cream-white core, blue outer arms, clearer brown dust lanes, smaller stars and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (946 frames, 2 nights)": a faint nebula with a white, blown-out centre and little outer gas. Right, labelled "darkroom (714 frames, 2 nights)": the Trapezium region, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom.jpg)

The M31 comparison sets the app's stack of one night against darkroom's three. The M42 one uses two nights on both sides, because the app's Deep Sky Stack can restack saved subs from several sessions. Most of the difference comes from three steps: Gaia colour calibration, denoising before the stretch, and a separate star layer. Some of the M31 colour is a cosmetic choice, the blue disk and the white core in particular. [Tuning](docs/tuning.md#colour-and-sharpening) explains it.

## How it works

darkroom runs seven stages. Each stage reads the previous stage's output from a work directory:

1. `stack`: Siril calibrates, aligns and stacks the subs.
2. `bge`: GraXpert removes the sky gradient.
3. `color`: Siril plate-solves the image and calibrates the colour against Gaia.
4. `denoise`: GraXpert's model removes noise on the Apple GPU.
5. `stretch`: Siril makes the linear data visible.
6. `starnet`: StarNet separates the stars from the target.
7. `finish`: darkroom enhances the target, shrinks the stars, recombines, neutralises the sky and crops.

An optional `deconv` stage sharpens the linear image. darkroom skips a stage when its output is up to date. A change to a finishing setting therefore reruns in about a second. [How it works](docs/pipeline.md) has the details.

## Quick start

You need a Mac with Python 3.11 or later. `setup.sh` installs darkroom, and downloads Siril, GraXpert and the denoise model if they are missing. It also offers to install StarNet2 after you accept its licence. On Linux or Windows, use the [Docker image](docs/docker.md).

```sh
git clone https://github.com/tks98/darkroom.git
cd darkroom
bash setup.sh
source .venv/bin/activate

darkroom init --work m31 --subs path/to/lights --dark-library path/to/darklibrary
darkroom run  --work m31
```

`init` reads the FITS headers, picks a master dark and writes a `darkroom.toml` you can edit. The first time, go one stage at a time with `--to STAGE` and look at each result.

## Documentation

- [Getting started](docs/getting-started.md): from install to a first finished image
- [Installing](docs/install.md)
- [Running darkroom in Docker](docs/docker.md): for Linux and Windows
- [Using darkroom](docs/usage.md): `init`, `run`, single stages, calibration frames, several nights
- [Configuration](docs/configuration.md): every setting and its default
- [Tuning the look](docs/tuning.md): framing, stars, colour, cropping, the looks, comparing variants
- [How it works](docs/pipeline.md): each stage, and what to check after it
- [Planning a night](docs/planning.md): Seestar plans as files, and the QR code the app imports
- [Troubleshooting](docs/troubleshooting.md)
- [Glossary](docs/glossary.md)
- [Gallery](docs/gallery.md): M31, M42, M81/M82 (in progress) and M13
- [Using darkroom with an AI agent](docs/agents.md)
- [History](docs/history.md) and [design notes](docs/design-notes.md): how darkroom was built and checked

## Limitations

darkroom has only run on macOS on Apple Silicon. It has processed one-shot-colour data from three cameras: the Seestar S30 Pro, the original S30 and a ZWO ASI294MC Pro. I tuned each look on one or two images. darkroom does not support mono or LRGB data. [Using darkroom](docs/usage.md#what-has-not-been-tested) lists what is not tried yet.

## Licence

Copyright (C) 2026 tks98. Released under the GNU General Public License, version 3 or later. See [LICENSE](LICENSE). It is GPL because the denoise stage reimplements GraXpert's GPL-3 `denoise()` algorithm.

## Credits

darkroom drives other people's work and redistributes none of it: [Siril](https://siril.org), [GraXpert](https://graxpert.com) and [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), through the [ESA Gaia archive](https://gea.esac.esa.int/archive/). The Gaia Data Processing and Analysis Consortium processed the data.

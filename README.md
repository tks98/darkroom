# darkroom

Astrophotography editing from the command line, built on Siril, GraXpert and StarNet. Use it directly or through an agent.

Point it at a folder of sub-frames from a night of imaging. It stacks them in [Siril](https://siril.org), removes the sky gradient and the noise with [GraXpert](https://graxpert.com)'s models, calibrates the colour against Gaia star data, separates the stars from the target with [StarNet](https://www.starnetastro.com), and does the final blend and finishing itself. It started as the scripts for one night of M31 from a ZWO Seestar S30 Pro.

![Two images side by side. Left: M31, the Andromeda Galaxy, with satellite galaxies M32 (below the core) and M110 (upper right), running diagonally with a cream-white core, blue outer arms and brown dust lanes. Right: M42, the Orion Nebula, a pink and white cloud with dark lanes and the four Trapezium stars in its centre, with the blue Running Man Nebula above it.](docs/images/m31_m42.jpg)

Both from a Seestar S30 Pro under a Bortle 6 suburban sky (about 19.3 mag/arcsec²). Left, M31: three nights, 10 h 4 min of 30 s subs. Right, M42: one night, 2 h 11 min. Settings, crops and more targets are in the [gallery](docs/gallery.md).

## Compared with the Seestar's own stack

![Side-by-side comparison of the same field of M31. Left, labelled "Seestar in-app stack (1 night)": a grey-white galaxy with a soft core and faint, low-contrast dust lanes. Right, labelled "darkroom (3 nights)": the same galaxy with a cream-white core, blue outer arms, clearer brown dust lanes, smaller stars and a darker, more neutral background.](docs/images/m31_seestar_vs_darkroom.jpg)

![Side-by-side comparison of the same field of M42. Left, labelled "Seestar in-app stack (430 frames)": a faint nebula with a white, blown-out centre and little outer gas. Right, labelled "darkroom (262 frames)": the Trapezium region, much more of the outer gas and dark dust, and the blue Running Man Nebula.](docs/images/m42_seestar_vs_darkroom.jpg)

The Seestar app stacks one session at a time; darkroom can combine nights. Most of the difference comes from colour calibrated against Gaia, noise removed before the stretch, and stars processed as a separate layer. Some of the M31 colour (the blue disk, the white core) is a cosmetic choice; see [configuration](docs/configuration.md#colour-and-sharpening).

## How it works

Seven stages, each reading the previous one's output from a work directory: `stack` (Siril), `bge` (GraXpert gradient removal), `color` (plate solve and Gaia colour calibration), `denoise` (GraXpert's model on the Apple GPU), `stretch`, `starnet` and `finish`. An optional `deconv` stage sharpens the linear image. A stage that is already up to date is skipped, so changing a finishing setting and running again takes about a second. Details in [how it works](docs/pipeline.md).

## Quick start

On a Mac with Python 3.11 or later. `setup.sh` installs darkroom and downloads Siril, GraXpert and its denoise model if you do not have them, and offers to install StarNet2 after you accept its licence. On Linux or Windows, use the [Docker image](docs/docker.md).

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

- [Installing](docs/install.md) and [Docker](docs/docker.md)
- [Using darkroom](docs/usage.md): `init`, `run`, single stages, what to check after each
- [Configuration](docs/configuration.md): every setting, darks, bias and flats, the galaxy, cluster and nebula looks
- [How it works](docs/pipeline.md)
- [Troubleshooting](docs/troubleshooting.md)
- [Using darkroom with an AI agent](docs/agents.md)
- [Gallery](docs/gallery.md): M31, M42 and M13
- [History](docs/history.md): how darkroom was built and checked

## Limitations

Tested on macOS on Apple Silicon, with one-shot-colour data: three targets from the Seestar S30 Pro, two mosaics from the original S30, and calibrated data (darks, bias, flats) from a ZWO ASI294MC Pro. Each look was tuned on one or two images. Mono and LRGB data are not supported. What has not been tried yet is listed in [using darkroom](docs/usage.md#what-has-not-been-tested).

## Licence

Copyright (C) 2026 tks98. GNU General Public License, version 3 or later; see [LICENSE](LICENSE). It is GPL because the denoise stage reimplements GraXpert's GPL-3 `denoise()` algorithm.

## Credits

darkroom drives other people's work and redistributes none of it: [Siril](https://siril.org), [GraXpert](https://graxpert.com) and [StarNet](https://www.starnetastro.com). Star positions and colours come from the European Space Agency mission [Gaia](https://www.cosmos.esa.int/gaia), processed by the Gaia Data Processing and Analysis Consortium, through the [ESA Gaia archive](https://gea.esac.esa.int/archive/).

# Astrophotography editing skills for agents

These skills are general advice for editing deep-sky images, for any AI agent that can read files. They come from images processed with darkroom and from research on how other tools and experienced editors handle the same problems. Each one names the darkroom setting where one exists, and stays tool-agnostic where none does.

| Skill | Use it when |
|---|---|
| [astro-tuning-method](astro-tuning-method/SKILL.md) | tuning any image: comparing variants, measuring the sky and a radial profile, finding which stage caused a problem |
| [astro-artifact-diagnosis](astro-artifact-diagnosis/SKILL.md) | something looks wrong: haze or halos, dark rings, seams, blotchy sky, crushed arms, blown cores, colour casts, star fringes, hot pixels, gradients |
| [astro-background-and-noise](astro-background-and-noise/SKILL.md) | removing gradients, choosing how dark the sky should be, setting a black point, or denoising the sky and the target differently |
| [astro-stretch-and-contrast](astro-stretch-and-contrast/SKILL.md) | choosing a stretch, protecting bright cores and small galaxies, adding local contrast without halos, saturation and stars |

To run darkroom itself, use [skill/SKILL.md](../skill/SKILL.md).

If your agent loads skills from a folder, link each skill folder into it, for example:

```sh
for s in skills/astro-*; do ln -s "$PWD/$s" ~/.claude/skills/; done
```

The worked examples use one data set unless they say otherwise: M81 and M82 from a ZWO Seestar S30 Pro, 30 s subs, a Bortle 6 sky and 1 h 46 min in total. Treat their numbers as an example, not as constants for other data.

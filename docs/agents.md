# Using darkroom with an AI agent

For current CLI and desktop capabilities, see the [documentation index](README.md). The Windows beta does not install a general-purpose CLI. For a client that supports MCP, start with the [local agent workflow](agent-workflow.md). The shell skill below is another way to drive the CLI.

`skill/SKILL.md` teaches an AI agent to run darkroom the way darkroom was developed. The agent runs one stage at a time on a new target and looks at the result of each stage before it continues. The skill follows the [Agent Skills](https://agentskills.io) format: a folder with a `SKILL.md` that has a `name` and a `description`. Any agent that loads skills from a folder can therefore use it.

The agent needs to run shell commands. It should also be able to look at images. If it cannot, the skill tells it to report the measurements and to ask you to look at the previews instead.

## Installing the skill

`setup.sh` links the `skill` folder into an agent's skills folder as `darkroom`. By default that folder is `~/.claude/skills`, which Claude Code reads. For another agent, pass its skills folder. You can pass the option as many times as you need:

```sh
bash setup.sh --skill-dir path/to/agent/skills
bash setup.sh --skill-dir ~/.claude/skills --skill-dir path/to/other/agent/skills
```

`--no-skill` skips the link. If `<dir>/darkroom` already links to another darkroom checkout, `setup.sh` says so and does not change the link. To link it to this checkout, pass `--replace-skill`. Because the skill is a link, an update to the repo also updates the skill. With the skill installed, you only need to ask the agent to process a folder of subs.

## General editing skills

`skills/` holds four more skills with general advice for editing deep-sky images in any tool. The advice comes from images processed with darkroom and from research on other tools. Where darkroom has a setting for a fix, the skill names it:

- `astro-tuning-method`: comparing variants, measuring the sky and a radial profile, and finding which stage caused a problem
- `astro-artifact-diagnosis`: a lookup from a symptom (such as haze around a galaxy) to its cause, a check and a fix
- `astro-background-and-noise`: background extraction, how dark the sky should be, the black point, and denoising the sky and the target differently
- `astro-stretch-and-contrast`: stretches, bright cores, local contrast without halos, saturation and stars

`setup.sh` does not link them. To use them, link each folder into your agent's skills folder. [skills/README.md](../skills/README.md) shows how.

## Agents that read AGENTS.md

Some coding agents do not load skills, but read an `AGENTS.md` file from the repository root. darkroom has one. It points them to `skill/SKILL.md` for image processing. It also gives the rules for work on the code itself.

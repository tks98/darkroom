# Using darkroom with an AI agent

`skill/SKILL.md` teaches an AI agent to run darkroom the way darkroom was developed. The agent runs one stage at a time on a new target and looks at the result of each stage before it continues. The skill follows the [Agent Skills](https://agentskills.io) format: a folder with a `SKILL.md` that has a `name` and a `description`. Any agent that loads skills from a folder can therefore use it. Claude Code is the only agent it has been used with.

The skill covers:

- surveying the subs and running `doctor` before promising anything
- what to check after each stage, and how to measure it (frames kept, sky evenness, the SPCC warning, noise before and after denoise, clipping)
- comparing two or three variants side by side before choosing a setting, and what each `finish` setting looks like when pushed too far
- choosing between the galaxy, cluster and nebula looks
- the known failures and their fixes, including leaving the StarNet Gatekeeper decision to you
- keeping site coordinates and device IDs out of anything shared

The agent needs to run shell commands. It should also be able to look at images. If it cannot, the skill tells it to report the measurements and to ask you to look at the previews instead.

## Installing the skill

`setup.sh` links the `skill` folder into an agent's skills folder as `darkroom`. By default that folder is `~/.claude/skills`, which Claude Code reads. For another agent, pass its skills folder. You can pass the option as many times as you need:

```sh
bash setup.sh --skill-dir path/to/agent/skills
bash setup.sh --skill-dir ~/.claude/skills --skill-dir path/to/other/agent/skills
```

`--no-skill` skips the link. If `<dir>/darkroom` already links to another darkroom checkout, `setup.sh` says so and does not change the link. To link it to this checkout, pass `--replace-skill`. Because the skill is a link, an update to the repo also updates the skill. With the skill installed, you only need to ask the agent to process a folder of subs.

## Agents that read AGENTS.md

Some coding agents do not load skills, but read an `AGENTS.md` file from the repository root. darkroom has one. It points them to `skill/SKILL.md` for image processing. It also gives the rules for work on the code itself. These rules cover how to run the tests, where things live, how to add settings, and what must never be committed.

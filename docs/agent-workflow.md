# Agent editing preview · Alpha 9

Try selective edits without granting a tool access to the project library. The same Rust code computes regional masks and image measurements for Mac and agent previews. This first implementation works on one snapshot at a time. It cannot run the pipeline, browse your projects or change the active edit.

## Create a snapshot on Mac

1. Open a finished project. Once rendering finishes, choose **File → Create Agent Snapshot**. Choose a private folder outside the project, exposures and calibration folders. Finder reveals a new directory.
2. Keep the directory private. It contains the full **uncropped** RGB16 photograph before regional edits, a checksum and the controls needed to reproduce the current crop and regional adjustments. The helper renders from the project intermediates. Earlier CLI overrides absent from the saved settings can produce a different starting image. Check the baseline.
3. Start the server using the snapshot directory. In the examples below, set `SNAPSHOT` to that directory. Use the installed `darkroom` binary or the bundled `/Applications/Darkroom Alpha.app/Contents/MacOS/darkroom-cli`.

```sh
darkroom mcp --session "$SNAPSHOT"
```

Configure the agent client to launch this process over standard input and output. For example, replace the placeholder path in the following configuration with the **absolute path** of the snapshot.

```toml
[mcp_servers.darkroom]
command = "/Applications/Darkroom Alpha.app/Contents/MacOS/darkroom-cli"
args = ["mcp", "--session", "/path/to/snapshot"]
```

The server has no network listener. Returned pixels can still go to the agent provider. Add `--metrics-only` to remove preview access and suppress images from comparisons. A client with separate shell or filesystem access can still read files it has permission to open.

## Try the tools

| Tool | Arguments and result |
| --- | --- |
| `darkroom_project` | No arguments. Returns snapshot revision, visible dimensions, controls and permissions |
| `darkroom_analyze` | Optional `settings`. Returns sampled measurements without images |
| `darkroom_preview` | Optional `settings`, `size` (64–1536, default 1024), `crop` and `mask` (subject, stars or background) |
| `darkroom_experiment` | One to three `variants` of absolute settings. Returns current first, then each independent variant. Optional common `size` (64–768, default 640) and `crop` |
| `darkroom_propose` | Available with `--proposal`. Supply `revision`, a short `name` and `settings`. Creates one JSON candidate |

Controls range from −1 through neutral 0 to +1. Each region has brightness and saturation controls. Use `subjectLight`, `subjectColor`, `starsLight`, `starsColor`, `skyLight` and `skyColor`. Omitted controls inherit their snapshot values. Compare moderate adjustments before stronger ones. Check for rings around stars and clipped cores.

Images are pixel-only JPEGs. A crop is `[left, top, width, height]` in pixels from the visible top left. Crops are returned at native resolution and both dimensions must fit the requested size. Overviews average the covered pixels. Measurements always describe the whole visible edit, including when requesting a small detail. Values are fractions. Median and upper are median and 99th percentile luminance, bright measures broad highlights, clipped counts pixels with any saturated channel and scatter estimates dark-area colour variation when enough samples exist.

### One call from a shell

```sh
echo '{"name":"tools/list"}' | darkroom agent --session "$SNAPSHOT"
echo '{"name":"darkroom_project"}' | darkroom agent --session "$SNAPSHOT"
echo '{"name":"darkroom_experiment","arguments":{"variants":[{"subjectLight":0.1},{"subjectLight":0.2,"skyColor":-0.15}]}}' |
  darkroom agent --session "$SNAPSHOT" --metrics-only
```

The one-shot CLI reads one line and returns JSON. Use `structuredContent` for numbers. Image blocks in `content` contain base64 JPEGs. The [MCP server](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) uses the same tool calls after initialization. It retains one decoded base and lazily caches one mask pair. Both modes limit each input line to 64 KiB. RGB16 snapshots are limited to 16,777,216 pixels and 128 MiB on disk. Requests run sequentially. Closing the process releases the session.

### Bring a candidate back to Mac

Start with `--proposal` followed by a **new** JSON file path in the private snapshot folder. Ask the agent to call `darkroom_propose` with the exact revision from `darkroom_project`. The tool can only create the chosen file once. It has no path argument. The new file contains settings, not pixels.

Choose **File → Import Agent Proposal** from the same project and edit. Darkroom regenerates the base, checks the revision and adds a named version without selecting it. Open **Versions** to review the result. A change to the source render, crop or controls requires a fresh snapshot or a return to the original edit. Use a unique name. A checksum detects mismatches but does not authenticate the author.

## Adapter boundary

[Experiment](../src/experiment.rs) takes normalized RGB pixels, regional controls and an optional crop in memory. It has no dependency on a display, a running app or an MCP client. The [desktop adapter](../src/agent/mod.rs) owns snapshot decoding, JSON and proposal files. The [native Mac adapter](../macos/Agent.swift) owns file pickers and version handoff. The manifest is version 1. Its SHA-256 over the exact JSON bytes is the revision. The parent is an opaque digest of project identity and current settings. The native history file stays private.

See the [roadmap](project-direction.md) for the remaining work on shared history, cancellation, automatic inspection sheets, library access and future platforms.

## Preview validation

On an Apple M1 Max, a local MCP SDK client requested a baseline and three regional edits on each of four pre-rendered fields with stars kept. One release run measured these request times after opening each snapshot. The overview includes the first mask calculation. The following calls reuse the masks. These single-run measurements exclude application launch, snapshot creation, initial decoding, remote model latency and export.

| Field | Four overviews, 480 px long side | Four matched 320 px native crops | Subject mask, 320 px long side |
| --- | ---: | ---: | ---: |
| M31 | 150 ms | 71 ms | 15 ms |
| M42 | 121 ms | 95 ms | 23 ms |
| M81 | 176 ms | 69 ms | 16 ms |
| M110 | 149 ms | 70 ms | 14 ms |

Each trial set subject brightness to 0.15, 0.30 or 0.65, star brightness to minus half that amount and background saturation to minus that amount. The strongest treatment showed dark rings around M31 stars. The overview alone made them easy to miss. A separate one-shot M31 CLI experiment with three subject brightness settings and default preview size peaked at 348 MiB resident memory.

On all four fields the native snapshot base matched the earlier unedited TIFF. Saving, reopening and rendering the mild proposal produced a byte-identical TIFF to applying the same controls directly in the Mac helper. On a Sonoma VM the packaged CLI compared three settings on an existing M31 project. Importing the candidate kept the active subject brightness at +30. Restoring the candidate changed it to +15. These checks cover selective edits only.

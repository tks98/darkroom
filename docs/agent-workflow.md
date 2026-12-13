# Agent editing preview · Alpha 9

Use the shared library for ongoing work or a standalone snapshot for a single edit. In both modes, the Rust engine measures the image and renders selective adjustments. An agent can propose a version. You choose whether to keep it. These tools cannot run the raw processing pipeline or change the active edit.

## Share selected projects on Mac

1. Open a finished project and choose **File → Share Project with Agents**. Confirm a short name you are comfortable disclosing. Only the projects you share are listed. The app keeps a private uncropped RGB16 copy, the crop and regional settings. Sharing follows new edits to this project. A new observing revision, changed source TIFF or moved project needs separate permission.
2. Choose **File → Copy Agent Configuration**. Paste the TOML into your MCP client's local configuration and reconnect. The clipboard contains local paths, so keep it private. The configuration launches the bundled CLI with `mcp --library` and a directory managed by Darkroom. The `--allow-proposals` option enables the inbox. Remove it for read-only use. Add `--metrics-only` to suppress visual output. No network listener or background service is needed.
3. Ask the agent to list shared projects, inspect one, compare two or three subtle treatments, check matched crops and propose a named version. The agent should use the exact revision it reviewed. The app can be closed during comparisons.
4. Open **Versions** in that project. Choose **Save Agent Version** to add a candidate without switching to it. Select the saved version to see the edit. Use Undo to return. **Discard Agent Proposal** clears an unwanted suggestion. There is one pending slot per project. If you edited the picture in the meantime, return to the same edit or discard the old suggestion and request another.
5. Choose **File → Stop Sharing This Project** or **Stop All Agent Sharing** to remove the shared pixels and pending proposals. The saved versions remain. Use Stop All for projects no longer in Recents. Removing a recent card or quitting the app does not revoke sharing.

A remote provider may receive any images or text an agent requests. Revocation blocks subsequent calls and prevents collecting a pending background result. It cannot recall previously returned material. The MCP server does not grant shell access. Separate filesystem permissions held by a client are outside these controls.

### Shared library calls

Call `darkroom_list_projects` with no arguments. Each entry has an opaque `project` ID, approved `title` and `revision`. Include that `project` ID in every project tool call. The server checks permission each time, keeps one decoded snapshot and reloads on revision changes. The app updates the shared manifest after a successful render. It can reuse the neutral TIFF when only the crop or regional settings changed. Allow time for the update before requesting another comparison. The app independently renders and verifies the source when you save a candidate.

Use `inspect: true` on `darkroom_experiment` for matched sheets, omitting `size` and `crop`. Each sheet shows an overview above native-scale patches selected for high mean brightness, high contrast and a quiet background, from left to right. The reference determines all three positions. The response includes their coordinates. These are statistical samples, so check that they cover your subject. Small fields can repeat a patch.

For an asynchronous comparison on MCP, call `darkroom_start_experiment` with the same arguments. Pass the returned `job` token and an `action` of `status`, `pause`, `resume` or `cancel` to `darkroom_job`. This control call takes no project ID. Progress counts the baseline and variants. Pause and cancel take effect between renders. Collect the complete result once before starting another request. Closing the connection discards unfinished comparisons. Resume is limited to a paused job in the same connection.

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

The one-shot CLI reads one line and returns JSON. Use `structuredContent` for numbers. Image blocks in `content` contain base64 JPEGs. The [MCP server](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle) uses the same tool calls after initialization. It retains one decoded base and lazily caches one mask pair. Both modes limit each input line to 64 KiB. RGB16 snapshots are limited to 16,777,216 pixels and 128 MiB on disk. The server processes one comparison at a time. Closing the process releases the session.

### Bring a candidate back to Mac

Start with `--proposal` followed by a **new** JSON file path in the private snapshot folder. Ask the agent to call `darkroom_propose` with the exact revision from `darkroom_project`. The tool can only create the chosen file once. It has no path argument. The new file contains settings, not pixels.

Choose **File → Import Agent Proposal** from the same project and edit. Darkroom regenerates the base, checks the revision and adds a named version without selecting it. Open **Versions** to review the result. A change to the source render, crop or controls requires a fresh snapshot or a return to the original edit. Use a unique name. A checksum detects mismatches but does not authenticate the author.

## Adapter boundary

[Experiment](../src/experiment.rs) takes normalized RGB pixels, regional controls and an optional crop in memory. It has no dependency on a display, a running app or an MCP client. The [desktop adapter](../src/agent/mod.rs) owns snapshot decoding, JSON and proposal files. The [native Mac adapter](../macos/Agent.swift) owns file pickers and version handoff. The manifest is version 1. Its SHA-256 over the exact JSON bytes is the revision. The parent is an opaque digest of project identity and current settings. The native history file stays private.

See the [roadmap](project-direction.md) for the remaining work on shared history, processing jobs and future platforms.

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

### Shared library checks

A local MCP client listed four explicitly shared fields, paused and resumed a three-variant comparison for each, read matched inspection sheets, and submitted a candidate per field. The Sonoma VM test used the packaged CLI on a real multi-night M31 edit. **Versions** offered the incoming suggestion alongside an earlier saved version. Saving left subject brightness at +30, restoring the suggestion changed it to +18, and Undo returned to the starting edit. Stopping sharing removed M31 from the agent listing. The automated suite also checks revocation during a background comparison.

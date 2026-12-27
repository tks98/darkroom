# Agent workflow · Beta 2

Use the current source build or the bundled executable at `/Applications/Darkroom Beta.app/Contents/MacOS/darkroom-cli`. Quote the path in a shell. The stable v2.0.0 CLI predates MCP. The Windows MSI contains a private workspace helper. Build the [current CLI](install.md#install-from-source) separately for MCP on Windows. Mac library grants and edit history are specific to the Mac app.

See [Mac project sharing](../macos/README.md#agent-editing-preview) for the handoff and [before and after](../macos/README.md#one-editing-session) to check a proposed version in the editor.

## Process a new project

Launch the CLI as a local MCP stdio server. Set the input and destination yourself in the client configuration. Use the bundled `darkroom-cli` on Mac or the standalone Rust binary. The output directory must be new, outside both input trees. Allow disk space for intermediates.

```sh
darkroom mcp --source "$LIGHTS" --output "$NEW_PROJECT" --darks "$DARK_LIBRARY"
darkroom mcp --source "$PHOTO" --output "$ANOTHER_NEW_PROJECT"
```

Each command authorizes one project, including writing the processed files. Only approve trusted folders. A folder grant includes its visible subfolders. Select original folders without symbolic links. Without `--darks`, no dark library is searched. Set up the models and star profiles before full processing. Colour calibration can download Gaia data for the field. Stars stay in the image. Keep configuration, logs, FITS, project files and paths private. A connected provider can see requested measurements and previews. `--metrics-only` disables visual responses and separate exports. Processing still creates local project outputs.

1. Call `darkroom_inspect_source` with `{}`. If it lists groups, choose one by zero-based `group` and repeat inspection. For lights, page through `darkroom_frames` with `offset` in steps of 100. Check the compatible count, calibration match and flags. A flagged light is a review suggestion.
2. In the Beta 3 source build, if you exclude frames, first call `darkroom_inspect_source` again on the selected group with just `{"excluded":[2,5]}` (substitute your indices). Check the revised dark match and temperature difference. Use the **new** digest and the same indices for processing. Pass the returned `digest` to `darkroom_process`. For lights, optional fields are `look` (galaxy, nebula, cluster), `mode` (recommended, detail, integration) and `excluded` (zero-based frame indices). Defaults use the suggested look and recommended stacking. For a file, pass `image_mode` following the [import guide](../macos/README.md#import-a-photograph). Use `linear` for full processing, `stretch` for clean linear data, or `display` for finished photos. JPEG and PNG require display. Ask when unsure.
3. Poll `darkroom_processing` with `{"action":"status"}` until complete. To stop use `cancel`. When resumable, use `resume` on the same connection with unchanged files. Closing the server stops the worker. After disconnect, use a fresh destination for another run.
4. Inspect the processed image with `darkroom_analyze`, `darkroom_preview` and the comparison tools below. Call `darkroom_export` with `{"format":"tiff","settings":{"subjectLight":0.1}}` or choose `jpeg`. Each export writes a fresh file in the approved project. Omit settings for the unchanged result. Open the project folder in the Mac app to continue from the processed base. Separate exports do not modify version history.

## Edit an existing project


Use the shared library for ongoing work or a standalone snapshot for a single edit. In both modes, the Rust engine measures the image and renders selective adjustments. An agent can propose a version. You choose whether to keep it. These tools cannot run the raw processing pipeline or change the active edit.

## Shared editing on Mac

The Mac helper and agent experiments now render local edits with the same Rust code. The helper's `--controls` response describes version 1 of the shared local controls. MCP clients should continue using tool discovery and supply only keys they intend to change. An omitted setting inherits the active value. Manual mask mode accepts only the integers −1, 0 and 1. Reopen and share a moved project explicitly. History recovery does not transfer an agent grant.

## Curves and masks

The [Mac curves panel](../macos/README.md#curves-and-levels) shows how these controls affect the image.

Use these absolute settings in previews, experiments, proposals and source exports. Unspecified values inherit the active edit. The default is zero for every new key.

- `curveRGB1`, `curveRGB2` and `curveRGB3` adjust the output at 25%, 50% and 75% input. Values from −1 to 1 shift each knot by up to 12 percentage points. Replace RGB with Red, Green or Blue for individual channels. The renderer uses straight segments with fixed endpoints.
- `levelBlack` and `levelWhite` range from 0 to 1 and move the respective endpoints inward by up to 49 percentage points. Levels apply first. A white setting of 0.01 puts the white point at 99.51%. Inspect bright stars and the background for clipping.
- `maskMode` selects global (0), inside (1) or outside (−1) for levels and curves only. `maskX` and `maskY` locate the centre from −1 to 1 across the uncropped frame, left to right and top to bottom. `maskRX` and `maskRY` are fractions of full width and height from 0 to 1. Zero selects a quarter-frame radius. `maskFeather` varies from −1 (hard edge) to 1 (soft across the whole radius). Request `"mask":"manual"` in a preview to see the weights.

Compare the same curve globally and inside a centred ellipse on a neutral session.

```json
{"name":"darkroom_experiment","arguments":{"inspect":true,"variants":[{"curveRGB1":0.2,"maskMode":0},{"curveRGB1":0.2,"maskMode":1,"maskRX":0.4,"maskRY":0.27}]}}
```

## Detail experiments

Use `subjectDetail` for the [detail control](../macos/README.md#detail-and-restoration).
It inherits the current value unless explicitly set. Older snapshots start
at zero. A positive value adds local contrast to extended structure and a
negative value smooths fine luminance noise. The Mac slider displays 100
times the agent value. Compare independent treatments with this tool call.

```json
{"name":"darkroom_experiment","arguments":{"inspect":true,"variants":[{"subjectDetail":0},{"subjectDetail":0.45},{"subjectDetail":-0.35}]}}
```

Check a native crop around stars as well as a quiet area. The subject mask
shows extended light. Detail also protects the neighbourhood of stellar peaks.
Watch for halos and visible grain. Lower noise can also mean lost structure.
The guide can return more than three suggestions. Send at most three variants
per experiment and retain the same reference and crop between batches.

## Guided finishing

Call `darkroom_analyze` on the current edit. In `renders[0]`, read `metrics`,
`regions` and `treatments`. Each entry in treatments is a separate absolute
setting for an untouched selective control. An empty object is a valid
result. For example, try `{"subjectLight":0.18}` as one variant if offered.
Halve the value for a gentler trial. Do not apply all recommendations together
without comparing them. The Mac guide also offers global controls outside
the selective editing API.

Use the original region arrays as `crop` in subsequent preview calls. Each
array is [left, top, width, height] relative to the visible crop. Highlights,
Detail, Sky and the four corners are always available. Stars requires a
compact peak. These are sample locations, not object identifications.
Compare colour and texture at the same scale and check clipping. Measurements
and region coordinates remain available in metrics-only mode.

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
3. Start the server using the snapshot directory. In the examples below, set `SNAPSHOT` to that directory. Use the installed `darkroom` binary or the bundled `/Applications/Darkroom Beta.app/Contents/MacOS/darkroom-cli`.

```sh
darkroom mcp --session "$SNAPSHOT"
```

Configure the agent client to launch this process over standard input and output. For example, replace the placeholder path in the following configuration with the **absolute path** of the snapshot.

```toml
[mcp_servers.darkroom]
command = "/Applications/Darkroom Beta.app/Contents/MacOS/darkroom-cli"
args = ["mcp", "--session", "/path/to/snapshot"]
```

The server has no network listener. Returned pixels can still go to the agent provider. Add `--metrics-only` to remove preview access and suppress images from comparisons. A client with separate shell or filesystem access can still read files it has permission to open.

## Try the tools

| Tool | Arguments and result |
| --- | --- |
| `darkroom_project` | No arguments. Returns snapshot revision, visible dimensions, controls and permissions |
| `darkroom_analyze` | Optional `settings`. Returns measurements, reference regions and suggested selective settings without images |
| `darkroom_preview` | Optional `settings`, `size` (64–1536, default 1024), `crop` and `mask` (subject, stars or background) |
| `darkroom_experiment` | One to three `variants` of absolute settings. Returns current first, then each independent variant. Optional common `size` (64–768, default 640) and `crop` |
| `darkroom_propose` | Available with `--proposal`. Supply `revision`, a short `name` and `settings`. Creates one JSON candidate |

Controls range from −1 through neutral 0 to +1. Each region has brightness and saturation controls. Use `subjectLight`, `subjectColor`, `starsLight`, `starsColor`, `skyLight` and `skyColor`. The subject also supports `subjectDetail`. Omitted controls inherit their snapshot values. Compare moderate adjustments before stronger ones. Check for rings around stars and clipped cores.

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

See the [roadmap](project-direction.md) for the remaining work on shared history, multi-night agent revisions and future platforms.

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

## Alpha 10 validation

On Apple silicon, the MCP client processed 36 real lights each from multi-night M31 and M42 sessions with matched darks. M31 was cancelled after stacking and resumed on the same connection. Analysis, direct preview, a selective JPEG edit and a neutral TIFF export succeeded on each project. Both neutral exports matched their respective final TIFFs byte for byte. These were samples of the sessions.

Separate imports covered full-size M81 and M110 Seestar RGB FITS stacks through background extraction, Gaia colour calibration, denoising and stretch. A stretched M31 TIFF survived display import byte for byte. A multi-night M42 stack went through stretch and finish only.

In a Sonoma VM, the local disk image passed its checksum and signature checks. The app opened M42 FITS and a small M31 JPEG. The native M42 export matched the VM project exactly. Comparing the same FITS input through the packaged helper on the host, 9 of 15,576,480 colour samples differed by at most 2 out of 65,535. The cause is unconfirmed. The bundled MCP server also processed the JPEG and exported an identical copy of its final TIFF.

## Alpha 11 validation

The Mac helper and MCP client agreed on region coordinates and suggestions
for five inputs. Eleven selective trials matched the helper’s sampled
measurements within 0.0000001. M31 and M42 used the 36-light samples above.
The other inputs were the M81 and M110 RGB stacks and a full multi-night
M42 stack processed with stretch and finish.

| Preview | Observed change |
| --- | --- |
| Subject light +0.18 on M31 and M42 samples | 99th percentile luminance rose by 1.73 and 2.48 percentage points with no increase in sampled clipping |
| Sky colour −0.22 on M81 and M110 | Dark colour variation fell by 1.58 and 0.71 percentage points |
| Colour smoothing 0.55 on M110 | Dark colour variation fell by 1.41 percentage points. Sampled clipping rose by 0.0035 percentage points |
| Highlight compression 0.30 on the full M42 stack | Sampled clipping fell from 0.073% to 0%. The core looked cooler in the preview |

The Sonoma VM ran the packaged app on a small M31 JPEG and the full M42
stack. Checks included matched inspection, switching treatments, cancellation,
applying a selective edit and undoing it.

## Sky identification

After a `--source` job completes, call `darkroom_sky` with `{}`. It returns the frame dimensions, approximate arcseconds per pixel, catalogue objects at pixel positions measured from the top-left edge, constellation segments and star-match counts. Object names reveal the target even with metrics-only access. Treat deep-sky entries as predicted positions. Avoid claiming a detection from a label alone.

This tool uses local data only. Install the [optional catalogue](../macos/README.md#explore-the-sky) in the app or with `darkroom sky --work WORK --download` with permission. Unsupported projects return an error. Library and snapshot sessions do not offer sky identification. For a region use the CLI with `--crop X Y WIDTH HEIGHT` to get crop-relative positions.

On real projects the full-frame checks confirmed 5 of 6 catalogue stars on M31, 18 of 24 on M42, 6 of 6 on M81 and 6 of 6 on M110. M81 needed a fresh local solve with 45 Gaia matches. A stretch-only M42 project recovered with 206 matches. These narrow fields contained no constellation segments, so line clipping was checked synthetically.

## Alpha 12 validation

The Mac helper rendered the same five inputs as Alpha 11. At zero detail,
all five TIFFs matched the originals byte for byte. Across Enhance (+0.45),
Smooth (−0.35) and a stronger +0.90 trial, all RGB samples at pixels with a
star-mask weight above 0.98 were unchanged. No additional channel reached
full scale. Lower-confidence stars and halos are outside that guarantee.

| Image | Change in local contrast with Enhance | Full render |
| --- | ---: | ---: |
| M31 sample | +4.2% | 0.64 s |
| M42 sample | +6.4% | 0.53 s |
| M81 RGB stack | +5.7% | 0.64 s |
| M110 RGB stack | +7.2% | 0.55 s |
| M42 multi-night stack | +6.7% | 0.37 s |

Local contrast here is the mean absolute luminance difference between
horizontal pairs six pixels apart where both subject weights exceed 0.8.
This measures contrast, including any noise, and cannot establish an
increase in optical resolution. Just 0.42% of the M81 frame passed that
subject threshold. Times are single runs on an M1 Max, including helper
startup and rendering the existing finish settings. Other builds were
running, so these are indicative timings.

The MCP client opened Alpha 11 snapshots and matched the Mac helper’s sampled
metrics within 0.0000001 for the 15 detail trials. The Sonoma VM opened the
packaged build on an existing M42 project. Smooth and Enhance rendered in the
comparison view, the applied +45 edit survived relaunch, and Undo restored
the prior state.

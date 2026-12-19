# Darkroom for Mac · Beta 1 (Build 22)

For Apple silicon running macOS Sonoma 14 or later. Read [installation options](../docs/install.md#darkroom-for-mac) and [release notes](../docs/releases/macos-0.1.0-beta.1-build.22.md) before opening existing projects. Older builds may be unable to read updated histories. Back up your projects first.

[First launch](#first-launch) · [Stack a folder](#from-exposures-to-a-photograph) · [Import a photograph](#import-a-photograph) · [Add another night](#living-projects) · [Build from source](#build-from-source)

The beta has separate app preferences. It shares the local project library, history and model cache with the development build. Close other instances before testing and use fresh projects.

**Build 22** fixes a vertical flip in early Seestar previews. It also cleans up partial model downloads if the helper exits unexpectedly during setup, shows activity during the first denoising batch and gives a clearer explanation for duplicate nights. See the [Sonoma review](../docs/beta-ui-review.md#sonoma-1461-builds-21-and-22).

**Build 21** recognises S50 light folders and linear RGB FITS with the matching camera, filter and pointing headers. For older projects see [S50 settings](../docs/tuning.md#cameras). New mosaic stacks automatically trim shallow edges. The wider canvas is saved as `stack_full.fit` when cropped.

Build 20 labels exposure time separately from processing time. Choose a **Processing preset** before stacking and a finishing **look** afterwards. Adding a night keeps the existing project and its edits. VoiceOver reports whether each processing step is complete, in progress or waiting.

Build 19 keeps failed JPEG and TIFF exports out of the destination filename. If a disk fills up, free space and try the same name again. Resume identifies missing source, project and calibration locations. Escape closes idle Setup and Compare Nights.

Build 18 adds **File → Open Folder** (⌘O), protects frame selections against accidental drops and keeps export actions visible while browsing looks. See the [Beta 1 UI review](../docs/beta-ui-review.md).

Build 17 adds processing previews and recognises exposure folders from Open. Narrow canvases use a zoom menu to leave room for Versions.

Build 16 checks for uneven background colour and uses stronger sky denoising on new automatic broadband galaxy imports, including supported linear Seestar stacks. It leaves saved recipes alone. Processing again can rerun colour calibration with stricter Gaia checks. Use a separate project to compare an older finish with a fresh import.

## Edit history and recovery in Beta 1

The editor keeps undo steps and named versions in Application Support, separate from the originals. **File → Show Edit History in Finder** reveals the private history location. Back up this folder as well as the project. A version still needs the original project files to render.

- Beta 1 creates a recovery copy when it opens a valid earlier history and updates the copy with each save. A missing or unreadable primary file triggers automatic recovery and a message. The app keeps damaged or incompatible data in a separate `.recovery` file. If neither copy loads, it warns you before you continue with the unedited image.
- If another instance changes the primary file, saving from a stale session is blocked. Export the current result to a fresh file if needed, close other instances and reopen the project.
- Open a project in Beta 1 before renaming its folder. On supported Mac volumes, reopening the renamed folder can recover edits when the old folder is gone and the original final TIFF and settings still match. Copies and cross-volume moves have different file identities. Keep the old history and export an independent TIFF before moving between disks. Share the new project separately if you want agent access.

The editor keeps one finished image and its automatic masks available for quick local adjustments. It checks the input files and resolved Finish settings before reuse and releases an idle helper after 30 seconds. See the [preview measurements](../docs/performance.md#beta-1-editing-previews).

## First launch

Darkroom checks the processing engine, Metal support, camera colour profiles and optional StarNet installation. For automatic processing it uses GraXpert 1.0.1 for background correction and GraXpert 3.0.2 for noise reduction. Both models run locally. A Mac without an available GPU can still stack on the CPU.

1. Choose **Download files** to get missing models and profiles. A fresh installation needs about 696 MB for the two models plus the Siril profile database. Darkroom can reuse files already installed by GraXpert and Siril. You do not need either application.
2. Wait for the checks to finish. Downloaded models are checked by size and SHA-256. The downloaded Siril database is checked against a pinned digest. Setup also reads the Seestar sensor, filter and white-reference curves from the selected database. See [models and data](../docs/install.md) for licensing and cache locations.
3. Choose **Continue** when the three files show Ready. Darkroom remembers successful setup. Use the gear button or ⌘, to reopen it. **Later** lets you browse now. Processing fetches missing files on demand, and setup returns on your next launch if unfinished.

**Stop after this file** finishes the current download before pausing. Check your connection and disk space if a transfer fails, then choose **Retry download**. If a file fails validation, use **Review in Finder**, move it aside and choose **Check again**. Keep the original until you have verified the replacement.

**StarNet is optional.** Without it, processing keeps stars in the photograph. To add separate star controls after first launch, open **Setup** with the gear button, expand **StarNet**, follow the official download link and review the licence yourself. Select the extracted Mac command-line folder with **Choose folder**. You can return to automatic detection for [StarNet installed with the CLI](../docs/install.md#starnet). Setup neither accepts the licence nor changes macOS security settings.

The first colour calibration for a field can take longer while Darkroom downloads the matching Gaia star data. Keep your connection available for this step. The optional deconvolution model is outside the beginner workflow.

## Import a photograph

Drop one file or choose **File → Import** (⌘I). Each import creates a separate project under Pictures/Darkroom. Use **Open folder** for existing work. Only original Seestar S30, S30 Pro and S50 light folders support adding nights.

| Input | What to choose |
| --- | --- |
| Linear RGB FITS or TIFF stack | **Process a linear stack** removes gradients, denoises and stretches. Gaia colour calibration runs only for recognized Seestar camera and filter headers with pointing information. Other stacks retain their existing colour calibration. |
| Cleaned and calibrated linear RGB | **Stretch only** starts at stretch, then finishes. |
| Stretched FITS or TIFF | **Edit an already stretched image** keeps display brightness. Floating-point display samples must be in 0–1. |
| JPEG or PNG | **Open in editor** skips stacking and stretching. |

The app asks about FITS and TIFF because the file type alone cannot establish linearity. FITS requires three colour planes and defaults to bottom-up unless ROWORDER says TOP-DOWN. Import Bayer lights as a folder. Flatten transparency first. Use standard RGB colour because custom ICC profiles are not converted. The limit is 32 Mi pixels, up to 65,535 per side. Full processing needs at least 256 pixels per side.

[Process an approved input with an agent](../docs/agent-workflow.md) using the bundled darkroom-cli. Existing sharing permissions stay separate.

## Agent editing preview

Use **File → Share Project with Agents** for ongoing edits. **Copy Agent Configuration** provides local MCP settings. Review incoming candidates under **Versions**. Stop sharing from File to revoke access and remove the shared copy.

For a one-time handoff, use **File → Create Agent Snapshot** to prepare an isolated copy of the full uncropped picture and selective controls. Keep the snapshot private. The bundled Rust CLI supports a local MCP session or a single JSON call. **File → Import Agent Proposal** adds a verified suggestion to Versions without changing the current edit. See the [agent workflow](../docs/agent-workflow.md) for setup, limits and privacy.

## Curves and levels

Choose **Looks → Curves and Levels** (Shift-Command-U), or open **Advanced → Curves, levels & mask**. The Basic controls are unchanged.

- Start with RGB. Drag one of the three dots up to brighten or down to darken shadows, midtones or highlights. The points stay at 25%, 50% and 75% input. Use + and − for small steps. Switch to Red, Green or Blue to adjust one channel.
- Drag the orange markers or use the Black and White sliders. Levels remap the input range before the RGB curve and individual channel curves. They operate after Finish and automatic selective edits. The graph shows the selected curve over a sampled logarithmic histogram of the preview. Small bright stars can disappear in the sample. Moving either endpoint inward can permanently clip detail in an exported copy. Check at 100%.
- Choose **Draw ellipse** (D) and drag across the photograph. White in **Show mask** (M) receives the adjustment. Increase Feather to soften the edge. Use Inside (1), Outside (2) or Global (0). Invert (I) swaps inside and outside. One ellipse controls this set of curves and levels. Drawing another replaces it. It stays fixed on the original image through editor crops.
- Turn off the mask, compare with B and choose Apply for a single undoable edit. Reset channel clears just that curve. Reset all clears the curves, levels and ellipse. Cancel discards the draft.

Earlier histories load with neutral curves. Avoid editing an upgraded project with an older alpha. Older builds may discard settings they do not recognize.

## Explore the sky

Open a processed project and choose **View → Explore the Sky** (Shift-Command-X) or click the sparkles beside Versions. On first use, approve the optional 9 MB [D3-Celestial catalogue](https://github.com/ofrohn/d3-celestial/tree/7e720a3de062059d4c5400a379146a601d9010e0/data). Darkroom downloads seven fixed files from GitHub, checks their lengths and SHA-256 hashes and caches them locally. Your image and pointing stay on your Mac.

Click a label or list entry to centre it at 3×. Toggle deep-sky objects with D and bright stars with S. The list includes object types and magnitudes where available. A catalogue entry can be too faint to see. Labels that would overlap may be omitted. The constellation name describes the centre of the frame. The lines control is available when a figure or boundary crosses the image.

Press E to save a separate annotated JPEG of the full edited crop, including the enabled layers. Zoom only changes the preview. The labels reveal your target. The export excludes source metadata and leaves the project untouched.

Darkroom checks a TAN plate solution against bright stars in the image. When needed, it can try another solve using a matching linear image and previously cached Gaia data. This affects the overlay only. A weak solution, missing project files, a finish-stage crop that changed the dimensions, or a frame above 32 megapixels can prevent identification. Use the editor for cropping. A standalone JPEG has no usable plate solution.

## Detail and restoration

Open **Looks → Selective Edits** (⇧⌘M) and select **Subject**. At 100%,
compare a dust lane or nebula edge with a nearby star and a smooth area.
Press **B** to move the comparison divider into view.

- **Enhance** (D) sets Detail to +45. It increases local contrast in extended
  light where two scales agree. Check whether grain becomes more visible.
- **Smooth** (S) sets Detail to −35. It reduces fine luminance fluctuations.
  Ease back towards zero if faint texture disappears.
- **Neutral** clears Detail. The slider covers −100 to +100. Apply saves
  the adjustment with your current crop and other edits in one undo step.

**Guide** (⌘J) can offer Enhance structure on a dim subject with room in its
highlights. The guide skips this suggestion if global sharpening is active.
No detail adjustment is applied automatically. Show mask displays the general
subject selection. Detail further protects compact stars and their surroundings,
deep shadows and bright cores. On small subjects or crowded star fields the
effect may be subtle. Images under 25 pixels on either side bypass this pass.

The adjustment works on existing display pixels. It cannot reconstruct
missing information or correct tracking blur. The optional linear deconvolution
stage remains separate. Alpha 12 reads earlier histories and named versions
with Detail at zero. Back up histories before testing with older builds.

## Selective edits

Open a finished project and choose **Selective edits** in the inspector or **Looks → Selective Edits** (⇧⌘M).

1. Choose **Subject**, **Stars** or **Background** with the buttons or keys 1–3. Press **M** to inspect the mask at Fit or 100%. White receives the full adjustment, grey receives a fraction and black stays unchanged.
2. Move **Brightness** or **Saturation** to return to the photograph. Try a small subject lift and lower background saturation. The − and = keys change brightness in steps of 15. Switch regions to combine adjustments. **Reset region** clears all controls for that region.
3. Press **B** to compare against the edit you started with. **Apply** saves all three regions as one undo step. **Cancel** discards them. Only the rendered photograph can be applied or exported.

The Rust helper finds compact peaks and extended light from full-resolution pixels on this Mac. It needs no download or StarNet. The subject includes all extended light, so a second galaxy can be selected too. Bright star halos, small galaxy cores, gradients and faint nebulosity can confuse the masks. Check them before making large changes.

Masks are computed after global adjustments and before cropping. Changing looks keeps the regional controls but can change which pixels they affect. Adding a night recalculates the masks on the new stack. With selective edits active, the app waits for a full render instead of showing an approximate Metal draft. Neutral settings skip mask processing.

Alpha 8 opens Alpha 7 histories and named versions with regional controls at zero. Back up the history before testing. Older builds cannot safely edit a history saved by Alpha 8.

## Living Projects

Open a finished Mac import and choose **Nights → Add observations** (⇧⌘A).
Select the new night's folder or a collection that includes earlier lights.
The app matches the target, camera, dimensions, Bayer pattern, filter,
exposure and gain. Only new compatible lights appear in review. It skips
copies and previously excluded frames. If there are no additions, the
existing project stays open.

1. Check the number of previous and new exposures. The previous count is
   the original selection before registration. Every update runs registration
   and quality checks again, so the final integration time can change.
2. Review new frames, calibration and the stacking mode. Darkroom starts
   with the previous look and mode. It chooses one master dark for the
   combined session. Check the temperature warning, especially across seasons.
3. Choose **Create revision**. Darkroom restacks the selected originals
   into a fresh project folder. Leave the earlier project, lights and
   calibration files connected. Each revision needs space for its own
   intermediate images. The exposure links take very little space.
4. Choose **Compare nights** (⌘Y) to view the processed results side by
   side. Pick a different revision at the top left. **100%** sets both
   views to native pixels. Pan each independently because framing and
   orientation can change. The views are not registered to each other.
5. Press **E** to compare current edits including crops. **Open compared
   revision** (O) reopens the other project with its own undo history and
   named versions. You can also reopen either folder from the library.

**Edits and revisions.** A revision is a new stack. A named version is a
set of edits on one stack. With the same starting look, you can carry
compatible changed controls into the new revision as one undoable edit.
The crop resets to the full new frame. Named versions stay with their
original stack. Changing the starting look uses fresh adjustments.

**Storage and recovery.** Each new project records the selected paths,
exclusions and preceding project locations in its private import record.
Keep those folders in place. Earlier revisions are available from the
latest project even if they fall out of Recents. When looking forward
from an older revision, the comparison list includes descendants still in
Recents. Reopening a project elsewhere may still allow viewing while
disabling updates. The app refuses updates when it cannot verify an earlier
selection or recipe. For older Mac imports without an explicit file list,
use a separate new night folder and leave the original folder unchanged.
CLI-only projects without an import record can be edited but cannot yet
accept another night through this workflow.

### Real-session checks

Each row started with a single night, then added the remaining nights one
at a time. Counts show the cumulative number of frames after registration
and quality filtering. Recommended mode used a master dark and kept stars.

| Target | Nightly lights added | Frames retained after each run |
| --- | --- | --- |
| M31 | 404 + 487 + 576 | 358 → 715 → 1,178 |
| M42 | 301 + 515 | 265 → 703 |
| M81 | 191 + 70 | 168 → 211 |

For each target the last revision matched the SHA-256 digests of both
`stack.fit` and `final.tif` from the single-folder Alpha 6 run. The prior
stack, TIFF, settings and import record remained unchanged. Updates sort
by original filename with a full-path tie-breaker so the M81 and NGC 3031
labels follow the same order as a combined folder.

On a Sonoma VM, the app reopened an Alpha 6 project with 58 selected lights
and two manual exclusions. Adding 12 new lights produced a 70-frame input
and increased the final stack from 49 to 57 frames. The previous TIFF
checksum and named version survived the update. On the host, adding seven
files to an existing 20-light folder correctly offered only those seven.

## Smart stacking

Drop a collection of original Seestar exposures. Darkroom searches nested
folders for `Light_*` FITS files, skips hidden and calibration folders and
counts existing `Stack*` FITS separately. A stack alone cannot be restacked.
Groups use the target name (including common aliases), camera, dimensions,
Bayer pattern, filter, exposure and gain. The first screen shows candidate
file counts. Choose a group to remove duplicates and inspect its pixels.
**Other targets** returns to the group list. Each run creates one project.

Observation times use FITS `DATE-OBS` in UTC. A gap of at least six hours
starts a new session, so crossing midnight alone doesn't split a night.
Undated frames appear together. Uncheck sessions or choose **Review frames**
(⌘R) to see individual exposures. The monochrome thumbnails use an independent
stretch. Compare the sky measurements for brightness. Check unusually wide
stars, low roundness, few stars or a bright sky before excluding anything.
These are warnings, and a bright nebula can also raise the sky measurement.

Click a card to toggle inclusion. With keyboard navigation on, use Tab and Space. **Exclude warnings** (⇧⌘X) removes all
flagged frames from the selection. **Include all** resets it. **Cancel**
discards the changes and **Done** keeps them. The selection time is an upper
bound before registration. No frames are deleted.

| Mode | Weighted star width | Roundness |
| --- | --- | --- |
| Recommended | Best 90% | Best 90% |
| Maximum detail | Best 75% | Best 85% |
| Max integration | All | All |

A registered frame must pass both cuts. Ties remain. All modes still require
registration and use pixel rejection. Maximum detail may trade faint signal
for sharpness. Max integration can admit more blur or sky glow.

When the source folder alone cannot describe the selection, Darkroom creates
an ordered set of symbolic links in the project's `Exposures` folder.
Keep originals connected at their existing paths. Do not edit the links.
Recovery checks the selection, recipe and source files. Contact sheets are
temporary and never stored in the library. The project still contains private
paths and metadata.

### Validation on Apple silicon

Using the same compatible master dark with star separation off, Recommended
matched fresh Alpha 5 runs byte for byte for both `stack.fit` and `final.tif`.

| Target | Sessions | Lights | Warnings | Frames used |
| --- | ---: | ---: | ---: | ---: |
| M31 | 3 | 1,467 | 92 | 1,178 |
| M42 | 2 | 816 | 15 | 703 |
| M81 | 2 | 261 | 70 | 211 |

On the same 261 M81 lights, Maximum detail kept 160 and Max integration
kept 261. The check verifies selection behaviour. No mode guarantees a
better photograph for every sky or subject.

On the Sonoma VM the packaged app opened 60 real M31 lights. Excluding
two thumbnails left 58 project links. Recommended retained 49 frames.
The exported 1,999 × 3,656 16-bit TIFF matched the project TIFF byte for byte.

## From exposures to a photograph

1. Drag a Seestar S30, S30 Pro or S50 folder onto the window, choose **Import** (⌘I) or use **Open folder** (⌘O). All three recognise a finished project automatically. Use the original Light FITS files. You can include multiple targets and nested night folders. Choose one compatible group to process. Keep the exposures connected throughout processing.
2. Review the camera, frame count and suggested processing preset. The exposure total is the time the camera collected light. The count excludes repeated links to one file and exact copies of Seestar lights identified by their FITS creator card. Matching filenames alone never exclude a light. Quality flags are advisory. The stacker decides which frames to use. Common catalogue names select a processing preset. For an unknown subject the LP filter suggests Nebula and other filters suggest Galaxy. Use Cluster for a star field.
3. Darkroom checks for a `darklibrary` inside the import root and exposure folders, their parents and grandparents, plus the last successful library on this Mac. It selects the closest temperature among compatible darks. A manually chosen folder takes precedence. Choose another library or skip dark calibration if needed. Check the temperature warning when the closest match differs by more than 5 °C. Star separation is optional and requires an already installed, runnable [StarNet](../docs/install.md#starnet). Without it the app keeps stars in the image.
4. Choose **Process**. The default destination is a new project under Pictures/Darkroom. You can choose a different parent outside the raw and calibration folders. Allow disk space for intermediates and network access for missing models, colour calibration data and Gaia catalogue queries. Processing runs locally. The app shows the current step and elapsed time since you chose Process or Resume. The percentage tracks the current operation (exposures checked, rows combined or noise reduction tiles processed). It starts again for each operation. Steps without a measurable total show an activity bar. While stacking, the preview shows a single exposure from inspection. It then shows the latest available stage result. Darkroom brightens linear previews temporarily to reveal detail. The caption identifies the image shown, while the checklist shows the work in progress. Quick steps can pass without a preview. Use **Cancel** during inspection or **Stop and save progress** during processing. Escape also stops the current operation.
5. When processing finishes, check how many frames made it into the image and the total exposure time. Choose **Looks** (⌘K) to see **Natural**, **Balanced**, **Dramatic**, **Soft glow** and **Vivid**. Moving the pointer highlights a card and leaves the canvas unchanged. Click to apply or press ⌘1 through ⌘5. The full render runs after selection. Selecting a look replaces finish adjustments and keeps your crop. **Continue editing** opens the sliders. **Looks** returns to the choices.
6. Choose **Crop** to adjust the frame. The margin around the crop grid lets you see the entire outline. Reset selects every pixel. Pick an aspect ratio, move the size slider and drag the grid into position. **Reset** restores the full processed frame. **Apply crop** records one undoable edit. Reopen Crop to move or expand it.
7. Choose **File → Export JPEG for Sharing** (⌘E) or **Export 16-bit TIFF** (⇧⌘E). The toolbar offers both formats. The save panel starts in **Pictures → Darkroom Exports** and adds a number if the suggested name is taken. If that folder is unavailable, choose another destination outside your raw data and projects. Darkroom refuses to overwrite files. Finder reveals the exported file. JPEGs are rebuilt from pixels. Keep TIFFs, FITS, logs and project settings private.

The completion screen starts with the processed image. For M31 with the Galaxy recipe and separated stars, Natural keeps that image and Balanced uses a brighter, more colourful finish. For other targets Balanced keeps the processed image. Looks and framing are local edits and leave the saved TIFF alone.

The project stores the processing recipe in `darkroom.toml`. Galaxy and Nebula start with GHS, highlight compression and colour noise reduction. M42 also uses stretch highlight protection and a stronger sky denoise. The broadband M42 recipe with separated stars uses the gallery contrast settings and keeps the full field. These are Mac import choices. Shipped CLI presets stay unchanged.

Drop a finished project to reopen it or use **Open folder**. During development, pass a raw folder or one or more finished projects to `target/Darkroom.app/Contents/MacOS/Darkroom`.

## Project library

Choose **Library** (⌘L) to browse recent projects. An interrupted import shows the source folder and selected exposure count. If you use an external drive, reconnect it at the original location before choosing **Resume processing**. On the first launch without a folder argument, Darkroom looks for finished projects directly under Pictures/Darkroom. Use **Open folder** (⌘O) for projects elsewhere. You can select several folders together. The first opens in the editor and the others appear in Recents. The sidebar also lets you switch projects.

Darkroom keeps up to 24 recent projects on this Mac. A card shows a small preview, the revision number for added nights and the project folder name to distinguish different sessions on the same target. The preview updates after a full render. Use the card menu to reveal the folder in Finder or remove the entry from Recents. Removing an entry leaves the project, original exposures and edit history untouched.

Quit with a project open to resume there next time, including the last applied crop, look, undo history and choice of Looks or editor. Quit from the library to start there. Opening a folder explicitly takes precedence over automatic resume. If a drive is disconnected, reconnect it and click the card again. If you moved the folder, open it from its new location. Moving a project can start a new edit history.

Unapplied crops, zoom and temporary comparisons are not restored. Darkroom can render the saved edits again using the project's intermediate TIFFs. The local index under Application Support/Darkroom contains paths and thumbnails. Keep it private.

## Recover an interrupted import

After stopping a job, open **Library** and choose **Resume processing**. Darkroom shows interrupted imports first on the next launch. Reconnect the original exposure, calibration and project drives before resuming. Processing starts only when you choose Resume.

Darkroom checks the saved project, input selection and calibration, then verifies completed stages using the same rules as the CLI. It restarts the first unfinished or outdated stage and runs the remaining steps. For example, stopping during denoise keeps a valid stack, background correction and colour calibration. Progress within a stage can be lost.

Recovery is available for jobs started by this version of the app once initialization finishes. If initialization was interrupted or the project settings, folder or inputs changed, start a new import. **Dismiss and keep files** removes the recovery card only. The local library index and the project's hidden `.darkroom-import.json` file are private.

## One editing session

1. Open a folder containing `final.tif`, `darkroom.toml`, `stretched.tif` and, unless stars are kept, `starless.tif`. The saved TIFF is the comparison baseline. On first open the controls start from the current configuration, so earlier command-line overrides may give a different result. Reopening restores the last edit and its history.
2. Choose **Fit** to see the whole frame, **Fill** to use the available canvas or **100%** to check detail after rendering. Fill changes only the view. Pinch, turn the mouse wheel or hold Option while scrolling to zoom around the pointer. Drag or scroll with two fingers to pan. Double-click to switch between Fit and 100%. Use ⌘= and ⌘− to zoom from the centre, ⌘0 to fit and ⌃⌘F for full screen. The RGB graph samples a small display copy on a logarithmic scale. Use the original data to measure clipping.
3. Try Colour noise reduction at 0.60. In Basic mode, moving Brightness right brightens the midtones. Advanced shows the corresponding Rust midtone value, equal to one minus Brightness. After a 180 ms pause the app renders the full-resolution finish in the background. **Cancel** stops the preview and keeps the settings. **Resume preview** (⌘Return) retries it. After an edit finishes rendering, choose **Compare** (B). Drag the divider across the photo. Before shows the project's original processed TIFF with the same crop as After. Both sides pan and zoom together. Press B again to exit. Export always saves the edited result, even if the divider is all the way to the right.
4. Use **Undo** (⌘Z) or **Redo** (⇧⌘Z). Each slider drag is one step. The arrow beside a changed control resets that control. **Reset** restores the original adjustments while keeping the current crop. Both actions can be undone.
5. Export the displayed result to a new name. Previews leave the imported recipe, original TIFF and stage records untouched.

The Mac stores up to 100 undo steps per project in Application Support under `Darkroom/History/v1`. History holds numeric settings and the current position. The lookup uses the resolved project path, original TIFF bytes and initial control values. Moving the project, replacing the image or changing the initial values can start a separate history. The history stays on this Mac.

### Save different versions

Choose **Versions → Save Version** (⌘S) and give the current edit a unique name. When the sidebar is visible, Versions appears as a clock icon above the photograph. Try another preset or crop, then choose the saved name to restore it. **⇧⌘R** restores the most recently saved version. Undo returns to the edit you had before restoring.

A version stores adjustments and crop coordinates in the local edit history. It survives the undo limit and uses the project's intermediate files to render again. It does not include a copy of the photograph. Keep the project in place, and export a TIFF for an independent copy. Earlier alpha builds can discard saved versions if used to edit the same project.

### Fine adjustments

The editor opens with the project sidebar hidden. Use ⌥⌘S to toggle it. Expand **Histogram** to inspect the last full render. Use the − and + buttons to change a value by 0.01, or ⌘[ and ⌘] to darken and brighten. The number beside Adjustments counts changed processing settings, excluding the crop.

Basic and Advanced share the same settings. Advanced adds black point, green removal and star gamma. The highlight slider controls finish HDR. Changing stretch highlight protection after import requires rerunning from the stretch stage in the CLI.

## Live drafts

With **Live drafts** on, Metal estimates changes to brightness, black point, saturation, green removal and colour noise reduction while you move the sliders. The orange **Live draft** badge identifies this temporary image. Switch drafts off for full renders only. This preference is local to this Mac.

The draft uses the last completed image at up to 2,048 pixels on its long side. It cannot reconstruct lost colours or separate the star and nebula layers. Check fine texture, faint stars and highlights after the badge disappears. The histogram stays on the last completed render. Sharpening, star gamma and highlight compression always wait for Rust. A Mac without a working Metal pipeline uses Rust for every adjustment.

The shader compiles at runtime and needs no separate Metal compiler download. One GPU request runs at a time, with one replaceable pending request. Changing sessions, cancelling or finishing the Rust render invalidates outstanding drafts. Only the full TIFF can reach either export format.

## Boundary between Swift and Rust

```text
AppKit window + SwiftUI workspace
    Library (sessions, selection, in-memory edits, saved/preview comparison)
        Engine (Foundation.Process, arguments and JSON, one job at a time)
            bundled workspace helper (examples/workspace.rs)
                catalogue → inspect::inspect_files → run_init_with_recipe → run_pipeline_observed
                config::resolve → pipeline::finish_params_from_settings
                finish::run_finish → private preview TIFF → Swift
```

The helper links the existing darkroom crate. It ships inside the local app bundle and uses no shell, network service or CLI log parsing. Cargo builds it as an explicit example so the normal CLI and default install stay unchanged.

- **Setup** uses `--setup check` for local readiness and a separate request for each missing file. The helper reports numeric model progress and reuses the CLI download checks.
- **Import** uses the helper’s `--session` mode. A JSON request without a work path returns compatible groups or inspects one group. The inspector creates small JPEG previews in memory during the calibrated pass. A request with a work path validates the selection digest and creates a fresh project. Explicit `@scan`, `@stage` and `@progress <unit> <done> <total>` records carry the scan result, stage transitions and work counts. Only stage transitions update recovery records. The regular pipeline handles model checks, progress logs and skip records. A resume request also supplies the original import identifier. The helper checks the project marker and recipe checksum under a project lock before reusing the existing folder.
- **Inspect** takes the project directory as its only argument. The response contains resolved finish values and optional target, camera, look, frame count and exposure. Only selected fields leave the FITS header.
- **Render** also takes a new output directory. Standard input contains a JSON object of allowed numeric finish overrides. Rust validates them with the CLI configuration rules and reads the existing TIFF inputs. It requires a fresh destination. Swift loads the completed TIFF and removes the private scratch directory on success or failure. A failed request leaves the last preview intact.
- **Ownership** stays with the Mac app for windows, session selection, display and explicit export. Rust owns processing, defaults and validation. Full frames travel by file. There is no cross-language pixel pointer or shared mutable engine state.

## Local checks

Run `bash macos/test.sh` for offline Swift and helper integration checks with a synthetic RGB TIFF. Run `cargo test --locked` for the Rust import checks. The Swift checks use a temporary home and cover first launch, invalid files, failed downloads, drop, export during comparison, history restoration and recovery with a disconnected drive. On Metal devices they also exercise the shader, frame coalescing and cancellation. Check Finder drag and the save panel manually on a Mac.

## Guided finishing

Choose **Guide** (⌘J) after rendering finishes. Darkroom measures the visible
edit at full resolution, including your crop. Everything runs locally. No
additional model or connection is needed. If nothing stands out, you can
simply keep your edit.

1. Compare the current edit with the first suggested treatment. Use the menu
   or press **N** for another treatment. Each starts from your current edit.
   **Gentle** moves halfway towards the suggested setting. **Standard** uses
   the full suggestion. Existing regional adjustments are respected.
2. Press **B** to cycle through side by side, split, preview and Inspect.
   In side by side, zoom or pan either image to move both. In split, drag
   the divider. Inspect shows four pairs of matched crops. The first image
   of each pair is the current edit. If no compact star is detected, the
   top left corner replaces the star sample.
3. Click a pair or press **1** for highlights, **2** for high contrast,
   **3** for stars when available, or **4** for quiet sky. These jump to
   100% using the same location in both images. Check the corners for
   gradients and press **F** to fit. Small images may repeat regions.
4. Compare the sampled measurements. Watch for clipping, a shift in core
   colour, lost faint gas or halos. A lower number alone does not establish
   a better image. The guide can compress highlights, smooth colour noise,
   lift midtones or selectively adjust the subject, stars or background.

**Cancel** discards the preview. **Apply** keeps the rendered pixels and adds
one undo step. Use ⌘Z to undo or save a version to revisit it later. A preview
doesn't change the project TIFF, the crop, saved versions or exports.

The percentages estimate brightness, broad highlights and pixels reaching
white in at least one channel. Dark colour variation measures the median
absolute change in red-minus-green and blue-minus-green against four neighbours
four pixels away in relatively even, dark areas. Real texture can contribute.
Too few samples suppress noise and faint-detail advice. A bright neighbourhood
favours highlight compression, while a dim image with little clipping and
modest colour variation can get a midtone lift. No setting changes automatically.

### Four-field check

These are sampled measurements from full-resolution renders of existing
stretched images using the default finish with stars kept. Each comparison
changes only the first suggested control. The figures describe these fields,
not an image quality score.

| Field | Preview | Before → after |
| --- | --- | --- |
| M31 | Midtone level 0.450 → 0.425 | Median brightness 10.94% → 11.97%, clipping unchanged at 0.038% |
| M42 | Highlight compression 0 → 0.30 | 99th percentile brightness 84.65% → 68.34%, median steady at 17.98% |
| M81 | Colour noise reduction 0 → 0.35 | Dark colour variation 0.490% → 0.359%, clipping 0.008% → 0.012% |
| M110 | Colour noise reduction 0 → 0.55 | Dark colour variation 1.530% → 0.853% |

The M110 frame also contains M31. Measurements cover the entire current frame.
Inspect bright stars when smoothing colour and check the background after
lifting midtones. Compression cannot restore detail lost during capture.

On the Sonoma VM, Alpha 5 reopened an edited 50-frame M31 project from
Alpha 4. The suggested midtone change from 0.440 to 0.415 produced a different
16-bit TIFF after Apply. Exports after Cancel and after one Undo both matched
the pre-upgrade TIFF checksum.

## Build from source

Build on a Mac with Xcode and the repository’s Rust toolchain. From the repository root run

```sh
bash macos/build.sh
open target/Darkroom.app
```

### Package a local beta

Build on Apple silicon with Xcode and the pinned Rust toolchain. Run these commands from the repository root.

```sh
bash macos/test.sh
python3 -m venv target/dmg-tools
target/dmg-tools/bin/pip install dmgbuild==2.0.0
bash macos/package-alpha.sh
(cd target/beta && shasum -a 256 -c *.dmg.sha256)
```

The packaging step uses dmgbuild to position the icons and background. Python and dmgbuild are only needed to create the disk image. You can also set `DMGBUILD` to the absolute path of an existing dmgbuild executable.

Open the local disk image in `target/beta` and copy **Darkroom Beta** to Applications. The app targets macOS 14 or later on Apple silicon. The native app version is 0.1.0, build 22. The CLI has its own version. **About Darkroom** identifies the build.

The script uses a fresh staging directory. It compiles the Swift app and Rust helper, checks deployment targets and linked libraries, signs the helper and bundle locally with the hardened runtime, then mounts the disk image read-only and verifies the copy inside. The image includes a tester guide and an Applications shortcut. Downloaded models, StarNet and projects are excluded.

The mounted app must match the expected version, build and bundle identifier. The script runs its setup helper with an empty home and cache. It checks for a working runtime and exactly three missing downloads in order — background correction, denoising and colour profiles. This check downloads nothing.

**Local testing only.** The ad hoc signature is not an Apple Developer ID signature. Gatekeeper may block this build when transferred. Leave macOS security settings unchanged. For an external release, use a Developer ID Application identity with secure timestamps, submit the signed distribution to Apple, staple and validate the accepted ticket, and test the downloaded artifact with Gatekeeper on a separate Mac. See [Apple’s notarization guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

See the [Mac release checklist](../docs/releases/README.md) for distribution.

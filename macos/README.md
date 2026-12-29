# Darkroom for Mac · Beta 4 (Build 28)

This walkthrough follows 36 exposures of the Orion Nebula from a Seestar S30 Pro. You can follow along with your own S30, S30 Pro or S50 folder. If you already have a stack or a finished picture, skip to [Import a photograph](#import-a-photograph).

**Before you start** · You need an Apple silicon Mac with macOS Sonoma 14 or later. [Download the public beta](https://github.com/tks98/darkroom/releases/tag/desktop-beta.4) and follow the [installation instructions](../docs/install.md#darkroom-for-mac). The beta is ad hoc signed and has no Apple notarization. Close other copies of Darkroom and back up your projects and edit history. The beta has separate preferences but shares the library, history and model cache with the development app. Older builds may be unable to reopen updated histories.

[Set up](#first-launch) · [Choose a folder](#from-exposures-to-a-photograph) · [Export](#export-a-photograph) · [Edit](#one-editing-session) · [Add a night](#living-projects) · [Resume](#recover-an-interrupted-import) · [Build from source](#build-from-source)

## First launch

Choose **Download files**. On a fresh Mac, the two GraXpert models total about 696 MB. Darkroom also downloads Siril camera colour profiles. You can use files already on your Mac without installing either application.

![Welcome to Darkroom with the engine ready, the three required downloads and the Download files button](../docs/images/mac/setup_b22_2026-12-19.png)

When all three rows say **Ready**, choose **Continue**. **Later** lets you browse now. Processing fetches missing files on demand. Keep an internet connection for the first colour calibration of each patch of sky so Darkroom can fetch Gaia star data.

**StarNet is optional.** Leave it out for your first image. The stars will stay in the photograph. Darkroom runs background correction and denoising locally and can stack on the CPU when Metal is unavailable.

<details>
<summary>Retry a download, check installed files or set up StarNet</summary>

Click the gear button or press **⌘,**. **Stop after this file** pauses after the current download. If a transfer fails, check your connection and free space, then choose **Retry download**. If a file fails verification, use **Review in Finder**, move it aside and choose **Check again**. Keep the original until you have verified the replacement.

Darkroom checks the size and SHA-256 digest of the GraXpert 1.0.1 background and 3.0.2 denoise models. It checks the downloaded Siril database against a pinned digest and reads the sensor, filter and white-reference curves. See [models and data](../docs/install.md) for licensing and cache locations. The optional deconvolution model is separate.

For star separation, expand **StarNet** in Setup after first launch. Follow the official link, review the licence yourself and select the extracted Mac command-line folder with **Choose folder**. You can return to automatic detection for [StarNet installed with the CLI](../docs/install.md#starnet). Setup leaves licensing and macOS security decisions to you.

</details>

## From exposures to a photograph

### Choose what to open

Drop a folder or image on the window, or choose **File → Import** (⌘I).

| What you have | What to select |
| --- | --- |
| A night of Seestar exposures | The folder containing the original `Light_*.fit` or `Light_*.fits` files. A folder ending in `_sub` is a good place to look. |
| Several nights or targets | Their parent folder. Darkroom searches inside and lets you pick one compatible group at a time. |
| One stack or a finished image | The [individual RGB FITS, TIFF, PNG or JPEG file](#import-a-photograph). A saved stack cannot supply its individual exposures. |
| A finished Darkroom project | Use **File → Open Folder** (⌘O) and choose the folder containing `darkroom.toml` and `final.tif`. Keep its intermediate images for editing. |
| A job you stopped | Reconnect the original drive and [resume from Library](#recover-an-interrupted-import). |

### Check the selection

For a first pass, keep **Recommended** and the starred **Processing preset**. Here the two nights contribute 14 and 22 exposures of 30 seconds each. The **18m exposure** beside Process is the time the telescope collected light. It tells you how much is selected before the final quality checks.

![Review of M42 with two observing sessions, 36 selected lights, one quality warning and the Nebula preset](../docs/images/mac/review_b22_2026-12-19.png)

A warning is a reason to look closer. Choose **Review frames** (⌘R) and open **Warnings**. Switch back to **All** to compare a flagged frame with its neighbours. Click a thumbnail to exclude it or click again to put it back. **Done** keeps your selection. The original files stay on disk.

![Review frames showing included exposures with green checks, star counts, sky brightness, star width and roundness](../docs/images/mac/frames_b22_2026-12-19.png)

Scroll down to check the calibration and project location. If you have a Seestar `darklibrary`, check the selected master dark or use **Choose library**. You can proceed without a dark. For details on duplicates, calibration and the three stacking modes, see [Smart stacking](#smart-stacking).

### Process the exposures

Choose **Process**. Darkroom creates a new project under **Pictures → Darkroom**. **Change** lets you choose another parent folder outside the originals and calibration files. Allow room for intermediate images and leave the drives connected.

![Processing M42 at step four of six. The preview is labelled Colour calibrated while the active step is Reducing noise.](../docs/images/mac/progress_b22_2026-12-19.png)

The caption tells you **what you’re seeing**. The checklist tells you **what’s running**. During stacking you see one exposure. Later, Darkroom shows the latest completed stage it could preview. It brightens dark linear images for display. A quick stage may pass without a preview.

Elapsed time starts at Process or Resume. The percentage restarts for each operation, such as checking frames, combining rows or reducing noise. The first denoise batch shows activity before tile counts appear. The screenshot replays this step using a saved colour-calibrated stack. To stop, choose **Stop and save progress**. You can [resume later](#recover-an-interrupted-import).

### Choose a look

In this example all 36 exposures aligned. The quality cuts kept 31, giving **15m 30s** of light. Start with **Balanced**. Click a different card to apply it. Moving the pointer only highlights it.

![Orion Nebula at Fit with 31 of 36 frames used, the Balanced look selected and both export buttons visible](../docs/images/mac/looks_b22_2026-12-19.png)

**Looks** (⌘K) toggles between the cards and the editor. Press ⌘1 through ⌘5 for Natural, Balanced, Dramatic, Soft glow or Vivid. A look replaces global finish adjustments and keeps the crop and regional controls. Use **⌘Z** to undo. Once the new image renders, press **B** to [compare it with the original](#one-editing-session).

### Crop the image

Choose **Crop**, pick an aspect ratio, adjust **Size** and drag the grid over the part you want. This example uses a square to bring the nebula closer. The dimmed area stays outside the export.

![Square crop grid around the Orion Nebula, with Reset above the image and Size and Apply crop below](../docs/images/mac/crop_b22_2026-12-19.png)

**Apply crop** adds one undo step. Reopen Crop to expand the selection. **Reset** in Crop selects the whole processed image. **Fit** and **Fill** only change the view.

## Export a photograph

| Goal | Choose | What you keep |
| --- | --- | --- |
| Send or post a photo | **File → Export JPEG for Sharing** (⌘E) | A new JPEG built from the edited pixels without the camera headers. |
| Continue in another editor | **File → Export 16-bit TIFF** (⇧⌘E) | A full-quality copy with the current crop and edits applied. Keep TIFFs private. |
| Try another edit and come back | **File → Save Version** (⌘S) | A named set of adjustments and crop coordinates in [local history](#save-different-versions). Keep the project too. |

Wait for the full render. Export always uses **After**, even while comparing. The save panel starts in **Pictures → Darkroom Exports** and suggests a numbered name if needed. Choose a fresh name outside your exposures, calibration and project folders. Darkroom refuses to overwrite files. Finder reveals the saved image.

For the next session, [reopen your project](#project-library), [add another night](#living-projects) or try a [guided edit](#guided-finishing). If you get stuck, see [Mac troubleshooting](../docs/troubleshooting.md#darkroom-for-mac).

## Import a photograph

Drop one file or choose **File → Import** (⌘I). Each import creates a separate project under Pictures/Darkroom. Use **Open Folder** for existing projects. Only original Seestar S30, S30 Pro and S50 light folders support adding nights.

![Importing a single M42 FITS file with choices to process a linear stack, stretch only or edit an already stretched image](../docs/images/mac/single_b22_2026-12-19.png)

| Input | What to choose |
| --- | --- |
| Linear RGB FITS or TIFF stack | **Process a linear stack** removes gradients, denoises and stretches. Gaia colour calibration runs only for recognized Seestar camera and filter headers with pointing information. Other stacks retain their existing colour calibration. |
| Cleaned and calibrated linear RGB | **Stretch only** starts at stretch, then finishes. |
| Stretched FITS or TIFF | **Edit an already stretched image** keeps display brightness. Floating-point display samples must be in 0–1. |
| JPEG or PNG | **Open in editor** skips stacking and stretching. |

If you are unsure whether a stack has been stretched, check how the source app saved it. A [linear image](../docs/glossary.md#linear-image) usually looks very dark. The file extension alone cannot tell you.

- FITS requires three colour planes and defaults to bottom-up unless `ROWORDER` says `TOP-DOWN`. Import individual Bayer exposures together as a folder.
- Flatten transparency first. Use standard RGB colour because Darkroom does not convert custom ICC profiles.
- Images can contain up to 33,554,432 pixels, with a maximum of 65,535 per side. Full processing needs at least 256 pixels per side.

[Process an approved input with an agent](../docs/agent-workflow.md) using the bundled darkroom-cli. Existing sharing permissions stay separate.

## More ways to work

| I want to… | Start here |
| --- | --- |
| Improve a finished image | [Guided finishing](#guided-finishing) · [Selective edits](#selective-edits) · [Detail](#detail-and-restoration) · [Curves and levels](#curves-and-levels) |
| Find out what’s in the frame | [Explore the sky](#explore-the-sky) |
| Keep building a project | [Library](#project-library) · [Versions](#save-different-versions) · [Add a night](#living-projects) · [Backups](#edit-history-and-recovery) |
| Understand processing | [Smart stacking](#smart-stacking) · [Live drafts](#live-drafts) · [Rust pipeline](../docs/pipeline.md) |
| Work with an agent | [Share a project or snapshot](#agent-editing-preview) |

## One editing session

Open a [finished project](#project-library) and choose **Edit**. For a command-line project keep `final.tif`, `darkroom.toml`, `stretched.tif` and, if you separated the stars, `starless.tif` together. On first open, controls reflect the configuration on disk. Earlier CLI overrides can give a different result.

1. Start at **Fit** to see the whole frame. **Fill** uses the canvas. Double-click to switch between Fit and 100%. Pinch, turn the mouse wheel or hold Option while scrolling to zoom around the pointer. Drag or scroll with two fingers to pan. Use ⌘= and ⌘− to zoom from the centre, ⌘0 to fit and ⌃⌘F for full screen.
2. Try the Dramatic look or move **Brightness** to the right. Check the nebula’s bright centre and the sky between stars. After a 180 ms pause Darkroom renders the full-resolution finish. **Cancel** stops a preview and keeps your settings. **Resume preview** (⌘Return) retries it.
3. After the render finishes, choose **Compare** (B). Drag the divider. Both sides use the same crop, zoom and position. Before shows the original processed TIFF. After shows your edit. Press B again to exit.

When the zoom buttons need more space, click the percentage beside **Versions** to choose a preset. Widening the window brings the buttons back. Hold the pointer over a shortened project name to read it in full.

![Orion Nebula at 103% with the zoom menu beside Versions and the Looks panel open](../docs/images/mac/custom_zoom_b23_2026-12-19.png)

![Orion at matching zoom on either side of the Before and After divider, with brightness and saturation increased on the right](../docs/images/mac/compare_b22_2026-12-19.png)

Each slider drag is one undo step. Use **⌘Z** to undo and **⇧⌘Z** to redo. The arrow beside a changed control resets just that control. **Reset** in the editor restores the starting adjustments and keeps the crop. Previews leave the saved TIFF, recipe and stage records untouched.

The Mac keeps up to 100 undo steps per project in Application Support under `Darkroom/History/v1`. The lookup uses the resolved project path, original TIFF bytes and starting control values. See [history and recovery](#edit-history-and-recovery) before moving projects.

### Save different versions

Choose **File → Save Version** (⌘S) and give the current edit a unique name. Try another look or crop. Open **Versions** above the photograph and choose the saved name to restore it. In a narrow view, look for the clock icon. **⇧⌘R** restores the most recently saved version. Undo returns to the edit you had before restoring.

A version stores adjustments and crop coordinates in the local edit history. It survives the undo limit and uses the project's intermediate files to render again. It does not include a copy of the photograph. Keep the project in place, and export a TIFF for an independent copy. Older builds may discard settings they do not recognise.

### Fine adjustments

The editor opens with the project sidebar hidden. Use ⌥⌘S to toggle it. Expand **Histogram** to see a logarithmic sample of the last full render. Use the original data to measure clipping. Use the − and + buttons to change a value by 0.01, or ⌘[ and ⌘] to darken and brighten. The number beside Adjustments counts changed processing settings, excluding the crop.

Basic and Advanced share settings. The Advanced midtone value equals one minus Basic brightness. Advanced adds black point, green removal and star gamma. The highlight slider controls finish HDR. Changing stretch highlight protection after import requires rerunning from the stretch stage in the CLI.

## Guided finishing

Choose **Guide** (⌘J) after rendering finishes. Darkroom measures the visible
edit at full resolution, including your crop. Everything runs locally. No
additional model or connection is needed. If nothing stands out, you can
simply keep your edit.

![Guided finishing compares the current image and Reveal faint structure treatment side by side with highlight, clipping and sky measurements](../docs/images/mac/guide_b22_2026-12-19.png)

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

## Selective edits

Open a finished project and choose **Selective edits** in the inspector or **Looks → Selective Edits** (⇧⌘M).

![Selective edits with the Subject region selected and separate Brightness, Saturation and Detail sliders](../docs/images/mac/selective_b22_2026-12-19.png)

1. Choose **Subject**, **Stars** or **Background** with the buttons or keys 1–3. Press **M** to inspect the mask at Fit or 100%. White receives the full adjustment, grey receives a fraction and black stays unchanged.
2. Move **Brightness** or **Saturation** to return to the photograph. Try a small subject lift and lower background saturation. The − and = keys change brightness in steps of 15. Switch regions to combine adjustments. **Reset region** clears all controls for that region.
3. Press **B** to compare against the edit you started with. **Apply** saves all three regions as one undo step. **Cancel** discards them. Only the rendered photograph can be applied or exported.

The Rust helper finds compact peaks and extended light from full-resolution pixels on this Mac. It needs no download or StarNet. The subject includes all extended light, so a second galaxy can be selected too. Bright star halos, small galaxy cores, gradients and faint nebulosity can confuse the masks. Check them before making large changes.

Masks are computed after global adjustments and before cropping. Changing looks keeps the regional controls but can change which pixels they affect. Adding a night recalculates the masks on the new stack. With selective edits active, the app waits for a full render instead of showing an approximate Metal draft. Neutral settings skip mask processing.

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
stage remains separate.

## Curves and levels

Choose **Looks → Curves and Levels** (⇧⌘U), or open **Advanced → Curves, levels & mask**.

![Curves and levels showing the RGB histogram, three adjustable points, orange black and white markers and Draw ellipse](../docs/images/mac/curves_b22_2026-12-19.png)

- Start with RGB. Drag one of the three dots up to brighten or down to darken shadows, midtones or highlights. The points stay at 25%, 50% and 75% input. Use + and − for small steps. Switch to Red, Green or Blue to adjust one channel.
- Drag the orange markers or use the Black and White sliders. Levels remap the input range before the RGB curve and individual channel curves. They operate after Finish and automatic selective edits. The graph shows the selected curve over a sampled logarithmic histogram of the preview. Small bright stars can disappear in the sample. Moving either endpoint inward can permanently clip detail in an exported copy. Check at 100%.
- Choose **Draw ellipse** (D) and drag across the photograph. White in **Show mask** (M) receives the adjustment. Increase Feather to soften the edge. Use Inside (1), Outside (2) or Global (0). Invert (I) swaps inside and outside. One ellipse controls this set of curves and levels. Drawing another replaces it. It stays fixed on the original image through editor crops.
- Turn off the mask, compare with B and choose Apply for a single undoable edit. Reset channel clears just that curve. Reset all clears the curves, levels and ellipse. Cancel discards the draft.

Earlier histories load with neutral curves.

**Keyboard controls.** Press ⌘1, ⌘2 or ⌘3 to select the 25%, 50% or 75% point, then = to raise it or − to lower it. Press D to draw an ellipse. Use the arrow keys on the photograph to move it or hold Shift with an arrow key to change its width or height. The position and size sliders provide the same adjustments. Press Return to preview the mask or Escape to keep the previous ellipse. Moving the outline does not render a new preview until you confirm it.

## Live drafts

With **Live drafts** on, Metal estimates changes to brightness, black point, saturation, green removal and colour noise reduction while you move the sliders. The orange **Live draft** badge identifies this temporary image. Switch drafts off for full renders only. This preference is local to this Mac.

The draft uses the last completed image at up to 2,048 pixels on its long side. It cannot reconstruct lost colours or separate the star and nebula layers. Check fine texture, faint stars and highlights after the badge disappears. The histogram stays on the last completed render. Sharpening, star gamma and highlight compression always wait for Rust. A Mac without a working Metal pipeline uses Rust for every adjustment.

The shader compiles at runtime and needs no separate Metal compiler download. One GPU request runs at a time, with one replaceable pending request. Changing sessions, cancelling or finishing the Rust render invalidates outstanding drafts. Only the full TIFF can reach either export format.

## Explore the sky

Open a processed project and choose **View → Explore the Sky** (⇧⌘X) or click the sparkles beside Versions. On first use, approve the optional 9 MB [D3-Celestial catalogue](https://github.com/ofrohn/d3-celestial/tree/7e720a3de062059d4c5400a379146a601d9010e0/data). Darkroom downloads seven fixed files from GitHub, checks their lengths and SHA-256 hashes and caches them locally. Your image and pointing stay on your Mac.

Click a label or list entry to centre it at 3×. Toggle deep-sky objects with D and bright stars with S. The list includes object types and magnitudes where available. A catalogue entry can be too faint to see. Labels that would overlap may be omitted. The constellation name describes the centre of the frame. The lines control is available when a figure or boundary crosses the image.

Press E to save a separate annotated JPEG of the full edited crop, including the enabled layers. Zoom only changes the preview. The labels reveal your target. The export excludes source metadata and leaves the project untouched.

Darkroom checks a TAN plate solution against bright stars in the image. When needed, it can try another solve using a matching linear image and previously cached Gaia data. This affects the overlay only. A weak solution, missing project files, a finish-stage crop that changed the dimensions, or a frame above 32 megapixels can prevent identification. Use the editor for cropping. A standalone JPEG has no usable plate solution.

## Project library

Choose **Library** (⌘L) to browse recent projects. An interrupted import shows the source folder and selected exposure count. If you use an external drive, reconnect it at the original location before choosing **Resume processing**. On the first launch without a folder argument, Darkroom looks for finished projects directly under Pictures/Darkroom. Use **Open Folder** (⌘O) for projects elsewhere. You can select several folders together. The first opens in the editor and the others appear in Recents. The sidebar also lets you switch projects.

Darkroom keeps up to 24 recent projects on this Mac. A card shows a small preview, the revision number for added nights and the project folder name to distinguish different sessions on the same target. The preview updates after a full render. Use the card menu to reveal the folder in Finder or remove the entry from Recents. Removing an entry leaves the project, original exposures and edit history untouched.

Quit with a project open to resume there next time, including the last applied crop, look, undo history and choice of Looks or editor. Quit from the library to start there. Opening a folder explicitly takes precedence over automatic resume. If a drive is disconnected, reconnect it and click the card again. If you moved the folder, open it from its new location. Moving a project can start a new edit history.

Unapplied crops, zoom and temporary comparisons are not restored. Darkroom can render the saved edits again using the project's intermediate TIFFs. The local index under Application Support/Darkroom contains paths and thumbnails. Keep it private.

## Living Projects

Open a finished Mac exposure project and choose **File → Add Observations** (⇧⌘A) or **Add night**.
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

## Recover an interrupted import

Reconnect the original exposure, calibration and project drives. Open **Library** and choose **Resume processing** on the interrupted project. Darkroom also shows these cards first on the next launch and waits for you to resume.

![Recent projects with an interrupted M42 import, the last processing step and Resume processing on the right](../docs/images/mac/recovery_b22_2026-12-19.png)

Darkroom checks the saved project, input selection and calibration, then verifies completed stages using the same rules as the CLI. It restarts the first unfinished or outdated stage and runs the remaining steps. For example, stopping during denoise keeps a valid stack, background correction and colour calibration. Progress within a stage can be lost.

Recovery is available for jobs started by this version of the app once initialization finishes. If initialization was interrupted or the project settings, folder or inputs changed, start a new import. **Dismiss and keep files** removes the recovery card only. The local library index and the project's hidden `.darkroom-import.json` file are private.

### Reopen a project

[Build 28](../docs/releases/desktop-beta.4.md) can reopen a finished exposure project without the original drive. If you prepare a CLI work folder for editing, save the finish settings in `darkroom.toml` before processing. For example, set `stars = "keep"` under `[finish]` when skipping StarNet. One-time CLI overrides do not update the recipe the editor reads. Changing that recipe after editing can create a separate history.

For an exposure folder, **Resume processing** checks completed stages as described above. For a single image, **Restart processing** reads the original and runs the whole job again.

Darkroom automatically retries once if Core ML stops with a specific tensor shape error during noise reduction. It checks the saved exposure project before continuing. If the retry fails, the project stays in the library. Cancelling processing stops the retry too.

If you see **Recover your library**, close other copies of Darkroom. Check that you can access the folder under **Show library folder**, then choose **Retry**. If the index is damaged, compare the project and import counts under **Restore backup** and **Keep readable entries**. Choose the list you want to use. **Start an empty library** appears only when neither list is available. Darkroom keeps the old index files in a private `Recovery-…` folder under Application Support → Darkroom. Your project folders and edit histories stay in place.

If you rename a project and later move it back, Darkroom follows the latest edits when it can establish which history is newer. If the histories conflict, it keeps both and explains how to reopen either one. Agent sharing stays tied to the original path. If Darkroom says your edits were saved but the recovery copy failed, keep the primary history file. Check free space and folder permissions, then reopen to retry the backup.

## Edit history and recovery

**Unsaved changes.** If a save fails, Darkroom keeps the changes in memory and retries before leaving. Choose **Stay** to keep editing or **Retry** after freeing space. **Discard Unsaved Edits** drops the changes since the last successful save. A warning about the backup alone means your primary edits are already saved. If the history changed elsewhere, keep the project open and export a separate copy before discarding anything.

The editor keeps undo steps and named versions in Application Support, separate from the originals. **File → Show Edit History in Finder** reveals the private history location. Back up this folder as well as the project. A version still needs the original project files to render.

- Darkroom creates a recovery copy when it opens a valid earlier history and updates the copy with each save. A missing or unreadable primary file triggers automatic recovery and a message. The app keeps damaged or incompatible data in a separate `.recovery` file. If neither copy loads, it warns you before you continue with the unedited image.
- If another instance changes the primary file, saving from a stale session is blocked. Export the current result to a fresh file if needed, close other instances and reopen the project.
- Open a project in the current app before renaming its folder. On supported Mac volumes, reopening the renamed folder can recover edits when the old folder is gone and the original final TIFF and settings still match. Copies and cross-volume moves have different file identities. Keep the old history and export an independent TIFF before moving between disks. Share the new project separately if you want agent access.

The editor keeps one finished image and its automatic masks available for quick local adjustments. It checks the input files and resolved Finish settings before reuse and releases an idle helper after 30 seconds. See the [preview measurements](../docs/performance.md#beta-1-editing-previews).

## Smart stacking

Drop a collection of original Seestar exposures. Darkroom searches nested
folders for `Light_*` FITS files, skips hidden and calibration folders and
counts existing `Stack*` FITS separately. A stack alone cannot be restacked.
Groups use the target name (including common aliases), camera, dimensions,
Bayer pattern, filter, exposure and gain. The first screen shows candidate
file counts. Choose a group to remove duplicates and inspect its pixels.
**Other targets** returns to the group list. Each run creates one project.

Darkroom counts repeated links to the same file only once. For Seestar lights identified by their FITS creator card, it also skips exact copies. Matching filenames alone never exclude a light.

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

### Presets and calibration

For a recognised target Darkroom recommends a processing preset by name. For an unknown field the LP filter suggests Nebula and other filters suggest Galaxy. Use Cluster for a star field.

Darkroom looks for a `darklibrary` inside the import root and exposure folders, their parents and grandparents, and checks the last successful library. A manual choice takes priority. It selects the compatible master closest in temperature. If the difference exceeds 5 °C, check for a better match before processing.

The project stores the recipe in `darkroom.toml`. The Mac Galaxy and Nebula recipes start with GHS, highlight compression and colour noise reduction. M42 adds stretch highlight protection and stronger sky denoising. With star separation, the broadband M42 recipe uses the gallery contrast settings and keeps the full field. The shipped CLI presets are separate.

For M31 with the Galaxy recipe and separated stars, Natural keeps the processed image and Balanced adds brightness and colour. For other targets Balanced keeps the processed image. See [S50 settings](../docs/tuning.md#cameras) for older projects and [mosaic framing](../docs/usage.md#mosaics) for shallow borders.

## Agent editing preview

Use **File → Share Project with Agents** for ongoing edits. **Copy Agent Configuration** provides local MCP settings. Keep those settings private. A remote agent provider can receive requested previews. Use `--metrics-only` to restrict responses to measurements and text. Review incoming candidates under **Versions**. Stop sharing from File to revoke access and remove the shared copy. This cannot recall previews already sent.

For a one-time handoff, use **File → Create Agent Snapshot** to prepare an isolated copy of the full uncropped picture and selective controls. Keep the snapshot private. The bundled Rust CLI supports a local MCP session or a single JSON call. **File → Import Agent Proposal** adds a verified suggestion to Versions without changing the current edit. See the [agent workflow](../docs/agent-workflow.md) for setup, limits and privacy.

## Build from source

Use a checkout that includes the `macos/` folder. The stable v2.0.0 CLI archive predates the Mac app. With Xcode and the repository’s Rust toolchain installed, run these commands from the repository root.

```sh
bash macos/build.sh
open target/Darkroom.app
```

To open a raw folder or finished projects on launch, pass their paths to `target/Darkroom.app/Contents/MacOS/Darkroom`.

### Package a local beta

Build on Apple silicon with Xcode and the pinned Rust toolchain. Run these commands from the repository root.

```sh
bash macos/test.sh
python3 -m venv target/dmg-tools
target/dmg-tools/bin/pip install dmgbuild==2.0.0
bash macos/package-alpha.sh
(cd target/beta && shasum -a 256 -c *.dmg.sha256)
```

Packaging uses Python 3.9 or later and dmgbuild. Neither is required to run Darkroom. You can also set `DMGBUILD` to the absolute path of an existing dmgbuild executable.

On the first build, the packager downloads [supplemental licence texts](../docs/releases/README.md#checking-licences-and-source) over HTTPS and verifies each SHA-256 digest. It reuses verified files in `target/notice-cache`. A different ONNX Runtime archive or a change to the reviewed notices stops packaging. Use a clean checkout for a source link to the exact commit.

Open the local disk image in `target/beta` and copy **Darkroom Beta** to Applications. The app targets macOS 14 or later on Apple silicon. The native app version is 0.1.0, build 27. The CLI has its own version. **About Darkroom** identifies the build.

The script uses a fresh staging directory. It compiles the Swift app and Rust helper, checks deployment targets and linked libraries, signs the helper and bundle locally with the hardened runtime, then mounts the disk image read-only and verifies the copy inside. The image includes a tester guide and an Applications shortcut. Downloaded models, StarNet and projects are excluded.

The mounted app must match the expected version, build and bundle identifier. The script runs its setup helper with an empty home and cache. It checks for a working runtime and exactly three missing downloads in order — background correction, denoising and colour profiles. This check downloads nothing.

**Signing.** Build 28 uses ad hoc signing. macOS may block the first launch. See [installation instructions](../docs/install.md#darkroom-for-mac). For a future notarized release, use a Developer ID Application identity with secure timestamps, submit the signed distribution to Apple, staple and validate the accepted ticket, and test the downloaded artifact with Gatekeeper on a separate Mac. See [Apple’s notarization guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

See the [Mac release checklist](../docs/releases/README.md) for distribution.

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

For a real processing check, use a **disposable** directory containing a `lights/` folder with copies of one compatible Seestar group and optionally a sibling `darklibrary/`. Set `SCRATCH` to its absolute path. Install the models and colour data first. The check uses the normal processing cache and a separate project index in that directory. It keeps stars and leaves the new project, JPEG and TIFF there for inspection.

```sh
DARKROOM_STACK_RAM_GB=0.25 bash macos/test.sh --beginner "$SCRATCH"
```

To test recovery, interrupt processing after a stage completes and repeat the command with `--resume` at the end. Use the same directory. The check requires an interrupted import and refuses to overwrite existing test exports. It calls the app's drop handler, processing, look selection, version, export and reopen methods directly. It cannot validate native drag gestures or file pickers.

## Build history and checks

The screenshots show native views from Builds 22 and 23 with a real M42 project. The source contains no separate StarNet layer. The processing and recovery screens replay example states. Elapsed time in the walkthrough is illustrative. The [Sonoma review](../docs/beta-ui-review.md#sonoma-1461-builds-21-and-22) and [Build 22 checks](../docs/beta-ui-review.md#build-22-release-checks) cover the packaged app.

<details>
<summary>Changes in Builds 16–28</summary>

**Build 28** reduces denoising memory on Macs with 8 GiB or less and fixes export after a failed project switch. See the [Beta 4 release notes](../docs/releases/desktop-beta.4.md).

**Build 27** explains what to do when an external drive cannot save safely. Export to a local folder and copy the result in Finder. The build includes source information and third-party notices in the app. See the [Beta 3 release notes](../docs/releases/desktop-beta.3.md).

**Build 23** keeps the project status on one line at custom zoom levels. See the [zoom and export checks](../docs/beta-ui-review.md#build-23-zoom-and-export).

**Build 22** fixes a vertical flip in early Seestar previews. It also cleans up partial model downloads if the helper exits unexpectedly during setup, shows activity during the first denoising batch and gives a clearer explanation for duplicate nights. See the [Sonoma review](../docs/beta-ui-review.md#sonoma-1461-builds-21-and-22).

**Build 21** recognises S50 light folders and linear RGB FITS with the matching camera, filter and pointing headers. For older projects see [S50 settings](../docs/tuning.md#cameras). New mosaic stacks automatically trim shallow edges. The wider canvas is saved as `stack_full.fit` when cropped.

Build 20 labels exposure time separately from processing time. Choose a **Processing preset** before stacking and a finishing **look** afterwards. Adding a night keeps the existing project and its edits. VoiceOver reports whether each processing step is complete, in progress or waiting.

Build 19 keeps failed JPEG and TIFF exports out of the destination filename. If a disk fills up, free space and try the same name again. Resume identifies missing source, project and calibration locations. Escape closes idle Setup and Compare Nights.

Build 18 adds **File → Open Folder** (⌘O), protects frame selections against accidental drops and keeps export actions visible while browsing looks. See the [Beta 1 UI review](../docs/beta-ui-review.md).

Build 17 adds processing previews and recognises exposure folders from Open. Narrow canvases use a zoom menu to leave room for Versions.

Build 16 checks for uneven background colour and uses stronger sky denoising on new automatic broadband galaxy imports, including supported linear Seestar stacks. It leaves saved recipes alone. Processing again can rerun colour calibration with stricter Gaia checks. Use a separate project to compare an older finish with a fresh import.

</details>

<details>
<summary>Earlier validation on real observations and the Sonoma VM</summary>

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

</details>

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media.Imaging;
using System.Diagnostics;
using System.Text.Json;
using Windows.ApplicationModel.DataTransfer;
using Windows.Storage;
using Microsoft.Windows.Storage.Pickers;

namespace Darkroom;

public sealed partial class MainWindow : Window
{
    private CancellationTokenSource? active;
    private bool closed;
    private string? source, project, parent;
    private JsonElement scan;
    private int[] excluded = [];
    private string? priorProject;
    private Project? pending;
    private string[] missing = [];
    private readonly List<string> groupIds = [];
    private readonly Stopwatch elapsed = new();
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private string phase = "";
    // Controls are disabled during a job. Move focus only once the next screen is usable.
    private Control? resultFocus;
    private string availableHardware = "";
    private static readonly string[] Looks = ["galaxy", "nebula", "cluster"];

    public MainWindow()
    {
        InitializeComponent();
        timer.Tick += (_, _) => UpdateStatus();
        Closed += (_, _) => { closed = true; timer.Stop(); active?.Cancel(); };
    }

    private void Resize(object sender, SizeChangedEventArgs e)
    {
        bool narrow = e.NewSize.Width < 720;
        PanelWidth.Width = new GridLength(narrow ? 0 : 315);
        PanelHeight.Height = new GridLength(narrow ? e.NewSize.Height * .54 : 0);
        Grid.SetColumn(Panel, narrow ? 0 : 1);
        Grid.SetRow(Panel, narrow ? 1 : 0);
    }

    private void CanvasMessage(string title, string hint)
    {
        Photo.Source = null;
        Welcome.Visibility = Visibility.Visible;
        CanvasTitle.Text = title;
        CanvasHint.Text = hint;
    }

    private bool processing;
    private void UpdateStatus()
    {
        Activity.Text = $"{phase}  ·  {Engine.Duration(elapsed.Elapsed)}";
        if (processing) CanvasHint.Text = Activity.Text;
    }

    private void Report(string line)
    {
        string[] words = line.Split(' ');
        if (words.Length >= 3 && words[1] == "backend:")
        {
            // A provider can register successfully and still reject a particular model.
            string stage = words[0] switch
            {
                "bge" => "Background", "denoise" => "Denoising", _ => "Deconvolution"
            };
            Hardware.Text = $"{stage} on {words[2]}";
        }
        else if (words[0] == "@stage")
        {
            if (int.TryParse(words[1], out int percent))
            {
                Progress.IsIndeterminate = false;
                Progress.Value = percent;
            }
            else
            {
                Hardware.Text = availableHardware;
                phase = words[1] switch
                {
                    "stack" => "Aligning and stacking", "bge" => "Correcting background",
                    "color" => "Calibrating colour", "denoise" => "Reducing noise",
                    "deconv" => "Sharpening detail", "stretch" => "Revealing detail", "finish" => "Finishing photograph",
                    _ => words[1]
                };
                Progress.IsIndeterminate = true;
                // The timer owns elapsed time. Only a new phase needs an immediate
                // text update, otherwise every progress tick rewrites the live region.
                UpdateStatus();
                AutomationProperties.SetName(Progress, phase);
                Announcements.Speak(Activity);
            }
        }
        else if (words.Length == 4 && int.TryParse(words[2], out int n)
                 && int.TryParse(words[3], out int total) && total > 0)
        {
            Progress.IsIndeterminate = false;
            Progress.Value = 100.0 * n / total;
        }
    }

    private async Task Job(string label, Func<CancellationToken, Task> work, bool cancel = true)
    {
        if (active != null || closed) return;
        using var cts = active = new();
        var previous = FocusManager.GetFocusedElement(Body.XamlRoot) as Control;
        resultFocus = null;
        SetCommands(false);
        Cancel.Visibility = cancel ? Visibility.Visible : Visibility.Collapsed;
        Progress.Visibility = Visibility.Visible;
        Progress.IsIndeterminate = true;
        phase = label;
        AutomationProperties.SetName(Progress, phase);
        elapsed.Restart();
        timer.Start();
        UpdateStatus();
        try
        {
            await work(cts.Token);
            if (Activity.Text.StartsWith(phase + "  ·  ")) Activity.Text = "";
        }
        catch (Exception ex)
        {
            Activity.Text = !cts.IsCancellationRequested ? ex.Message
                : label == "Downloading processing files" ? "Download cancelled. Completed files are saved. Choose Download missing files to retry."
                : "Cancelled. Your originals are unchanged.";
        }
        finally
        {
            timer.Stop();
            active = null;
            Progress.Visibility = Cancel.Visibility = Visibility.Collapsed;
            SetCommands(true);
            UpdateProcessingAvailability();
            if (!closed) {
                if (Activity.Text.Length > 0) Announcements.Speak(Activity);
                if (resultFocus != null) {
                    previous = resultFocus.IsEnabled ? resultFocus :
                        Download.Visibility == Visibility.Visible ? Download : Check;
                } else if (previous == Download || previous == Check) {
                    if (Resume.Visibility == Visibility.Visible && Resume.IsEnabled) previous = Resume;
                    else if (Options.Visibility == Visibility.Visible && ProcessButton.IsEnabled) previous = ProcessButton;
                    else if (Download.Visibility != Visibility.Visible) previous = Check;
                }
                if (previous?.IsEnabled == true && previous.Visibility == Visibility.Visible)
                    previous.Focus(FocusState.Programmatic);
            }
        }
    }

    private void SetCommands(bool enabled)
    {
        Library.IsEnabled = Resume.IsEnabled = Import.IsEnabled = OpenImage.IsEnabled = Recipe.IsEnabled =
            Reopen.IsEnabled = Look.IsEnabled = ProcessButton.IsEnabled = Groups.IsEnabled =
            ReviewFrames.IsEnabled = Download.IsEnabled = Check.IsEnabled = enabled;
        // Hit testing alone leaves export shortcuts reachable via the keyboard.
        foreach (var button in Exports.Children.OfType<Button>()) button.IsEnabled = enabled;
    }

    private string? SelectedRecipe => Recipe.SelectedIndex >= 0 && scan.ValueKind == JsonValueKind.Object &&
        scan.TryGetProperty("modes", out var modes) && Recipe.SelectedIndex < modes.GetArrayLength()
        ? modes[Recipe.SelectedIndex].GetProperty("id").GetString() : null;

    private void RecipeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (active == null && ProcessButton != null) UpdateProcessingAvailability();
    }

    private void UpdateProcessingAvailability()
    {
        bool installed = missing.Length == 0 && ready;
        Resume.IsEnabled = installed || pending?.ImageMode is "display" or "stretch";
        ProcessButton.IsEnabled = SelectedRecipe is string mode && (installed || mode is "display" or "stretch");
        bool resume = Resume.Visibility == Visibility.Visible && !Resume.IsEnabled;
        bool review = Options.Visibility == Visibility.Visible && !ProcessButton.IsEnabled;
        SetupHint.Visibility = resume || review ? Visibility.Visible : Visibility.Collapsed;
        string action = resume ? "resume processing" : "process this photograph";
        SetupHint.Text = missing.Length > 0
            ? $"Choose Download missing files below to {action}. Edit only and stretch only work offline."
            : $"Check Processing files below before you {action}.";
    }

    private bool ready;
    private async void Loaded(object sender, RoutedEventArgs e) =>
        await Job("Checking this PC", CheckSetup);

    private async Task CheckSetup(CancellationToken ct)
    {
        ready = false;
        var state = await Engine.Run(["--setup", "check"], null, Report, ct);
        var files = state.GetProperty("files").EnumerateArray().ToArray();
        missing = files.Where(f => f.GetProperty("state").GetString() == "missing")
            .Select(f => f.GetProperty("id").GetString()!).ToArray();
        var invalid = files.FirstOrDefault(f => f.GetProperty("state").GetString() == "invalid");
        availableHardware = "Available on this PC   ·   " + (state.GetProperty("gpu").GetString() ?? "CPU stacking")
                          + "   ·   " + (state.GetProperty("provider").GetString() ?? "Runtime unavailable");
        Hardware.Text = availableHardware;
        ready = state.GetProperty("runtime").GetBoolean() && invalid.ValueKind == JsonValueKind.Undefined;
        Download.Visibility = missing.Length > 0 ? Visibility.Visible : Visibility.Collapsed;
        long bytes = files.Where(f => f.GetProperty("state").GetString() == "missing")
            .Sum(f => f.GetProperty("bytes").GetInt64());
        Setup.Text = invalid.ValueKind != JsonValueKind.Undefined
            ? "Check this file and move it aside if damaged, then check again.\n" + invalid.GetProperty("path").GetString()
            : !ready ? "The processing runtime could not start. Repair the installation."
            : missing.Length == 0 ? "Models and colour profiles ready."
            : bytes == 0 ? "Download the camera colour profiles before processing."
            : $"Download processing files (about {Math.Ceiling(bytes / 1e6)} MB plus profiles).";
        Announcements.Speak(Setup);
    }

    private async void Fetch(object sender, RoutedEventArgs e) =>
        await Job("Downloading processing files", async ct =>
        {
            try
            {
                foreach (var id in missing)
                {
                    Progress.IsIndeterminate = true;
                    await Engine.Run(["--setup", id], null, Report, ct);
                }
            }
            finally
            {
                if (!closed && !ct.IsCancellationRequested) await CheckSetup(ct);
            }
        });

    private async Task<string?> Folder()
    {
        var picker = new FolderPicker(AppWindow.Id);
        return (await picker.PickSingleFolderAsync())?.Path;
    }

    private async void Choose(object sender, RoutedEventArgs e) =>
        await Job("Select a folder", async ct => { if (await Folder() is string path) await Inspect(path, null, ct); });

    private async void ChooseImage(object sender, RoutedEventArgs e) =>
        await Job("Choose an image", async ct =>
        {
            var picker = new FileOpenPicker(AppWindow.Id);
            foreach (var ext in new[] { ".fit", ".fits", ".fts", ".tif", ".tiff", ".jpg", ".jpeg", ".png" })
                picker.FileTypeFilter.Add(ext);
            if (await picker.PickSingleFileAsync() is { } file) await Inspect(file.Path, null, ct);
        });

    private void Over(object sender, DragEventArgs e) =>
        e.AcceptedOperation = active == null && e.DataView.Contains(StandardDataFormats.StorageItems)
            ? DataPackageOperation.Copy : DataPackageOperation.None;

    private async void Dropped(object sender, DragEventArgs e)
    {
        var deferral = e.GetDeferral();
        try
        {
            await Job("Inspecting exposures", async ct =>
            {
                var items = await e.DataView.GetStorageItemsAsync();
                if (items.Count != 1 || string.IsNullOrEmpty(items[0].Path))
                    throw new IOException("Drop one folder of exposures or one RGB photograph.");
                await Inspect(items[0].Path, null, ct);
            });
        }
        finally { deferral.Complete(); }
    }

    private async void SelectGroup(object sender, SelectionChangedEventArgs e)
    {
        if (active == null && source != null && Groups.SelectedIndex >= 0)
            await Job("Inspecting exposures", ct => Inspect(source, groupIds[Groups.SelectedIndex], ct));
    }

    private async void EditPhoto(object sender, RoutedEventArgs e) =>
        await Job("Opening editor", async ct =>
        {
            string work = project!;
            var state = await Engine.Run(["--editor"], new { op = "open", work }, Report, ct);
            var editor = new PhotoEditor(work, state, Folder, ct);
            timer.Stop();
            Toolbar.Visibility = Body.Visibility = Visibility.Collapsed;
            EditorHost.Visibility = Visibility.Visible;
            // Window close and Alt+F4 must protect drafts just like the editor button.
            void OnClosing(Microsoft.UI.Windowing.AppWindow sender, Microsoft.UI.Windowing.AppWindowClosingEventArgs args)
            {
                if (editor.CanClose) return;
                args.Cancel = true;
                editor.RequestClose(() => Close());
            }
            var window = AppWindow;
            window.Closing += OnClosing;
            try { await editor.Show(EditorHost); }
            finally {
                window.Closing -= OnClosing;
                EditorHost.Visibility = Visibility.Collapsed;
                Toolbar.Visibility = Body.Visibility = Visibility.Visible;
            }
        }, false);

    private async void PreviousProject(object sender, RoutedEventArgs e) =>
        await Job("Opening previous project", async ct => {
            if (priorProject is not string path) return;
            var saved = await Task.Run(() => Project.Find(path), ct);
            await OpenItem(saved ?? new Project(path, Path.GetFileName(path)), ct);
        });

    private async void ReviewSelection(object sender, RoutedEventArgs e) =>
        await Job("Preparing frame previews", async ct => {
            var review = await Engine.ReadReview(new { subs = source, parent, excluded, scan_detail = "review",
                digest = scan.GetProperty("digest").GetString(), group = scan.GetProperty("group").GetString() }, ct);
            ct.ThrowIfCancellationRequested();
            var choice = await FrameReview.Show(Body.XamlRoot, review, excluded);
            if (choice == null || choice.SequenceEqual(excluded)) return;
            var match = await Engine.Run(["--session"], new { subs = source, parent, excluded = choice,
                group = scan.GetProperty("group").GetString(), group_digest = scan.GetProperty("groupDigest").GetString(),
                scan_detail = "calibration" }, Report, ct);
            var updated = scan.EnumerateObject().ToDictionary(p => p.Name, p => p.Value);
            foreach (var field in match.EnumerateObject()) updated[field.Name] = field.Value;
            scan = JsonSerializer.SerializeToElement(updated);
            excluded = choice;
            ShowCalibration();
            ReviewFrames.Content = $"Review frames · {excluded.Length} excluded";
        });

    private async void AddNight(object sender, RoutedEventArgs e) =>
        await Job("Choose additional exposures", async ct =>
        {
            if (await Folder() is string path) await Inspect(path, null, ct, project);
        });

    private async Task Inspect(string path, string? group, CancellationToken ct, string? previous = null)
    {
        parent = previous;
        excluded = [];
        ReviewFrames.Content = "Review frames…";
        pending = null;
        Resume.Visibility = Visibility.Collapsed;
        phase = "Inspecting exposures";
        UpdateStatus();
        if (group == null)
        {
            Groups.Visibility = Visibility.Collapsed;
            Groups.Items.Clear();
            groupIds.Clear();
        }
        Options.Visibility = Exports.Visibility = Visibility.Collapsed;
        CanvasMessage("Checking exposures", Path.GetFileName(path));
        project = null;
        source = path;
        Heading.Text = Path.GetFileName(path);
        Details.Text = "";
        // Review shows aggregate counts. Keep per-frame reports and JPEGs out of the UI process.
        try { scan = await Engine.Run(["--session"], new { subs = path, group, parent, scan_detail = "summary" }, Report, ct); }
        catch
        {
            CanvasMessage("Drop a Seestar folder here", "Choose the folder with your original Light FITS files.");
            throw;
        }
        if (scan.TryGetProperty("groups", out var groups))
        {
            foreach (var g in groups.EnumerateArray())
            {
                var info = g.GetProperty("info");
                groupIds.Add(g.GetProperty("id").GetString()!);
                var gain = info.GetProperty("gain");
                string value = gain.ValueKind == JsonValueKind.Null ? "unknown" : gain.ToString();
                Groups.Items.Add($"{info.GetProperty("target")} · {info.GetProperty("filter")} · {g.GetProperty("count")} frames\n" +
                    $"{info.GetProperty("seconds")} s · Gain {value} · {info.GetProperty("bayer")}\n" +
                    $"{info.GetProperty("camera")} · {info.GetProperty("width")} × {info.GetProperty("height")}");
            }
            Groups.Visibility = Visibility.Visible;
            resultFocus = Groups;
            Details.Text = "Choose one set of compatible exposures.";
            CanvasMessage("Choose an exposure group", "Select a group to check the frames and get a recommended look.");
            return;
        }
        Heading.Text = scan.GetProperty("target").GetString();
        Recipe.Items.Clear();
        var modes = scan.GetProperty("modes");
        int selected = 0;
        foreach (var mode in modes.EnumerateArray()) {
            if (scan.TryGetProperty("priorMode", out var prior) && mode.GetProperty("id").GetString() == prior.GetString())
                selected = Recipe.Items.Count;
            Recipe.Items.Add(mode.GetProperty("label").GetString());
        }
        Recipe.SelectedIndex = selected;
        resultFocus = Recipe;
        ReviewFrames.Visibility = Look.Visibility = Visibility.Visible;
        if (scan.TryGetProperty("imageFormat", out var format)) {
            ReviewFrames.Visibility = Look.Visibility = Visibility.Collapsed;
            Look.SelectedIndex = 0;
            Details.Text = $"{format} · {scan.GetProperty("width")} × {scan.GetProperty("height")} px";
            Advice.Text = modes.GetArrayLength() > 1 ? "Choose linear for an unstretched stack. Full processing requires model setup." : "Ready for editing.";
            Options.Visibility = Visibility.Visible;
            CanvasMessage(Heading.Text ?? "Photograph", "A new project will be created. Your original stays unchanged.");
            return;
        }
        ShowCalibration();
        Look.SelectedIndex = Array.IndexOf(Looks, scan.GetProperty("look").GetString());
        if (parent != null) {
            if (scan.GetProperty("priorLook").GetString() is string previousLook && Array.IndexOf(Looks, previousLook) >= 0)
                Look.SelectedIndex = Array.IndexOf(Looks, previousLook);
        }
        Advice.Text = $"Recommended · {Look.SelectedValue}\n" + scan.GetProperty("reason").GetString();
        Options.Visibility = Visibility.Visible;
        CanvasMessage(Heading.Text ?? "Photograph", "Choose a look, then select Process photograph.");
    }

    private void ShowCalibration()
    {
        var dark = scan.GetProperty("dark").GetString();
        Details.Text = $"{scan.GetProperty("camera")}\n{scan.GetProperty("count")} frames × {scan.GetProperty("exposure")} s\n" +
            (dark == null ? "No matching dark found." : $"Master dark · {dark}");
        if (scan.GetProperty("issue").GetString() is string warning) Details.Text += "\n" + warning;
        if (scan.GetProperty("darkDelta").ValueKind == JsonValueKind.Number) {
            double delta = scan.GetProperty("darkDelta").GetDouble();
            Details.Text += $"\nTemperature difference · {delta:F1} °C" + (delta > 5 ? " · Check the dark temperature." : "");
        }
        if (parent != null)
            Details.Text += $"\nAdding to {scan.GetProperty("priorCount")} previous frames. A new project will be created.";
    }

    private async void ProcessPhoto(object sender, RoutedEventArgs e) =>
        await Job("Preparing project", ct => Process(Project.New(source!, scan, Looks[Look.SelectedIndex], parent, SelectedRecipe ?? throw new IOException("Choose a processing mode."), excluded), false, ct));

    private async void ResumeProject(object sender, RoutedEventArgs e)
    {
        if (pending is Project item)
            await Job("Checking saved progress", ct => Process(item, true, ct));
    }

    private async Task Process(Project item, bool resume, CancellationToken ct)
    {
        await Task.Run(() =>
        {
            if (!resume) { item.Save(); return; }
            if (!item.Matches(Project.Find(item.Work)) || !item.HasCheckpoint)
                throw new IOException("This project has changed. Open it again from the library.");
            if (item.ImageMode == null ? !Directory.Exists(item.Source) : !File.Exists(item.Source))
                throw new IOException("Reconnect the original source and try again. " + item.Source);
        }, ct);
        CanvasMessage(item.Title, phase);
        processing = true;
        UpdateStatus();
        if (resume)
        {
            Resume.Visibility = Visibility.Collapsed;
            Details.Text = $"Continuing with the saved {item.ImageMode ?? item.Look} settings. Completed stages will be reused when valid.";
        }
        try
        {
            await Engine.Run(["--session"], item.Request(resume), Report, ct);
            await OpenItem(item with { Finished = true }, ct, completing: item);
            Activity.Text = $"Finished in {Engine.Duration(elapsed.Elapsed)}";
        }
        catch (Exception ex)
        {
            processing = false;
            if (await Task.Run(() => item.HasCheckpoint))
            {
                if (!closed) ShowPending(item);
            }
            else if (!resume)
            {
                if (!closed) CanvasMessage(item.Title, "Choose a look, then select Process photograph to try again.");
                await Task.Run(item.ForgetUnstarted);
            }
            if (ex.Message.Contains("could not fetch Gaia XP range", StringComparison.OrdinalIgnoreCase))
                throw new IOException("Colour calibration needs more Gaia star data for this field. Check your internet connection, then choose Resume processing.", ex);
            throw;
        }
        finally
        {
            processing = false;
            // A resumed job may have reported only a single model. Its provider
            // describes that stage, never the idle, cancelled or failed state.
            Hardware.Text = availableHardware;
        }
    }

    private void ShowPending(Project item)
    {
        pending = item;
        project = null;
        CanvasMessage(item.Title, "Resume processing to check saved progress and continue.");
        Options.Visibility = Groups.Visibility = Exports.Visibility = Visibility.Collapsed;
        Resume.Visibility = Visibility.Visible;
        resultFocus = Resume;
        Heading.Text = item.Title;
        Details.Text = $"Processing interrupted · {item.ImageMode ?? item.Look}\nResume to check your originals and reuse completed stages.\n{item.Source}";
    }

    private readonly HashSet<string> failedChecks = new(StringComparer.OrdinalIgnoreCase);

    private async Task ValidateFinals(string work, CancellationToken ct)
    {
        phase = "Checking JPEG and TIFF";
        Progress.IsIndeterminate = true;
        Progress.Visibility = Visibility.Visible;
        UpdateStatus();
        try
        {
            var result = await Engine.Run(["--validate-finals"], new { work }, Report, ct);
            if (result.ValueKind != JsonValueKind.Object || !result.TryGetProperty("valid", out var valid)
                || valid.ValueKind != JsonValueKind.True)
                throw new IOException("The processing engine did not confirm both files.");
            Additional.Visibility = result.TryGetProperty("canAdd", out var canAdd) && canAdd.ValueKind == JsonValueKind.True
                ? Visibility.Visible : Visibility.Collapsed;
            failedChecks.Remove(work);
        }
        catch (Exception ex) when (!ct.IsCancellationRequested)
        {
            failedChecks.Add(work);
            if (string.Equals(project, work, StringComparison.OrdinalIgnoreCase))
            {
                project = null;
                Exports.Visibility = Visibility.Collapsed;
                CanvasMessage("Project files unavailable", "Restore both files and reopen the project.");
            }
            throw new IOException("Could not verify final.jpg and final.tif. " + ex.Message, ex);
        }
    }

    private async Task OpenItem(Project item, CancellationToken ct, Project? completing = null)
    {
        if (!item.Finished)
        {
            if (!await Task.Run(() => item.HasCheckpoint, ct))
                throw new IOException("No saved checkpoint. Reconnect the project drive or open the original folder to start again.");
            ShowPending(item);
            if (await Task.Run(() => item.HasFinals, ct))
            {
                phase = "Checking last photograph";
                UpdateStatus();
                var result = await Engine.Run(["--recovery-preview"], item.Request(false), Report, ct);
                var preview = await PhotoEditor.Decode(result.GetProperty("jpeg"));
                ct.ThrowIfCancellationRequested();
                Photo.Source = preview;
                Welcome.Visibility = Visibility.Collapsed;
                Details.Text = "Read-only preview of the last verified photograph. It may be from an earlier attempt.\n" + Details.Text;
            }
            return;
        }
        await ValidateFinals(item.Work, ct);
        await Task.Run(() =>
        {
            var saved = Project.Find(item.Work);
            if (completing != null ? !completing.Matches(saved) : saved is { Finished: false })
                throw new IOException("The recovery record changed. Reopen this project from the library.");
            item.Save();
        }, ct);
        ct.ThrowIfCancellationRequested();
        Display(item.Work);
        priorProject = item.Parent;
        Prior.Visibility = priorProject == null ? Visibility.Collapsed : Visibility.Visible;
        pending = null;
        Resume.Visibility = Visibility.Collapsed;
        Heading.Text = item.Title;
        Details.Text = Path.GetFileName(item.Work);
    }

    private async void OpenProject(object sender, RoutedEventArgs e) =>
        await Job("Choose a project", async ct =>
        {
            if (await Folder() is string path)
            {
                var saved = await Task.Run(() => Project.Find(path), ct);
                await OpenItem(saved ?? new Project(path, Path.GetFileName(path)), ct);
            }
        }, false);

    private static async Task LoadThumbnail(Image image, string work)
    {
        // Give each realization its own bitmap. Scrolling away can detach it
        // while a slow project drive is still opening the file.
        var bitmap = new BitmapImage { DecodePixelWidth = 136 };
        image.Source = bitmap;
        try
        {
            var file = await StorageFile.GetFileFromPathAsync(Path.Combine(work, "final.jpg"));
            if (image.Source != bitmap) return;
            using var stream = await file.OpenReadAsync();
            if (image.Source == bitmap) await bitmap.SetSourceAsync(stream);
        }
        catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or ArgumentException or OperationCanceledException
            or System.Runtime.InteropServices.COMException)
        {
            // Missing or damaged previews must not prevent opening another project.
            if (image.Source == bitmap) image.Source = null;
        }
    }

    private async void ShowLibrary(object sender, RoutedEventArgs e) =>
        await Job("Loading projects", async ct =>
        {
            var entries = await Task.Run(Project.List);
            if (closed) return;
            if (entries.Count == 0)
            {
                Activity.Text = "No projects yet. Open a folder of exposures or choose Open project.";
                return;
            }
            timer.Stop();
            Progress.Visibility = Visibility.Collapsed;
            Activity.Text = "";
            var list = new ListView { MaxHeight = 440, IsItemClickEnabled = true,
                SelectionMode = ListViewSelectionMode.None };
            var dialog = new ContentDialog { XamlRoot = Body.XamlRoot, Title = "Project library",
                Content = list, CloseButtonText = "Close" };
            Project? chosen = null;
            foreach (var item in entries)
            {
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12,
                    Padding = new Thickness(0, 6, 0, 6), Tag = item };
                var thumbnail = new Image { Width = 68, Height = 68 };
                // Listing is cheap. Verify both files only when the user opens a project.
                string status = !item.Finished ? "Interrupted" : failedChecks.Contains(item.Work)
                    ? "Check failed · open to retry" : "Open to verify";
                // Load from the row lifecycle, even when the image has no source yet.
                if (item.Finished)
                {
                    // WinUI also uses the first row for layout. Its unload event
                    // can clear the preview while that row is still visible.
                    if (list.Items.Count == 0)
                        dialog.Opened += async (_, _) => await LoadThumbnail(thumbnail, item.Work);
                    else
                    {
                        row.Loaded += async (_, _) => await LoadThumbnail(thumbnail, item.Work);
                        row.Unloaded += (_, _) => thumbnail.Source = null;
                    }
                }
                row.Children.Add(thumbnail);
                var info = new StackPanel { VerticalAlignment = VerticalAlignment.Center, MaxWidth = 275 };
                info.Children.Add(new TextBlock { Text = item.Title, FontSize = 17, TextTrimming = TextTrimming.CharacterEllipsis });
                info.Children.Add(new TextBlock { Text = status });
                var folder = Path.GetFileName(item.Work);
                info.Children.Add(new TextBlock { Text = folder, FontSize = 12,
                    TextTrimming = TextTrimming.CharacterEllipsis });
                row.Children.Add(info);
                // Include the same session identity for screen readers. Use the
                // local timestamp from Project.New rather than reading the drive.
                var session = folder.StartsWith("Session-", StringComparison.Ordinal) && folder.Length >= 23 &&
                    DateTime.TryParseExact(folder.AsSpan(8, 15), "yyyyMMdd-HHmmss",
                        System.Globalization.CultureInfo.InvariantCulture, System.Globalization.DateTimeStyles.None,
                        out var created) ? created.ToString("G") : folder;
                Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(row,
                    $"{item.Title}, {status}, {session}");
                list.Items.Add(row);
            }
            list.ItemClick += (_, args) => { chosen = (Project)((StackPanel)args.ClickedItem).Tag; dialog.Hide(); };
            await dialog.ShowAsync();
            if (chosen != null)
            {
                timer.Start();
                await OpenItem(chosen, ct);
            }
        }, false);

    private void Display(string path)
    {
        string jpeg = Path.Combine(path, "final.jpg");
        project = path;
        Photo.Source = new BitmapImage(new Uri(jpeg));
        Welcome.Visibility = Options.Visibility = Groups.Visibility = Visibility.Collapsed;
        Exports.Visibility = Visibility.Visible;
        resultFocus = ExportJpeg;
    }

    private async void Reveal(object sender, RoutedEventArgs e) =>
        await Job("Opening project", async _ => { await Windows.System.Launcher.LaunchFolderPathAsync(project!); }, false);

    private async void Export(object sender, RoutedEventArgs e) =>
        await Job("Choose an export folder", async ct =>
        {
            // Keep export history separate from the folder of original exposures.
            var picker = new Windows.Storage.Pickers.FolderPicker
            {
                SettingsIdentifier = "DarkroomExport",
                SuggestedStartLocation = Windows.Storage.Pickers.PickerLocationId.PicturesLibrary,
                CommitButtonText = "Export here"
            };
            picker.FileTypeFilter.Add("*");
            WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(this));
            var folder = await picker.PickSingleFolderAsync();
            if (folder == null) return;
            string dest = folder.Path;
            if (string.IsNullOrEmpty(dest)) throw new IOException("Choose a local or connected export folder.");
            string ext = (string)((Button)sender).Tag;
            string work = project!;
            var target = Path.Combine(dest, $"Darkroom-{DateTime.Now:yyyyMMdd-HHmmss}.{ext}");
            phase = "Saving photograph";
            UpdateStatus();
            try
            {
                var result = await Engine.Run(["--export-final"], new { work, destination = target, format = ext }, Report, ct);
                Activity.Text = "Saved " + result.GetProperty("saved").GetString();
            }
            catch (Exception) when (!ct.IsCancellationRequested)
            {
                // Disable the project only if the originals failed verification.
                await ValidateFinals(work, ct);
                throw;
            }
        }, false);

    private void Stop(object sender, RoutedEventArgs e) => active?.Cancel();
}

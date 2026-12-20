using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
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
    private string? source, project;
    private JsonElement scan;
    private string[] missing = [];
    private readonly List<string> groupIds = [];
    private readonly Stopwatch elapsed = new();
    private readonly DispatcherTimer timer = new() { Interval = TimeSpan.FromSeconds(1) };
    private string phase = "";
    private string availableHardware = "";
    private readonly Dictionary<string, string> usedProviders = new();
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

    private void UpdateStatus() => Activity.Text = $"{phase}  ·  {elapsed.Elapsed:mm\\:ss}";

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
            usedProviders[stage] = words[2];
            Hardware.Text = string.Join("   ·   ", usedProviders.Select(pair => $"{pair.Key} on {pair.Value}"));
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
                phase = words[1] switch
                {
                    "stack" => "Aligning and stacking", "bge" => "Correcting background",
                    "color" => "Calibrating colour", "denoise" => "Reducing noise",
                    "stretch" => "Revealing detail", "finish" => "Finishing photograph",
                    _ => words[1]
                };
                Progress.IsIndeterminate = true;
            }
        }
        else if (words.Length == 4 && int.TryParse(words[2], out int n)
                 && int.TryParse(words[3], out int total) && total > 0)
        {
            Progress.IsIndeterminate = false;
            Progress.Value = 100.0 * n / total;
        }
        UpdateStatus();
    }

    private async Task Job(string label, Func<CancellationToken, Task> work, bool cancel = true)
    {
        if (active != null || closed) return;
        using var cts = active = new();
        Import.IsEnabled = Reopen.IsEnabled = Look.IsEnabled = ProcessButton.IsEnabled = Groups.IsEnabled =
            Download.IsEnabled = Check.IsEnabled = Exports.IsHitTestVisible = false;
        Cancel.Visibility = cancel ? Visibility.Visible : Visibility.Collapsed;
        Progress.Visibility = Visibility.Visible;
        Progress.IsIndeterminate = true;
        phase = label;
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
            Activity.Text = cts.IsCancellationRequested ? "Cancelled. Your originals are unchanged." : ex.Message;
        }
        finally
        {
            timer.Stop();
            active = null;
            Progress.Visibility = Cancel.Visibility = Visibility.Collapsed;
            Import.IsEnabled = Reopen.IsEnabled = Look.IsEnabled = ProcessButton.IsEnabled = Groups.IsEnabled =
                Download.IsEnabled = Check.IsEnabled = Exports.IsHitTestVisible = true;
            ProcessButton.IsEnabled = missing.Length == 0 && ready;
        }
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
        if (usedProviders.Count == 0) Hardware.Text = availableHardware;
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
                if (!closed) await CheckSetup(CancellationToken.None);
            }
        });

    private async Task<string?> Folder()
    {
        var picker = new FolderPicker(AppWindow.Id);
        return (await picker.PickSingleFolderAsync())?.Path;
    }

    private async void Choose(object sender, RoutedEventArgs e) =>
        await Job("Select a folder", async ct => { if (await Folder() is string path) await Inspect(path, null, ct); });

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
                if (items.Count != 1 || items[0] is not StorageFolder folder)
                    throw new IOException("Drop one folder of original exposures.");
                await Inspect(folder.Path, null, ct);
            });
        }
        finally { deferral.Complete(); }
    }

    private async void SelectGroup(object sender, SelectionChangedEventArgs e)
    {
        if (active == null && source != null && Groups.SelectedIndex >= 0)
            await Job("Inspecting exposures", ct => Inspect(source, groupIds[Groups.SelectedIndex], ct));
    }

    private async Task Inspect(string path, string? group, CancellationToken ct)
    {
        ResetProviders();
        phase = "Inspecting exposures";
        UpdateStatus();
        if (group == null)
        {
            Groups.Visibility = Visibility.Collapsed;
            Groups.Items.Clear();
            groupIds.Clear();
        }
        Options.Visibility = Exports.Visibility = Visibility.Collapsed;
        Photo.Source = null;
        Welcome.Visibility = Visibility.Visible;
        project = null;
        source = path;
        Heading.Text = Path.GetFileName(path);
        Details.Text = "";
        scan = await Engine.Run(["--session"], new { subs = path, group }, Report, ct);
        if (scan.TryGetProperty("groups", out var groups))
        {
            foreach (var g in groups.EnumerateArray())
            {
                var info = g.GetProperty("info");
                groupIds.Add(g.GetProperty("id").GetString()!);
                Groups.Items.Add($"{info.GetProperty("target")} · {info.GetProperty("filter")} · {info.GetProperty("seconds")}s · {g.GetProperty("count")} frames");
            }
            Groups.Visibility = Visibility.Visible;
            Details.Text = "Choose one set of compatible exposures.";
            return;
        }
        Heading.Text = scan.GetProperty("target").GetString();
        var dark = scan.GetProperty("dark").GetString();
        Details.Text = $"{scan.GetProperty("camera")}\n{scan.GetProperty("count")} frames × {scan.GetProperty("exposure")} s\n" +
            (dark == null ? "No matching dark found." : "Dark calibration available.");
        if (scan.GetProperty("issue").GetString() is string warning) Details.Text += "\n" + warning;
        if (scan.GetProperty("darkDelta").ValueKind == JsonValueKind.Number && scan.GetProperty("darkDelta").GetDouble() > 5)
            Details.Text += " Check the dark temperature (over 5 °C apart).";
        Look.SelectedIndex = Array.IndexOf(Looks, scan.GetProperty("look").GetString());
        Advice.Text = $"Recommended · {Look.SelectedValue}\n" + scan.GetProperty("reason").GetString();
        Options.Visibility = Visibility.Visible;
    }

    private void ResetProviders()
    {
        usedProviders.Clear();
        Hardware.Text = availableHardware;
    }

    private async void ProcessPhoto(object sender, RoutedEventArgs e) =>
        await Job("Preparing project", async ct =>
        {
            ResetProviders();
            var root = Environment.GetFolderPath(Environment.SpecialFolder.MyPictures);
            if (string.IsNullOrWhiteSpace(root)) throw new IOException("Your Pictures folder is unavailable.");
            string work = Path.Combine(root, "Darkroom", $"Session-{DateTime.Now:yyyyMMdd-HHmmss}-{Guid.NewGuid():N}");
            await Engine.Run(["--session"], new {
                subs = source, work, group = scan.GetProperty("group"), digest = scan.GetProperty("digest"),
                look = Looks[Look.SelectedIndex], separate = false
            }, Report, ct);
            Display(work);
            Activity.Text = $"Finished in {elapsed.Elapsed:mm\\:ss}";
        });

    private async void OpenProject(object sender, RoutedEventArgs e) =>
        await Job("Choose a project", async _ =>
        {
            if (await Folder() is string path)
            {
                Display(path);
                ResetProviders();
                Heading.Text = "Saved photograph";
                Details.Text = Path.GetFileName(path);
            }
        }, false);

    private void Display(string path)
    {
        string jpeg = Path.Combine(path, "final.jpg");
        if (!File.Exists(jpeg) || !File.Exists(Path.Combine(path, "final.tif")))
            throw new IOException("Choose a completed Darkroom project containing final.jpg and final.tif.");
        project = path;
        Photo.Source = new BitmapImage(new Uri(jpeg));
        Welcome.Visibility = Options.Visibility = Groups.Visibility = Visibility.Collapsed;
        Exports.Visibility = Visibility.Visible;
    }

    private async void Reveal(object sender, RoutedEventArgs e) =>
        await Job("Opening project", async _ => { await Windows.System.Launcher.LaunchFolderPathAsync(project!); }, false);

    private async void Export(object sender, RoutedEventArgs e) =>
        await Job("Choose an export folder", async ct =>
        {
            var dest = await Folder();
            if (dest == null) return;
            string ext = (string)((Button)sender).Tag;
            var target = Path.Combine(dest, $"Darkroom-{DateTime.Now:yyyyMMdd-HHmmss}.{ext}");
            await using var input = File.OpenRead(Path.Combine(project!, "final." + ext));
            await using var output = new FileStream(target, FileMode.CreateNew, FileAccess.Write, FileShare.None);
            try { await input.CopyToAsync(output, ct); await output.FlushAsync(ct); }
            catch { await output.DisposeAsync(); File.Delete(target); throw; }
            Activity.Text = "Saved " + target;
        }, false);

    private void Stop(object sender, RoutedEventArgs e) => active?.Cancel();
}

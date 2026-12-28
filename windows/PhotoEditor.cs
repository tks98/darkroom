using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media.Imaging;
using System.Text.Json;
using Windows.Storage.Streams;

namespace Darkroom;

// The helper owns the recipe, looks, validation, rendering and version store.
// Native controls only hold the current draft and the last displayed preview.
internal sealed partial class PhotoEditor
{
    private readonly Grid view = new();
    private readonly Image picture = new() { Stretch = Microsoft.UI.Xaml.Media.Stretch.Uniform };
    private readonly TextBlock message = new() { TextWrapping = TextWrapping.Wrap };
    private readonly ScrollViewer scroll = new();
    private readonly ContentControl settings = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch };
    private readonly StackPanel tools = new() { Spacing = 10 };
    private readonly StackPanel gallery = new() { Spacing = 5 };
    private readonly ComboBox mask = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox saved = new() { Header = "Saved versions", HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly TextBox name = new() { PlaceholderText = "Name this version", MaxLength = 80 };
    private readonly ToggleButton before = new() { Content = "Show original" };
    private readonly Dictionary<string, Slider> sliders = new();
    private readonly Dictionary<string, double> defaults = new();
    private readonly string work, revision;
    private readonly Func<Task<string?>> folder;
    private readonly Button close = new() { Content = "Close" };
    private readonly TaskCompletionSource<bool> done = new(TaskCreationOptions.RunContinuationsAsynchronously);
    private CancellationTokenSource? pending;
    private bool loading, writing, valid, failed, canUndo, canRedo;
    private readonly List<Button> commands = new();
    private readonly List<Button> writes = new();
    private readonly EditorReader reader = new();
    private object history = new { entries = Array.Empty<object>(), cursor = 0 };
    private readonly Button undo = new() { Content = "Undo", IsEnabled = false };
    private readonly Button redo = new() { Content = "Redo", IsEnabled = false };
    private JsonElement versions;
    private readonly CancellationToken token;

    internal PhotoEditor(string path, JsonElement state, Func<Task<string?>> pick, CancellationToken ct)
    {
        if (state.GetProperty("schema").GetInt32() != 1) throw new IOException("Update the app and workspace helper together.");
        work = path;
        revision = state.GetProperty("revision").GetString()!;
        folder = pick;
        token = ct;
        view.ColumnDefinitions.Add(new ColumnDefinition());
        view.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(302) });
        view.RowDefinitions.Add(new RowDefinition());
        view.RowDefinitions.Add(new RowDefinition { Height = new GridLength(0) });
        view.SizeChanged += (_, e) =>
        {
            bool narrow = e.NewSize.Width < 690;
            view.ColumnDefinitions[1].Width = new GridLength(narrow ? 0 : 302);
            view.RowDefinitions[1].Height = new GridLength(narrow ? e.NewSize.Height * .52 : 0);
            Grid.SetColumn(scroll, narrow ? 0 : 1);
            Grid.SetRow(scroll, narrow ? 1 : 0);
        };
        var panel = new StackPanel { Spacing = 10, Padding = new Thickness(14) };
        scroll.Content = panel;
        Grid.SetColumn(scroll, 1);

        view.Children.Add(scroll);
        AutomationProperties.SetName(picture, "Photograph preview");
        AutomationProperties.SetName(name, "Version name");
        AutomationProperties.SetName(saved, "Saved versions");
        var nav = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 5 };
        nav.Children.Add(undo);
        nav.Children.Add(redo);
        nav.Children.Add(close);
        panel.Children.Add(nav);
        undo.AccessKey = "U";
        redo.AccessKey = "R";
        AutomationProperties.SetAutomationId(message, "EditorStatus");
        view.Loaded += (_, _) => before.Focus(FocusState.Programmatic);
        undo.Click += (_, _) => Preview(-1);
        redo.Click += (_, _) => Preview(1);
        close.Click += (_, _) => RequestClose();
        panel.Children.Add(message);
        settings.Content = tools;
        panel.Children.Add(settings);
        tools.Children.Add(before);
        before.Click += (_, _) => { loading = true; mode.SelectedIndex = 0; mask.SelectedIndex = 0; loading = false; Preview(); };
        BuildCanvas();
        AutomationProperties.SetName(mask, "Photograph or mask");
        foreach (var item in state.GetProperty("views").EnumerateArray()) mask.Items.Add(item.GetString());
        mask.SelectedIndex = 0;
        tools.Children.Add(mask);
        mask.SelectionChanged += (_, _) => { if (!loading) { loading = true; mode.SelectedIndex = 0; before.IsChecked = false; loading = false; Preview(); } };
        var presets = state.GetProperty("presets");
        if (presets.EnumerateObject().Any()) Add("Choose a look…", () => Choices(presets, false));
        Add("Suggest selective edits", () => Choices(presets, true));
        tools.Children.Add(gallery);
        tools.Children.Add(saved);
        Versions(state);
        saved.SelectionChanged += (_, _) =>
        {
            if (saved.SelectedIndex >= 0) {
                Set(versions[saved.SelectedIndex].GetProperty("edits"), true);
                saved.SelectedIndex = -1;
            }
        };
        tools.Children.Add(name);
        writes.Add(Add("Save version", () => Write(null)));
        var exports = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        tools.Children.Add(exports);
        writes.Add(Add("Export JPEG", () => Write("jpg"), exports));
        writes.Add(Add("16-bit TIFF", () => Write("tif"), exports));
        Add("Reset edits", () => Set(default, true));
        var groups = new Dictionary<string, StackPanel>();
        foreach (var c in state.GetProperty("controls").EnumerateArray())
        {
            string key = c.GetProperty("key").GetString()!, section = c.GetProperty("section").GetString()!;
            if (!groups.TryGetValue(section, out var group)) {
                group = new StackPanel { Spacing = 6 };
                groups.Add(section, group);
                tools.Children.Add(new Expander { Header = section, Content = group,
                    HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch });
            }
            var s = new Slider { Header = c.GetProperty("label").GetString(), Minimum = c.GetProperty("min").GetDouble(),
                Maximum = c.GetProperty("max").GetDouble(), StepFrequency = c.GetProperty("step").GetDouble(),
                Value = c.GetProperty("initial").GetDouble() };
            s.SmallChange = s.StepFrequency;
            s.LargeChange = Math.Min(s.Maximum - s.Minimum, 10 * s.StepFrequency);
            AutomationProperties.SetName(s, $"{section}, {s.Header}");
            AutomationProperties.SetAutomationId(s, "Edit-" + key);
            sliders.Add(key, s);
            defaults.Add(key, s.Value);
            s.ValueChanged += (_, _) => { if (!loading) { before.IsChecked = false; Preview(slider: true); } };
            group.Children.Add(s);
        }
        picture.Source = new BitmapImage(new Uri(Path.Combine(work,"final.jpg")));
        message.Text = "Save a version to keep changes. The project original stays unchanged.";
    }

    private Button Add(string label, Action action, StackPanel? target = null)
    {
        var button = new Button { Content = label, HorizontalAlignment = HorizontalAlignment.Stretch };
        button.Click += (_, _) => action();
        (target ?? tools).Children.Add(button);
        if (target != gallery) commands.Add(button);
        return button;
    }

    private void RefreshCommands()
    {
        bool ready = pending == null && !writing;
        close.IsEnabled = !writing;
        undo.IsEnabled = ready && (failed || canUndo);
        redo.IsEnabled = ready && !failed && canRedo;
        saved.IsEnabled = ready && saved.Items.Count > 0;
        foreach (var button in commands) button.IsEnabled = ready;
        bool edited = before.IsChecked != true && mask.SelectedIndex == 0 && Mode == "";
        foreach (var button in writes) button.IsEnabled = ready && valid && edited;
        overlay.IsHitTestVisible = ready && valid;
    }

    private bool confirmingClose;
    internal bool CanClose => done.Task.IsCompleted || (!writing && !confirmingClose && !HasUnsavedChanges());

    internal async void RequestClose(Action? closeWindow = null)
    {
        if (writing || confirmingClose) return;
        confirmingClose = true;
        try {
            if (HasUnsavedChanges()) {
                var confirm = new ContentDialog {
                    XamlRoot = view.XamlRoot, Title = "Discard unsaved edits?",
                    Content = "Save a version to reopen these edits later. Your original and saved versions will stay unchanged.",
                    PrimaryButtonText = "Discard edits", CloseButtonText = "Keep editing", DefaultButton = ContentDialogButton.Close
                };
                if (await confirm.ShowAsync() != ContentDialogResult.Primary) return;
            }
            pending?.Cancel();
            if (done.TrySetResult(true)) closeWindow?.Invoke();
        } catch (Exception ex) { message.Text = ex.Message; }
        finally { confirmingClose = false; }
    }

    private bool HasUnsavedChanges()
    {
        var draft = Values();
        if (draft.All(p => p.Value == defaults[p.Key])) return false;
        return !versions.EnumerateArray().Any(v => draft.All(p =>
            p.Value == (v.GetProperty("edits").TryGetProperty(p.Key, out var x) ? x.GetDouble() : defaults[p.Key])));
    }

    private void Versions(JsonElement result)
    {
        loading = true;
        reference.Items.Clear();
        reference.Items.Add("Original");
        saved.Items.Clear();
        versions = result.GetProperty("versions");
        foreach (var v in versions.EnumerateArray()) {
            saved.Items.Add(v.GetProperty("name").GetString());
            reference.Items.Add(v.GetProperty("name").GetString());
        }
        reference.SelectedIndex = 0;
        loading = false;
        RefreshCommands();
    }

    private void Set(JsonElement edits, bool reset, bool render = true)
    {
        loading = true;
        mode.SelectedIndex = 0;
        if (reset) foreach (var (key, value) in defaults) sliders[key].Value = value;
        if (edits.ValueKind == JsonValueKind.Object)
            foreach (var item in edits.EnumerateObject()) sliders[item.Name].Value = item.Value.GetDouble();
        mask.SelectedIndex = 0;
        before.IsChecked = false;
        loading = false;
        if (render) Preview();
    }

    private Dictionary<string, double> Values() => sliders.ToDictionary(p => p.Key, p => p.Value.Value);

    internal static async Task<BitmapImage> Decode(JsonElement jpeg)
    {
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream)) {
            writer.WriteBytes(jpeg.GetBytesFromBase64());
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var image = new BitmapImage();
        await image.SetSourceAsync(stream);
        return image;
    }

    private async void Choices(JsonElement presets, bool guide)
    {
        if (pending != null || writing) return;
        using var request = CancellationTokenSource.CreateLinkedTokenSource(token);
        pending = request;
        settings.IsEnabled = false;
        RefreshCommands();
        try {
            message.Text = guide ? "Checking the photograph…" : "Preparing look previews…";
            var result = await reader.Run(new { op = guide ? "guide" : "looks", work, revision, edits = Values() }, request.Token);
            request.Token.ThrowIfCancellationRequested();
            gallery.Children.Clear();
            if (guide) {
                foreach (var suggestion in result.GetProperty("suggestions").EnumerateArray())
                    Add(suggestion.GetProperty("label").GetString()!, () => Set(suggestion.GetProperty("edits"), false), gallery);
                message.Text = gallery.Children.Count == 0 ? "No further selective adjustments suggested." : "Select a suggestion to preview it.";
                return;
            }
            foreach (var item in presets.EnumerateObject()) {
                var image = await Decode(result.GetProperty("thumbnails").GetProperty(item.Name));
                request.Token.ThrowIfCancellationRequested();
                var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 10 };
                row.Children.Add(new Image { Width = 90, Height = 64, Source = image });
                row.Children.Add(new TextBlock { Text = item.Name, VerticalAlignment = VerticalAlignment.Center });
                var button = new Button { Content = row, HorizontalAlignment = HorizontalAlignment.Stretch };
                AutomationProperties.SetName(button, item.Name);
                button.Click += (_, _) => Set(item.Value, false);
                gallery.Children.Add(button);
            }
            message.Text = "Choose a look to preview it.";
        } catch (Exception ex) { if (!request.IsCancellationRequested) {
            message.Text = ex.Message;
            if (Mode == "sky" && ex.Message.Contains("catalogue required")) catalogue.Visibility = Visibility.Visible;
        } }
        finally {
            if (pending == request) {
                pending = null;
                settings.IsEnabled = true;
                RefreshCommands();
            }
        }
    }

    private async void Preview(int step = 0, bool slider = false)
    {
        if (done.Task.IsCompleted || writing || !settings.IsEnabled) return;
        bool restore = step == -1 && failed;
        if (step != 0) {
            if (pending != null) return;
            Set(default, false, false);
            settings.IsEnabled = false;
        }
        valid = false;
        comparison.Source = null;
        overlay.Children.Clear();
        catalogue.Visibility = Visibility.Collapsed;
        gallery.Children.Clear();
        pending?.Cancel();
        using var request = CancellationTokenSource.CreateLinkedTokenSource(token);
        pending = request;
        RefreshCommands();
        try {
            message.Text = "Updating preview…";
            if (slider) await Task.Delay(90, request.Token);
            bool original = before.IsChecked == true;
            object? other = Mode == "compare" && reference.SelectedIndex > 0 ? versions[reference.SelectedIndex-1].GetProperty("edits") : null;
            bool fetch = download && Mode == "sky"; download = false;
            var result = await reader.Run(new { op = "preview", work, revision, edits = Values(), history, step, restore, canvas = Mode, reference = other, download = fetch, before = original, mask = mask.SelectedIndex }, request.Token);
            request.Token.ThrowIfCancellationRequested();
            var image = await Decode(result.GetProperty("jpeg"));
            request.Token.ThrowIfCancellationRequested();
            var bars = await Decode(result.GetProperty("histogram"));
            request.Token.ThrowIfCancellationRequested();
            var otherImage = result.TryGetProperty("comparison",out var alt) ? await Decode(alt) : null;
            if (request.IsCancellationRequested) return;
            if (step != 0) Set(result.GetProperty("edits"), true, false);
            history = result.GetProperty("history");
            canUndo = result.GetProperty("canUndo").GetBoolean();
            canRedo = result.GetProperty("canRedo").GetBoolean();
            picture.Source = image;
            histogram.Source = bars;
            comparison.Source = otherImage;
            result.TryGetProperty("sky", out sky);
            aspect = result.GetProperty("width").GetDouble()/result.GetProperty("height").GetDouble();
            valid = true;
            failed = false;
            Draw();
            message.Text = (original ? "Original" : mask.SelectedIndex == 0 ? "Edited" : "Mask preview") + $" · {result.GetProperty("width")} × {result.GetProperty("height")} px";
        } catch (Exception ex) { if (!request.IsCancellationRequested) {
            failed = true;
            message.Text = ex.Message + " Use Undo to retry the last accepted edit.";
            if (Mode == "sky" && ex.Message.Contains("catalogue required")) catalogue.Visibility = Visibility.Visible;
        } }
        finally {
            if (pending == request) {
                pending = null;
                if (step != 0) settings.IsEnabled = true;
                RefreshCommands();
                if (!request.IsCancellationRequested && failed && !done.Task.IsCompleted) {
                    // Preserve focus on the editable slider. A failed history
                    // request disabled the entire panel, so restore it to Undo.
                    if (step != 0) undo.Focus(FocusState.Keyboard);
                    Announcements.Speak(message);
                }
            }
        }
    }

    private async void Write(string? extension)
    {
        if (writing) return;
        if (pending != null) { message.Text = "Wait for the preview before saving."; return; }
        if (!valid) { message.Text = "Resolve the preview error before saving."; return; }
        if (before.IsChecked == true || mask.SelectedIndex != 0 || Mode != "") {
            message.Text = "Return to the edited photograph before saving.";
            return;
        }
        writing = true;
        settings.IsEnabled = false;
        RefreshCommands();
        try {
            string? destination = null;
            if (extension != null) {
                if (await folder() is not string dir) return;
                destination = Path.Combine(dir, $"Darkroom-edit-{DateTime.Now:yyyyMMdd-HHmmss-fff}.{extension}");
            }
            string op = extension == null ? "save" : "export";
            message.Text = "Saving edits…";
            var result = await Engine.Run(["--editor"], new { op, work, revision, edits = Values(), name = name.Text, destination, format = extension },
                _ => { }, token);
            if (extension == null) {
                Versions(result);
                name.Text = "";
                message.Text = "Version saved.";
            } else message.Text = "Saved " + result.GetProperty("saved").GetString();
        } catch (Exception ex) { message.Text = ex.Message; }
        finally { writing = false; settings.IsEnabled = true; RefreshCommands(); Announcements.Speak(message); }
    }

    internal async Task Show(Grid host)
    {
        host.Children.Add(view);
        Preview();
        try { await done.Task.WaitAsync(token); }
        finally {
            pending?.Cancel();
            host.Children.Remove(view);
            await reader.Drain();
        }
    }
}

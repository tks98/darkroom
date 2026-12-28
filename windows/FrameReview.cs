using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Automation;

namespace Darkroom;

internal static class FrameReview
{
    internal static async Task<int[]?> Show(XamlRoot root, ReviewCard[] cards, int[] excluded)
    {
        int count = cards.Length;
        if (count == 0) throw new IOException("No exposures to review.");
        var omitted = new HashSet<int>(excluded);
        var panel = new StackPanel { Spacing = 8 };
        // Leave room for warnings and both selection actions in a short window.
        var preview = new Image { Height = Math.Clamp(root.Size.Height - 405, 80, 155) };
        var metrics = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var keep = new CheckBox { AccessKey = "I" };
        var index = new Slider { Minimum = 1, Maximum = Math.Max(count, 2), Value = 1, StepFrequency = 1,
            Header = "Exposure", SmallChange = 1, LargeChange = 10, IsEnabled = count > 1 };
        AutomationProperties.SetName(index, "Exposure number");
        index.PreviewKeyDown += SliderKeys.Page;
        AutomationProperties.SetAutomationId(index, "ReviewExposure");
        AutomationProperties.SetAutomationId(keep, "IncludeExposure");
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
        panel.Children.Add(preview);
        panel.Children.Add(metrics);
        panel.Children.Add(index);
        panel.Children.Add(keep);
        panel.Children.Add(actions);
        var scroll = new ScrollViewer { Content = panel, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        var dialog = new ContentDialog { XamlRoot = root, Title = "Review exposures", Content = scroll,
            PrimaryButtonText = "Apply selection", CloseButtonText = "Cancel" };
        int Current() => Math.Clamp((int)Math.Round(index.Value)-1, 0, count-1);
        void Summary() {
            keep.IsChecked = !omitted.Contains(Current());
            keep.Content = $"Include exposure {Current()+1} of {count} · {count-omitted.Count} kept";
            dialog.IsPrimaryButtonEnabled = omitted.Count < count;
        }
        bool decoding = false, closed = false;
        async Task Update() {
            metrics.Text = cards[Current()].Caption;
            AutomationProperties.SetHelpText(index, metrics.Text);
            AutomationProperties.SetHelpText(keep, metrics.Text);
            Summary();
            preview.Source = null;
            // Keep at most one bitmap decode in flight while scrubbing or
            // holding an arrow key. Drop superseded results on completion.
            if (decoding) return;
            decoding = true;
            try {
                while (!closed) {
                    int row = Current();
                    try {
                        var image = await PhotoEditor.Decode(cards[row].Jpeg);
                        if (closed) return;
                        if (row != Current()) continue;
                        preview.Source = image;
                    } catch (Exception) {
                        if (closed) return;
                        if (row != Current()) continue;
                        metrics.Text += "\nNo thumbnail available.";
                        AutomationProperties.SetHelpText(index, metrics.Text);
                        AutomationProperties.SetHelpText(keep, metrics.Text);
                    }
                    Announcements.Speak(metrics);
                    break;
                }
            } finally { decoding = false; }
        }
        void ButtonFor(string label, Action action) {
            var button = new Button { Content = label };
            button.Click += (_, _) => { action(); Summary(); };
            actions.Children.Add(button);
        }
        ButtonFor("Include all", omitted.Clear);
        ButtonFor("Exclude warnings", () => {
            for (int i = 0; i < count; i++)
                if (cards[i].Warning) omitted.Add(i);
        });
        keep.Click += (_, _) => {
            if (keep.IsChecked == true) omitted.Remove(Current()); else omitted.Add(Current());
            Summary();
        };
        index.ValueChanged += async (_, _) => await Update();
        Summary();
        dialog.Opened += async (_, _) => {
            Control first = index.IsEnabled ? index : keep;
            first.Focus(FocusState.Keyboard);
            await Update();
        };
        try {
            return await dialog.ShowAsync() == ContentDialogResult.Primary ? omitted.Order().ToArray() : null;
        } finally { closed = true; }
    }
}

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using System.Text.Json;

namespace Darkroom;

internal static class FrameReview
{
    internal static async Task<int[]?> Show(XamlRoot root, JsonElement cards, int[] excluded)
    {
        int count = cards.GetArrayLength();
        if (count == 0) throw new IOException("No exposures to review.");
        var omitted = new HashSet<int>(excluded);
        var panel = new StackPanel { Spacing = 8 };
        // Leave room for warnings and both selection actions in a short window.
        var preview = new Image { Height = Math.Clamp(root.Size.Height - 405, 80, 155) };
        var metrics = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var keep = new CheckBox();
        var index = new Slider { Minimum = 1, Maximum = Math.Max(count, 2), Value = 1, StepFrequency = 1,
            Header = "Exposure", IsEnabled = count > 1 };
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
        int ticket = 0;
        async Task Update() {
            int n = ++ticket;
            var card = cards[Current()];
            metrics.Text = card.GetProperty("caption").GetString();
            Summary();
            preview.Source = null;
            try {
                var image = await PhotoEditor.Decode(card.GetProperty("jpeg"));
                if (ticket == n) preview.Source = image;
            } catch (Exception) { if (ticket == n) metrics.Text += "\nNo thumbnail available."; }
        }
        void ButtonFor(string label, Action action) {
            var button = new Button { Content = label };
            button.Click += (_, _) => { action(); Summary(); };
            actions.Children.Add(button);
        }
        ButtonFor("Include all", omitted.Clear);
        ButtonFor("Exclude warnings", () => {
            for (int i = 0; i < count; i++)
                if (cards[i].GetProperty("warning").GetBoolean()) omitted.Add(i);
        });
        keep.Click += (_, _) => {
            if (keep.IsChecked == true) omitted.Remove(Current()); else omitted.Add(Current());
            Summary();
        };
        index.ValueChanged += async (_, _) => await Update();
        await Update();
        return await dialog.ShowAsync() == ContentDialogResult.Primary ? omitted.Order().ToArray() : null;
    }
}

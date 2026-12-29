using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace Darkroom;

internal static class SliderKeys
{
    // A surrounding ScrollViewer can take the page keys even when the
    // slider has focus. Handle them before that scroll or any native step.
    internal static void Page(object sender, KeyRoutedEventArgs e)
    {
        if (e.Handled || sender is not Slider slider) return;
        int direction = e.Key switch
        {
            VirtualKey.PageUp => 1,
            VirtualKey.PageDown => -1,
            _ => 0
        };
        if (direction == 0) return;
        e.Handled = true;
        slider.Value = Math.Clamp(slider.Value + direction * slider.LargeChange,
                                  slider.Minimum, slider.Maximum);
    }
}

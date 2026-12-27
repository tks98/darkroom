using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using System.Text.Json;
using Windows.Foundation;
using Rectangle = Microsoft.UI.Xaml.Shapes.Rectangle;

namespace Darkroom;

internal sealed partial class PhotoEditor
{
    private readonly Canvas overlay = new() { Background = new SolidColorBrush(Colors.Transparent) };
    private readonly Image comparison = new() { Stretch = Stretch.Uniform, IsHitTestVisible = false };
    private readonly Image histogram = new() { Stretch = Stretch.Fill, Height = 72 };
    private readonly ComboBox mode = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly ComboBox reference = new() { HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
    private readonly Button catalogue = new() { Content = "Download verified sky catalogue (9 MB)", Visibility = Visibility.Collapsed };
    private readonly TextBlock hint = new() { TextWrapping = TextWrapping.Wrap };
    private JsonElement sky;
    private readonly Slider divider = new() {
        Header = "Comparison divider (%)", Minimum = 0, Maximum = 100, Value = 50,
        StepFrequency = 1, SmallChange = 1, LargeChange = 10, Visibility = Visibility.Collapsed
    };
    private double aspect;
    private int corner = -1;
    private bool download;
    private string Mode => mode.SelectedIndex switch { 1 => "compare", 2 => "crop", 3 => "sky", _ => "" };
    private static readonly string[] Edges = ["trimLeft", "trimTop", "trimRight", "trimBottom"];

    private void BuildCanvas()
    {
        var stage = new Grid();
        stage.Children.Add(picture);
        stage.Children.Add(comparison);
        stage.Children.Add(overlay);
        view.Children.Add(stage);
        foreach (var label in new[] { "Edit", "Compare · drag divider", "Crop · drag corners", "Identify sky" }) mode.Items.Add(label);
        mode.SelectedIndex = 0;
        AutomationProperties.SetName(mode, "Canvas tool");
        AutomationProperties.SetName(reference, "Compare against");
        tools.Children.Add(mode);
        tools.Children.Add(reference);
        AutomationProperties.SetName(divider, "Comparison divider (%)");
        AutomationProperties.SetAutomationId(divider, "ComparisonDivider");
        divider.PreviewKeyDown += SliderKeys.Page;
        divider.ValueChanged += (_, _) => Draw();
        tools.Children.Add(divider);
        tools.Children.Add(hint);
        tools.Children.Add(catalogue);
        tools.Children.Add(histogram);
        AutomationProperties.SetName(histogram, "RGB histogram. Use Levels for keyboard adjustments.");
        ToolTipService.SetToolTip(histogram, "Click the left or right half to set black or white. Use Levels to fine-tune.");
        histogram.PointerPressed += (_, e) => {
            if (!valid || histogram.ActualWidth <= 0) return;
            double x = Math.Clamp(e.GetCurrentPoint(histogram).Position.X / histogram.ActualWidth, 0, 1);
            sliders[x < .5 ? "levelBlack" : "levelWhite"].Value = Math.Min(1, Math.Min(x, 1-x)/.49);
        };
        mode.SelectionChanged += (_, _) => {
            divider.Visibility = reference.Visibility = Mode == "compare" ? Visibility.Visible : Visibility.Collapsed;
            hint.Text = Mode switch {
                "crop" => "Drag a corner, then choose Edit to see the crop.",
                "compare" => "Reference on the left, edit on the right. Drag the divider or use the slider’s arrow keys.",
                "sky" => "D3-Celestial · labels are preview only.",
                _ => ""
            };
            if (loading) return;
            loading = true; before.IsChecked = false; mask.SelectedIndex = 0; loading = false;
            Preview();
        };
        reference.SelectionChanged += (_, _) => { if (!loading && Mode == "compare") Preview(); };
        catalogue.Click += (_, _) => { download = true; Preview(); };
        overlay.SizeChanged += (_, _) => Draw();
        overlay.PointerPressed += (_, e) => {
            if (!valid || Mode is not ("crop" or "compare")) return;
            var r = ImageBounds();
            var p = e.GetCurrentPoint(overlay).Position;
            if (!r.Contains(p)) return;
            var edges = Trim();
            corner = (p.X > r.X+r.Width*(edges[0]+1-edges[2])/2 ? 1 : 0)
                   + (p.Y > r.Y+r.Height*(edges[1]+1-edges[3])/2 ? 2 : 0);
            overlay.CapturePointer(e.Pointer);
            Drag(e);
        };
        overlay.PointerMoved += (_, e) => { if (corner >= 0) Drag(e); };
        overlay.PointerReleased += (_, e) => overlay.ReleasePointerCapture(e.Pointer);
        overlay.PointerCaptureLost += (_, _) => {
            if (corner >= 0 && Mode == "crop") Preview();
            corner = -1;
        };
    }

    private Rect ImageBounds()
    {
        double w = Math.Min(overlay.ActualWidth, overlay.ActualHeight * aspect);
        double h = aspect > 0 ? w/aspect : 0;
        return new Rect((overlay.ActualWidth-w)/2, (overlay.ActualHeight-h)/2, w, h);
    }
    private double[] Trim() => Edges.Select(k => sliders[k].Value / 100).ToArray();
    private void Drag(PointerRoutedEventArgs e)
    {
        var r = ImageBounds();
        if (r.Width <= 0 || r.Height <= 0) return;
        var p = e.GetCurrentPoint(overlay).Position;
        double x = (p.X-r.X)/r.Width, y = (p.Y-r.Y)/r.Height;
        if (Mode == "compare") { divider.Value = 100 * Math.Clamp(x, 0, 1); return; }
        if (Mode == "crop") {
            loading = true;
            var edges = Trim();
            int i = (corner & 1)*2, j = 1+(corner & 2);
            sliders[Edges[i]].Value = 100*Math.Clamp(i == 0 ? x : 1-x, 0, Math.Max(0,.99-edges[2-i]));
            sliders[Edges[j]].Value = 100*Math.Clamp(j == 1 ? y : 1-y, 0, Math.Max(0,.99-edges[4-j]));
            loading = false;
        }
        Draw();
    }

    private void Draw()
    {
        overlay.Children.Clear();
        if (!valid || aspect <= 0) return;
        var r = ImageBounds();
        if (r.Width < 4 || r.Height < 4) return;
        void Put(FrameworkElement item, double x, double y) {
            item.IsHitTestVisible = false;
            Canvas.SetLeft(item, x);
            Canvas.SetTop(item, y);
            overlay.Children.Add(item);
        }
        var white = new SolidColorBrush(Colors.White);
        if (Mode == "compare") {
            double x = r.X+r.Width*divider.Value/100;
            comparison.Clip = new RectangleGeometry { Rect = new Rect(0,0,x,overlay.ActualHeight) };
            Put(new Rectangle { Width = 2, Height = r.Height, Fill = white },x-1,r.Y);
        } else if (Mode == "crop") {
            var t = Trim();
            double x = r.X+t[0]*r.Width, y = r.Y+t[1]*r.Height;
            double w = Math.Max(1,(1-t[0]-t[2])*r.Width), h = Math.Max(1,(1-t[1]-t[3])*r.Height);
            Put(new Rectangle { Width = w, Height = h, Stroke = white, StrokeThickness = 1.5 },x,y);
            foreach (double a in new[] { x, x+Math.Max(0,w-9) })
                foreach (double b in new[] { y, y+Math.Max(0,h-9) })
                    Put(new Rectangle { Width = 9, Height = 9, Fill = white },a,b);
        } else if (Mode == "sky" && sky.ValueKind == JsonValueKind.Object) {
            foreach (var o in sky.GetProperty("labels").EnumerateArray()) {
                double x = r.X+r.Width*o.GetProperty("x").GetDouble(), y = r.Y+r.Height*o.GetProperty("y").GetDouble();
                Put(new Rectangle { Width = 6, Height = 6, Stroke = white }, x-3,y-3);
                Put(new Border { Background = new SolidColorBrush(Windows.UI.Color.FromArgb(165,0,0,0)),
                    Child = new TextBlock { Text = o.GetProperty("name").GetString(), FontSize = 12, Foreground = white } },
                    Math.Max(r.X,Math.Min(x+5,r.Right-90)),Math.Max(r.Y,y-18));
            }
        }
    }
}

using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Foundation;

namespace RadianceMusic.Controls;

/// <summary>Its children side by side, on to another line where the window is too narrow, each line centred.</summary>
internal sealed class WrapRow : Panel
{
    public double Gap { get; init; } = 6;

    private List<(List<UIElement> Items, double Width, double Height)> Lines(double room)
    {
        var lines = new List<(List<UIElement>, double, double)>();
        var (items, width, height) = (new List<UIElement>(), 0.0, 0.0);
        foreach (var c in Children.Where(c => c.Visibility == Visibility.Visible))
        {
            var d = c.DesiredSize;
            if (items.Count > 0 && width + Gap + d.Width > room)
            {
                lines.Add((items, width, height));
                (items, width, height) = (new List<UIElement>(), 0, 0);
            }
            width += (items.Count > 0 ? Gap : 0) + d.Width;
            height = Math.Max(height, d.Height);
            items.Add(c);
        }
        if (items.Count > 0) lines.Add((items, width, height));
        return lines;
    }

    protected override Size MeasureOverride(Size room)
    {
        foreach (var c in Children) c.Measure(new Size(room.Width, double.PositiveInfinity));
        var lines = Lines(room.Width);
        return lines.Count == 0 ? new Size(0, 0) : new Size(lines.Max(l => l.Width), lines.Sum(l => l.Height) + Gap * (lines.Count - 1));
    }

    protected override Size ArrangeOverride(Size size)
    {
        var y = 0.0;
        foreach (var (items, width, height) in Lines(size.Width + 0.5))
        {
            var x = Math.Max(0, (size.Width - width) / 2);
            foreach (var c in items)
            {
                c.Arrange(new Rect(x, y + (height - c.DesiredSize.Height) / 2, c.DesiredSize.Width, c.DesiredSize.Height));
                x += c.DesiredSize.Width + Gap;
            }
            y += height + Gap;
        }
        return size;
    }
}

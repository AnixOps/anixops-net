using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Foundation;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// The name cell of a table row (AnixOps Design N9, N34): a lead (the unfold button and the status dot), the name, then
/// the role tag directly after the name, then the captions, all from the left with the same gap. The name is the only
/// part that gives way: while everything fits the tag follows the name's own end, not the cell's; when it does not,
/// the captions are left out first (they are said again in the unfolded row), and only then is the name cut, never
/// below <see cref="MinName"/> and never so that the tag is cut instead. A <see cref="Grid"/> cannot do this: a star
/// column puts what follows it at the far end, an automatic one never shrinks.
/// </summary>
internal sealed class NameStrip : Panel
{
    private int kept;
    private double nameWidth;

    /// <summary>The space between two parts.</summary>
    public double Gap { get; set; } = 6;

    /// <summary>
    /// Whether the captions may be shown at all. A table that is down to the name and its last column has no room for a
    /// second, smaller line of text beside a value (a key and a value share one size and one baseline); the captions
    /// are then left out, as they are when the width is short, and said in the details.
    /// </summary>
    public bool Captions { get; set; } = true;

    /// <summary>The least width the name keeps before the tag is moved over it.</summary>
    public double MinName { get; set; } = 48;

    /// <summary>
    /// The width the whole name needs, when the name is cut by something else than the width it is given (a text cut in
    /// the middle shows less than it holds). The name's element is then given the room the strip decides on, whatever
    /// its text is at the moment, so the text can grow back when the room does.
    /// </summary>
    public double? NaturalName { get; set; }

    /// <summary>Sets the parts: the lead, the name, the tags that stay, and the captions that go first.</summary>
    public void Fill(FrameworkElement lead, FrameworkElement name, IEnumerable<FrameworkElement> tags, IEnumerable<FrameworkElement> captions)
    {
        Children.Clear();
        Children.Add(lead);
        Children.Add(name);
        kept = 0;
        foreach (var tag in tags)
        {
            Children.Add(tag);
            kept++;
        }
        foreach (var caption in captions)
        {
            Children.Add(caption);
        }
    }

    protected override Size MeasureOverride(Size available)
    {
        var infinite = new Size(double.PositiveInfinity, double.PositiveInfinity);
        foreach (var child in Children)
        {
            child.Measure(infinite);
        }
        if (Children.Count < 2)
        {
            return new Size(0, 0);
        }
        var lead = Children[0].DesiredSize.Width;
        var name = NaturalName ?? Children[1].DesiredSize.Width;
        var tags = 0.0;
        var captions = 0.0;
        var height = 0.0;
        for (var index = 0; index < Children.Count; index++)
        {
            var size = Children[index].DesiredSize;
            height = Math.Max(height, size.Height);
            if (index >= 2 && index < 2 + kept)
            {
                tags += Gap + size.Width;
            }
            else if (index >= 2 && Captions)
            {
                captions += Gap + size.Width;
            }
        }
        var room = double.IsInfinity(available.Width) ? double.PositiveInfinity : available.Width;
        var everything = Captions && lead + Gap + name + tags + captions <= room;
        var shown = name;
        if (!everything)
        {
            var left = room - lead - Gap - tags;
            if (name > left)
            {
                shown = Math.Max(MinName, left);
            }
        }
        Children[1].Measure(new Size(shown, infinite.Height));
        nameWidth = NaturalName is null ? Children[1].DesiredSize.Width : Math.Min(shown, name);
        var width = lead + Gap + nameWidth + tags + (everything ? captions : 0);
        return new Size(Math.Min(width, room), height);
    }

    protected override Size ArrangeOverride(Size final)
    {
        if (Children.Count < 2)
        {
            return final;
        }
        // What is left out is arranged at no size, so it is neither drawn nor part of the layout dump.
        var left = Children[0].DesiredSize.Width + Gap + nameWidth;
        var tags = 0.0;
        for (var index = 2; index < 2 + kept && index < Children.Count; index++)
        {
            tags += Gap + Children[index].DesiredSize.Width;
        }
        var captions = 0.0;
        for (var index = 2 + kept; index < Children.Count; index++)
        {
            captions += Gap + Children[index].DesiredSize.Width;
        }
        var captionsFit = Captions && left + tags + captions <= final.Width + 0.5;
        var x = 0.0;
        for (var index = 0; index < Children.Count; index++)
        {
            var child = Children[index];
            var dropped = index >= 2 + kept && !captionsFit;
            child.Opacity = dropped ? 0 : 1;
            if (dropped)
            {
                child.Arrange(new Rect(0, 0, 0, 0));
                continue;
            }
            var size = child.DesiredSize;
            var wide = index == 1 ? nameWidth : size.Width;
            child.Arrange(new Rect(x, (final.Height - size.Height) / 2, wide, size.Height));
            x += wide + Gap;
        }
        return final;
    }
}

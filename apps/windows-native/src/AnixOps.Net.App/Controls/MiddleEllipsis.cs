using System.Runtime.CompilerServices;
using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// A text that is cut in the middle when it does not fit (AnixOps Design N12): hosts, addresses. WinUI's TextBlock
/// only cuts at the end, so this keeps the whole value, measures a copy of the text (a hidden TextBlock with the same
/// font) and puts the head, "…" and the tail into the block when its width changes. The whole value stays in the
/// tooltip and in the automation name, so assistive technology reads all of it. The room is measured on an element
/// that takes the width of its cell, not its content's (a cell the block sits in; never the block itself, whose
/// width is its text's and would shrink with every cut), or the text would never grow back; the cell decides the width, this only cuts.
/// </summary>
internal static class MiddleEllipsis
{
    private sealed class State
    {
        public string Full = "";
        public double Width = -1;
        public bool Busy;
        public TextBlock? Probe;
        public FrameworkElement? Room;
    }

    private static readonly ConditionalWeakTable<TextBlock, State> States = new();

    /// <summary>
    /// Shows <paramref name="full"/> in <paramref name="block"/>, cut in the middle to the width of <paramref name="room"/>
    /// (the block's own width when not given). Call it once for a block, again when its value changes.
    /// </summary>
    public static void Set(TextBlock block, string? full, FrameworkElement? room = null)
    {
        var fresh = !States.TryGetValue(block, out var state);
        state ??= States.GetOrCreateValue(block);
        state.Full = full ?? "";
        state.Width = -1;
        state.Room = room ?? block;
        block.TextWrapping = TextWrapping.NoWrap;
        // The cut is made here, but until the room is known (and for a value the room never reports) the block's own
        // ellipsis stands in for it: a text is never cut off without one.
        block.TextTrimming = TextTrimming.CharacterEllipsis;
        block.Text = state.Full;
        ToolTipService.SetToolTip(block, string.IsNullOrEmpty(full) ? null : full);
        AutomationProperties.SetName(block, state.Full);
        if (fresh)
        {
            state.Room.SizeChanged += (_, e) => Refit(block, state, e.NewSize.Width);
            // A room that was arranged before the first Set, or whose size did not change after it, is measured once it is shown.
            state.Room.Loaded += (_, _) => Refit(block, state, state.Room.ActualWidth);
        }
        else if (state.Room.ActualWidth > 0)
        {
            Refit(block, state, state.Room.ActualWidth);
        }
    }

    /// <summary>The width a text takes in the font of <paramref name="like"/>, on one line, without cutting it.</summary>
    public static double Width(TextBlock like, string text)
    {
        var probe = new TextBlock { TextWrapping = TextWrapping.NoWrap };
        Copy(like, probe);
        probe.Text = text;
        probe.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
        return probe.DesiredSize.Width;
    }

    private static void Copy(TextBlock from, TextBlock to)
    {
        to.FontFamily = from.FontFamily;
        to.FontSize = from.FontSize;
        to.FontWeight = from.FontWeight;
        to.FontStyle = from.FontStyle;
        to.FontStretch = from.FontStretch;
        to.CharacterSpacing = from.CharacterSpacing;
    }

    private static void Refit(TextBlock block, State state, double width)
    {
        // The text changes the block's size only through the cell; a width seen before is not measured again.
        if (state.Busy || width <= 0 || Math.Abs(width - state.Width) < 0.5)
        {
            return;
        }
        state.Busy = true;
        try
        {
            state.Width = width;
            var probe = state.Probe ??= new TextBlock { TextWrapping = TextWrapping.NoWrap };
            Copy(block, probe);
            bool Fits(string candidate)
            {
                probe.Text = candidate;
                probe.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
                // The room may be exactly as wide as the whole text (a cell the strip sizes to it): equal fits.
                return probe.DesiredSize.Width <= width + 0.01;
            }
            var shown = MiddleTruncation.Fit(state.Full, Fits);
            if (block.Text != shown)
            {
                block.Text = shown;
            }
        }
        finally
        {
            state.Busy = false;
        }
    }
}

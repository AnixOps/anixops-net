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
/// tooltip and in the automation name, so assistive technology reads all of it. The block must take the width of its
/// cell (not its content's), or it would never grow back; the cell decides the width, this only cuts.
/// </summary>
internal static class MiddleEllipsis
{
    private sealed class State
    {
        public string Full = "";
        public double Width = -1;
        public bool Busy;
        public TextBlock? Probe;
    }

    private static readonly ConditionalWeakTable<TextBlock, State> States = new();

    /// <summary>Shows <paramref name="full"/> in <paramref name="block"/>, cut in the middle to the block's width.</summary>
    public static void Set(TextBlock block, string? full)
    {
        var fresh = !States.TryGetValue(block, out var state);
        state ??= States.GetOrCreateValue(block);
        state.Full = full ?? "";
        state.Width = -1;
        block.TextWrapping = TextWrapping.NoWrap;
        block.TextTrimming = TextTrimming.None;
        block.Text = state.Full;
        ToolTipService.SetToolTip(block, string.IsNullOrEmpty(full) ? null : full);
        AutomationProperties.SetName(block, state.Full);
        if (fresh)
        {
            block.SizeChanged += (_, e) => Refit(block, state, e.NewSize.Width);
        }
        else if (block.ActualWidth > 0)
        {
            Refit(block, state, block.ActualWidth);
        }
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
            probe.FontFamily = block.FontFamily;
            probe.FontSize = block.FontSize;
            probe.FontWeight = block.FontWeight;
            probe.FontStyle = block.FontStyle;
            probe.FontStretch = block.FontStretch;
            probe.CharacterSpacing = block.CharacterSpacing;
            bool Fits(string candidate)
            {
                probe.Text = candidate;
                probe.Measure(new Windows.Foundation.Size(double.PositiveInfinity, double.PositiveInfinity));
                return probe.DesiredSize.Width <= width + 0.5;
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

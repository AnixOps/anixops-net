using System.Globalization;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Media;

namespace AnixOps.Net.App;

/// <summary>
/// The part of the dump that is not about nodes (see the class comment of <see cref="LayoutDump"/>): the controls that
/// stick out of what can be reached, and the controls with the panel that holds them. Read by ui_controls.py.
/// </summary>
internal sealed partial class LayoutDump
{
    /// <summary>The part of a WinUI 3 ContentDialog template that is the visible panel (ContentDialog_themeresources.xaml).</summary>
    private const string DialogPanel = "BackgroundElement";

    private readonly List<CutEntry> cuts = [];
    private readonly List<ControlEntry> controls = [];
    private readonly Dictionary<Panel, string> groups = [];

    /// <summary>
    /// The region where content must be seen sideways because nothing scrolls to it: the picture, or the visible panel of
    /// the dialog the popup holds. A dialog without the panel fails the dump, so the gate cannot pass without looking.
    /// </summary>
    private Box ReachOf(DependencyObject popupChild, Box picture)
    {
        var dialog = Find(popupChild, element => element is ContentDialog);
        if (dialog is null)
        {
            return picture;
        }
        var panel = Find(dialog, element => element.Name == DialogPanel) as FrameworkElement
            ?? throw new InvalidOperationException($"the ContentDialog has no template part '{DialogPanel}': its visible panel is not known");
        return Bounds(panel);
    }

    private static FrameworkElement? Find(DependencyObject current, Func<FrameworkElement, bool> match)
    {
        if (current is FrameworkElement element && match(element))
        {
            return element;
        }
        var count = VisualTreeHelper.GetChildrenCount(current);
        for (var index = 0; index < count; index++)
        {
            if (Find(VisualTreeHelper.GetChild(current, index), match) is { } found)
            {
                return found;
            }
        }
        return null;
    }

    /// <summary>Inside a scroll area that cannot scroll sideways the reach ends at its frame; one that can lifts the limit.</summary>
    private static Box NarrowReach(ScrollViewer viewer, Box frame, Box reach)
    {
        var sideways = viewer.HorizontalScrollMode != ScrollMode.Disabled && viewer.HorizontalScrollBarVisibility != ScrollBarVisibility.Disabled;
        return sideways
            ? new Box(double.NegativeInfinity, reach.Y0, double.PositiveInfinity, reach.Y1)
            : new Box(Math.Max(reach.X0, frame.X0), reach.Y0, Math.Min(reach.X1, frame.X1), reach.Y1);
    }

    private void Observe(FrameworkElement element, Box reach, bool covering)
    {
        var cutKind = CutKind(element);
        var controlKind = ControlKind(element);
        if (cutKind == "" && controlKind == "")
        {
            return;
        }
        var frame = Bounds(element);
        if (cutKind != "" && (frame.X0 < reach.X0 - Cut || frame.X1 > reach.X1 + Cut))
        {
            var label = LabelOf(element, cutKind == "button" ? "button" : "other");
            cuts.Add(new CutEntry(cutKind, NameOf(element), label, frame, reach));
        }
        if (controlKind != "" && (covering || !Covered(frame)))
        {
            controls.Add(new ControlEntry(controlKind, NameOf(element), LabelOf(element, controlKind == "push" ? "button" : "other"), frame, GroupOf(element)));
        }
    }

    /// <summary>What a control or a text is to the cut check, or "" when it is neither.</summary>
    private static string CutKind(FrameworkElement element) => element switch
    {
        RepeatButton => "",
        CheckBox => "checkbox",
        RadioButton => "radio",
        ToggleButton => "toggle",
        ButtonBase or SplitButton => "button",
        ToggleSwitch => "switch",
        ComboBox => "combo",
        PasswordBox => "password",
        AutoSuggestBox => "suggest",
        NumberBox => "number",
        TextBox => "field",
        Slider => "slider",
        TextBlock block when !string.IsNullOrWhiteSpace(block.Text) => "text",
        _ => "",
    };

    /// <summary>The controls whose heights one line compares: a bordered push button, a popup, a single-line field.</summary>
    private static string ControlKind(FrameworkElement element) => element switch
    {
        CheckBox or RadioButton or RepeatButton => "",
        ComboBox => "popup",
        TextBox { AcceptsReturn: false } or PasswordBox or AutoSuggestBox or NumberBox => "field",
        ButtonBase button when HasBorder(button) => "push",
        SplitButton split when HasBorder(split) => "push",
        _ => "",
    };

    private static bool HasBorder(Control control)
    {
        var border = control.BorderThickness;
        return border.Left > 0 || border.Top > 0 || border.Right > 0 || border.Bottom > 0;
    }

    /// <summary>The id of the nearest ancestor panel: siblings that sit on one line share it.</summary>
    private string GroupOf(DependencyObject element)
    {
        var parent = VisualTreeHelper.GetParent(element);
        while (parent is not null and not Panel)
        {
            parent = VisualTreeHelper.GetParent(parent);
        }
        if (parent is not Panel panel)
        {
            return "g-root";
        }
        if (!groups.TryGetValue(panel, out var id))
        {
            id = "g" + groups.Count.ToString(CultureInfo.InvariantCulture);
            groups[panel] = id;
        }
        return id;
    }

    private void WriteControls(Utf8JsonWriter json)
    {
        json.WriteStartArray("cut");
        foreach (var cut in cuts)
        {
            json.WriteStartObject();
            json.WriteString("kind", cut.Kind);
            json.WriteString("name", cut.Name);
            json.WriteString("label", cut.Label);
            WriteFrame(json, "frame", cut.Frame);
            json.WriteStartArray("reach");
            json.WriteNumberValue(cut.Reach.X0);
            json.WriteNumberValue(cut.Reach.X1);
            json.WriteEndArray();
            json.WriteEndObject();
        }
        json.WriteEndArray();
        json.WriteStartArray("controls");
        foreach (var control in controls)
        {
            json.WriteStartObject();
            json.WriteString("kind", control.Kind);
            json.WriteString("name", control.Name);
            json.WriteString("label", control.Label);
            WriteFrame(json, "frame", control.Frame);
            json.WriteString("group", control.Group);
            json.WriteEndObject();
        }
        json.WriteEndArray();
    }

    private static void WriteFrame(Utf8JsonWriter json, string name, Box frame)
    {
        json.WriteStartArray(name);
        json.WriteNumberValue(frame.X0);
        json.WriteNumberValue(frame.Y0);
        json.WriteNumberValue(frame.Width);
        json.WriteNumberValue(frame.Height);
        json.WriteEndArray();
    }

    private readonly record struct CutEntry(string Kind, string Name, string Label, Box Frame, Box Reach);

    private readonly record struct ControlEntry(string Kind, string Name, string Label, Box Frame, string Group);
}

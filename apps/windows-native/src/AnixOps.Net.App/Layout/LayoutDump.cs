using System.Globalization;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using Windows.Foundation;

namespace AnixOps.Net.App;

/// <summary>
/// The geometry of one screenshot, for <c>.github/scripts/ui_geometry.py</c> (docs/ui-ux.md, second layer): the XAML
/// visual tree of the window as <c>&lt;shot&gt;.layout.json</c> beside the picture. The UI tests ask for it right after
/// they took the picture (<see cref="LayoutHook"/>), so the two are of the same moment. Every frame is in the
/// picture's pixels with the origin at its top left.
///
/// A node is on the dump when it has a role to the checker (the schema is documented in ui_geometry.py):
/// - by <see cref="UiGeometry.RoleProperty"/>, which the XAML and the code that makes the elements set;
/// - else by its type: a ToggleSwitch is a switch, a CheckBox a checkbox, a RadioButton a radio, any other button a
///   button, a font icon an icon, a TextBlock with text a text, with the font size, the baselines and the number of
///   lines of its layout;
/// - the item lists of a control marked <see cref="UiGeometry.ChromeProperty"/> (the sidebar) are chrome sections.
///
/// A node the picture or a scroll area cuts is left out, as only what is whole on the picture can be measured; the
/// page content is kept with its visible part, as only its left and right edges are measured.
///
/// What the nodes leave out is not lost: <c>.github/scripts/ui_controls.py</c> reads two more arrays (written by
/// <c>LayoutDump.Controls.cs</c>). <c>cut</c> lists the controls and texts that stick out of what can be reached
/// (G13): the picture, the visible panel of a ContentDialog, and the frame of every scroll area that does not scroll
/// sideways, so a control a dialog clips is on the dump even though it is not whole and has no node. <c>controls</c>
/// lists the push buttons, popups and single-line fields with the panel that holds them, for the heights of
/// controls on one line (G14).
/// </summary>
internal sealed partial class LayoutDump
{
    /// <summary>Set by the UI tests (to 1) when they start the app: the window then answers a request for a dump.</summary>
    public const string Variable = "ANIXOPS_NET_LAYOUT_DUMP";

    private const double Cut = 1.5;

    private static readonly HashSet<string> Roles =
    [
        "page-content", "section", "row", "text", "icon", "switch", "checkbox", "radio", "button", "badge", "separator", "chart", "table", "other",
    ];

    private readonly string language;
    private readonly double scale;
    private readonly double offsetX;
    private readonly double offsetY;
    private readonly List<Node> nodes = [];

    // The sheets that lie over the page (UiGeometry.Occludes): what is under one of them is not whole on the picture, an
    // opaque sheet hides it and its own colours are not the colours the checker expects at the edge of a card under
    // it. The nodes that touch a sheet are left out, the sheet's own are kept; the sheet is not a section of the page.
    private readonly List<Box> occluders = [];

    private LayoutDump(string language, double scale, double offsetX, double offsetY)
    {
        this.language = language;
        this.scale = scale;
        this.offsetX = offsetX;
        this.offsetY = offsetY;
    }

    public static bool Enabled => Environment.GetEnvironmentVariable(Variable) == "1";

    /// <summary>
    /// Writes the layout of <paramref name="window"/> for the picture the request describes:
    /// <c>left|top|width|height|form|picture path</c> (the picture's rectangle on the screen in pixels, whether it is a
    /// form that a dialog sends, where the PNG is).
    /// </summary>
    public static void Write(Window window, string language, string request, int clientLeft, int clientTop)
    {
        var parts = request.Split('|', 6);
        if (parts.Length != 6)
        {
            throw new FormatException($"layout request '{request}' is not left|top|width|height|form|path");
        }
        var left = int.Parse(parts[0], CultureInfo.InvariantCulture);
        var top = int.Parse(parts[1], CultureInfo.InvariantCulture);
        var width = int.Parse(parts[2], CultureInfo.InvariantCulture);
        var height = int.Parse(parts[3], CultureInfo.InvariantCulture);
        var form = parts[4] == "1";
        var picture = parts[5];
        if (window.Content is not FrameworkElement root || root.XamlRoot is null)
        {
            throw new InvalidOperationException("the window has no content on the screen");
        }
        // Text is measured (the baselines, the extent of the lines) from a finished layout: a layout pass that is still
        // pending, as after a dialog opened, is done before the tree is read.
        root.UpdateLayout();
        var scale = root.XamlRoot.RasterizationScale;
        var dump = new LayoutDump(language, scale, clientLeft - left, clientTop - top);
        var clip = new Box(0, 0, width, height);
        var reach = clip;
        var popups = VisualTreeHelper.GetOpenPopupsForXamlRoot(root.XamlRoot);
        if (form)
        {
            // A dialog is on the picture: it is what is measured, the page under its smoke is another picture's.
            if (popups.Count == 0)
            {
                throw new InvalidOperationException("the picture is declared a form, but no dialog is open");
            }
        }
        else
        {
            dump.FindOccluders(root);
            dump.Walk(root, null, clip, reach, false, false);
        }
        foreach (var popup in popups)
        {
            if (popup.Child is { } child)
            {
                dump.Walk(child, null, clip, dump.ReachOf(child, clip), false, false);
            }
        }
        var theme = root.ActualTheme == ElementTheme.Dark ? "dark" : "light";
        var name = Path.GetFileNameWithoutExtension(picture);
        dump.Save(Path.ChangeExtension(picture, null) + ".layout.json", name, theme, width, height, form);
    }

    private void FindOccluders(DependencyObject current)
    {
        if (current is UIElement { Visibility: Visibility.Visible } && current is FrameworkElement { ActualWidth: > 0, ActualHeight: > 0 } element)
        {
            if (UiGeometry.GetOccludes(element))
            {
                occluders.Add(Bounds(element));
                return;
            }
        }
        else if (current is UIElement)
        {
            return;
        }
        var count = VisualTreeHelper.GetChildrenCount(current);
        for (var index = 0; index < count; index++)
        {
            FindOccluders(VisualTreeHelper.GetChild(current, index));
        }
    }

    private bool Covered(Box frame) =>
        occluders.Any(o => frame.X0 < o.X1 && frame.X1 > o.X0 && frame.Y0 < o.Y1 && frame.Y1 > o.Y0);

    private void Walk(DependencyObject current, string? parent, Box clip, Box reach, bool chrome, bool inBadge, bool covering = false)
    {
        if (current is UIElement shown && (shown.Visibility != Visibility.Visible || shown.Opacity < 0.01))
        {
            return;
        }
        var element = current as FrameworkElement;
        if (element is not null && (element.ActualWidth <= 0 || element.ActualHeight <= 0))
        {
            return;
        }
        if (element is not null)
        {
            Observe(element, reach, covering);
        }
        if (element is not null && UiGeometry.GetChrome(element))
        {
            chrome = true;
        }
        if (current is Frame)
        {
            // The navigation view holds the sidebar and, in its content, the page: chrome ends where the page starts.
            chrome = false;
        }

        var role = element is null ? "" : RoleOf(element, chrome, inBadge);
        var here = parent;
        var frame = default(Box);
        if (element is not null && (role != "" || element is ScrollViewer))
        {
            frame = Bounds(Surface(element));
        }
        if (element is not null && role != "")
        {
            var whole = frame.X0 >= clip.X0 - Cut && frame.Y0 >= clip.Y0 - Cut && frame.X1 <= clip.X1 + Cut && frame.Y1 <= clip.Y1 + Cut;
            var covered = !covering && role != "page-content" && Covered(frame);
            if ((whole && !covered) || role == "page-content")
            {
                var kept = role == "page-content" ? frame.Intersect(clip) : frame;
                if (kept.Width > 0 && kept.Height > 0)
                {
                    var node = new Node
                    {
                        Id = "n" + nodes.Count.ToString(CultureInfo.InvariantCulture),
                        Parent = parent,
                        Role = role,
                        Name = NameOf(element),
                        Label = LabelOf(element, role),
                        Frame = kept,
                        Chrome = role == "section" && chrome,
                    };
                    if (role == "text" && element is TextBlock block)
                    {
                        Measure(block, node);
                    }
                    nodes.Add(node);
                    here = node.Id;
                }
            }
        }

        if (element is ScrollViewer viewer)
        {
            clip = clip.Intersect(frame);
            reach = NarrowReach(viewer, frame, reach);
        }
        if (Leaf(current, role))
        {
            return;
        }
        var children = VisualTreeHelper.GetChildrenCount(current);
        for (var index = 0; index < children; index++)
        {
            Walk(VisualTreeHelper.GetChild(current, index), here, clip, reach, chrome, inBadge || role == "badge", covering || (current is DependencyObject sheet && UiGeometry.GetOccludes(sheet)));
        }
    }

    /// <summary>What the element is to the checker, or "" when it is only a container.</summary>
    private string RoleOf(FrameworkElement element, bool chrome, bool inBadge)
    {
        var tagged = UiGeometry.GetRole(element);
        if (tagged != "")
        {
            if (!Roles.Contains(tagged))
            {
                throw new InvalidOperationException($"{NameOf(element)}: '{tagged}' is not a role of ui_geometry.py");
            }
            return tagged;
        }
        if (chrome && element is ItemsRepeater && element.Name is "MenuItemsHost" or "FooterMenuItemsHost")
        {
            return "section";
        }
        if (chrome && element is NavigationViewItemPresenter)
        {
            // The row of the sidebar is what is drawn (the pill of the selected item), not the item's box around it.
            return "row";
        }
        return element switch
        {
            ToggleSwitch => "switch",
            CheckBox => "checkbox",
            RadioButton => "radio",
            ButtonBase or SplitButton => "button",
            IconElement => "icon",
            TextBlock block when !inBadge && !string.IsNullOrWhiteSpace(block.Text) => "text",
            _ => "",
        };
    }

    /// <summary>Whether what is inside the element is part of it and not a node of its own.</summary>
    private static bool Leaf(DependencyObject current, string role) =>
        role is "switch" or "checkbox" or "radio" or "text" or "icon"
        || current is TextBox or PasswordBox or ComboBox or AutoSuggestBox or NumberBox or Slider;

    /// <summary>
    /// What of the element is drawn. A sidebar item's presenter is as high as the item (40), and what it draws, the
    /// pill of the selected item, is the root of its template inside the margin the template leaves (36).
    /// </summary>
    private static FrameworkElement Surface(FrameworkElement element) =>
        element is NavigationViewItemPresenter && VisualTreeHelper.GetChildrenCount(element) > 0
            && VisualTreeHelper.GetChild(element, 0) is FrameworkElement { ActualHeight: > 0, ActualWidth: > 0 } root
            ? root
            : element;

    private Box Bounds(FrameworkElement element)
    {
        var bounds = element.TransformToVisual(null!).TransformBounds(new Rect(0, 0, element.ActualWidth, element.ActualHeight));
        return new Box(
            bounds.X * scale + offsetX,
            bounds.Y * scale + offsetY,
            (bounds.X + bounds.Width) * scale + offsetX,
            (bounds.Y + bounds.Height) * scale + offsetY);
    }

    /// <summary>The font size, the baselines, the number of lines and the extent of the lines of a text.</summary>
    private void Measure(TextBlock block, Node node)
    {
        node.FontPx = block.FontSize * scale;
        var family = block.FontFamily?.Source ?? "";
        node.Monospace = family.Contains("Mono", StringComparison.OrdinalIgnoreCase)
            || family.Contains("Consolas", StringComparison.OrdinalIgnoreCase);

        // Where the first baseline is, from the platform's own layout: the same text with the room under its
        // baseline trimmed away is as high as the top of the box and the baseline are apart. The probe is laid out
        // at 16 times the size, as a layout rounds its heights up to whole pixels, and then divided: the baseline
        // is where the glyphs are drawn, the nearest pixel to the font's own ascent, not the rounded-up box.
        const double Magnify = 16;
        var probe = new TextBlock
        {
            Text = block.Text,
            FontFamily = block.FontFamily,
            FontSize = block.FontSize * Magnify,
            FontWeight = block.FontWeight,
            FontStyle = block.FontStyle,
            FontStretch = block.FontStretch,
            CharacterSpacing = block.CharacterSpacing,
            LineHeight = block.LineHeight * Magnify,
            LineStackingStrategy = block.LineStackingStrategy,
            TextWrapping = TextWrapping.NoWrap,
            MaxLines = 1,
            TextLineBounds = block.TextLineBounds switch
            {
                TextLineBounds.Full => TextLineBounds.TrimToBaseline,
                TextLineBounds.TrimToCapHeight => TextLineBounds.Tight,
                var other => other,
            },
        };
        probe.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        var first = block.Padding.Top + probe.DesiredSize.Height / Magnify;

        var start = block.ContentStart.GetCharacterRect(LogicalDirection.Forward);
        var end = block.ContentEnd.GetCharacterRect(LogicalDirection.Backward);
        var lines = start.Height > 0 ? Math.Max(1, (int)Math.Round((end.Y - start.Y) / start.Height) + 1) : 1;
        var step = lines > 1 ? (end.Y - start.Y) / (lines - 1) : 0;
        node.Lines = lines;
        node.FirstBaselinePx = Math.Round(node.Frame.Y0 + first * scale);
        node.BaselinePx = Math.Round(node.Frame.Y0 + (first + step * (lines - 1)) * scale);

        // The lines' own extent: a right-aligned or centred text sits inside a wider box.
        if (lines == 1 && !block.IsTextTrimmed)
        {
            var left = node.Frame.X0;
            var right = node.Frame.X1;
            var low = left + Math.Max(0, start.X) * scale;
            var high = left + Math.Min(block.ActualWidth, end.X + end.Width) * scale;
            if (high > low)
            {
                node.Frame = new Box(low, node.Frame.Y0, Math.Min(high, right), node.Frame.Y1);
            }
        }
    }

    private static string NameOf(FrameworkElement element)
    {
        if (element is not NavigationViewItemPresenter && element.Name is { Length: > 0 } name)
        {
            return name;
        }
        var id = AutomationProperties.GetAutomationId(element) ?? "";
        for (var parent = VisualTreeHelper.GetParent(element); id == "" && element is NavigationViewItemPresenter && parent is not null;
            parent = VisualTreeHelper.GetParent(parent))
        {
            if (parent is NavigationViewItem item)
            {
                id = AutomationProperties.GetAutomationId(item) ?? "";
                break;
            }
        }
        return id;
    }

    private static string LabelOf(FrameworkElement element, string role)
    {
        if (element is TextBlock block)
        {
            return block.Text;
        }
        var named = element is NavigationViewItemPresenter ? "" : AutomationProperties.GetName(element);
        if (!string.IsNullOrEmpty(named))
        {
            return named;
        }
        if (element is NavigationViewItemPresenter)
        {
            return FirstText(element, 0);
        }
        if (element is ContentControl { Content: string text })
        {
            return text;
        }
        return role is "row" or "section" or "button" or "badge" ? FirstText(element, 0) : "";
    }

    private static string FirstText(DependencyObject current, int depth)
    {
        if (depth > 12)
        {
            return "";
        }
        var children = VisualTreeHelper.GetChildrenCount(current);
        for (var index = 0; index < children; index++)
        {
            var child = VisualTreeHelper.GetChild(current, index);
            if (child is TextBlock { Text.Length: > 0 } block)
            {
                return block.Text;
            }
            var found = FirstText(child, depth + 1);
            if (found != "")
            {
                return found;
            }
        }
        return "";
    }

    private void Save(string file, string page, string theme, int width, int height, bool form)
    {
        using var stream = new MemoryStream();
        using (var json = new Utf8JsonWriter(stream))
        {
            json.WriteStartObject();
            json.WriteNumber("schema", 1);
            json.WriteString("platform", "windows");
            json.WriteString("page", page);
            json.WriteString("theme", theme);
            json.WriteString("language", language);
            json.WriteNumber("scale", scale);
            json.WriteStartArray("size");
            json.WriteNumberValue(width);
            json.WriteNumberValue(height);
            json.WriteEndArray();
            json.WriteBoolean("form", form);
            json.WriteStartArray("nodes");
            foreach (var node in nodes)
            {
                node.Write(json);
            }
            json.WriteEndArray();
            WriteControls(json);
            json.WriteEndObject();
        }
        File.WriteAllBytes(file, stream.ToArray());
    }

    private readonly record struct Box(double X0, double Y0, double X1, double Y1)
    {
        public double Width => X1 - X0;

        public double Height => Y1 - Y0;

        public Box Intersect(Box other) =>
            new(Math.Max(X0, other.X0), Math.Max(Y0, other.Y0), Math.Min(X1, other.X1), Math.Min(Y1, other.Y1));
    }

    private sealed class Node
    {
        public string Id { get; init; } = "";

        public string? Parent { get; init; }

        public string Role { get; init; } = "";

        public string Name { get; init; } = "";

        public string Label { get; init; } = "";

        public Box Frame { get; set; }

        public bool Chrome { get; init; }

        public double? FontPx { get; set; }

        public double? BaselinePx { get; set; }

        public double? FirstBaselinePx { get; set; }

        public int Lines { get; set; } = 1;

        public bool Monospace { get; set; }

        public void Write(Utf8JsonWriter json)
        {
            json.WriteStartObject();
            json.WriteString("id", Id);
            if (Parent is null)
            {
                json.WriteNull("parent");
            }
            else
            {
                json.WriteString("parent", Parent);
            }
            json.WriteString("role", Role);
            json.WriteString("name", Name);
            json.WriteString("label", Label);
            json.WriteStartArray("frame");
            json.WriteNumberValue(Frame.X0);
            json.WriteNumberValue(Frame.Y0);
            json.WriteNumberValue(Frame.Width);
            json.WriteNumberValue(Frame.Height);
            json.WriteEndArray();
            if (Chrome)
            {
                json.WriteBoolean("chrome", true);
            }
            if (Role == "text")
            {
                if (FontPx is { } font)
                {
                    json.WriteNumber("fontPx", font);
                }
                if (BaselinePx is { } baseline)
                {
                    json.WriteNumber("baselinePx", baseline);
                }
                if (FirstBaselinePx is { } firstBaseline)
                {
                    json.WriteNumber("firstBaselinePx", firstBaseline);
                }
                json.WriteBoolean("monospace", Monospace);
                json.WriteNumber("lines", Lines);
            }
            json.WriteEndObject();
        }
    }
}

using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// 添加自定义路径 and 编辑路径 (docs/mesh-ui.md, 路径): the kind of target, the target, the waypoints in order (up to six) and the path
/// they make, this device first. A path to a subnet says who advertises it. What is valid is <see cref="MeshPathEditing"/>;
/// what is sent is the page's.
/// </summary>
internal sealed class MeshPathDialog : ContentDialog, IDirtyDialog
{
    private string initial = "";

    public bool IsDirty => Key() != initial;

    private readonly Strings strings;
    private readonly IReadOnlyList<MeshPathMember> members;
    private readonly IReadOnlyList<MeshSubnetRow> subnets;

    private bool isMember;
    private string target;
    private readonly List<string> via;
    private bool filling;
    private bool bidirectional;
    private readonly bool canBidirectional;
    private readonly Func<string, Task<bool>>? behindBridge;
    private bool bridge;
    private int asked;

    private readonly RadioButtons kind = new() { MaxColumns = 2 };
    private readonly ComboBox targetBox = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly TextBlock advertiser;
    private readonly StackPanel waypoints = new() { Spacing = 8 };
    private readonly Button addWaypoint = new();
    private readonly TextBlock preview;
    private readonly ToggleSwitch both = new() { OnContent = string.Empty, OffContent = string.Empty, MinWidth = 0 };
    private readonly TextBlock bothNote;

    /// <param name="members">The members other than this device.</param>
    /// <param name="subnets">The subnets that can be a target (the ones that are not refused).</param>
    /// <param name="editing">The path that is changed, or null for a new one.</param>
    /// <param name="save">Sends the draft; answers the reason it was refused, or null.</param>
    /// <param name="canBidirectional">The engine takes 「双向」; without it a path that has it keeps it and says so.</param>
    /// <param name="behindBridge">Whether a subnet holds an external network behind a bridge (the shared layer's answer).</param>
    public MeshPathDialog(
        Strings strings,
        IReadOnlyList<MeshPathMember> members,
        IReadOnlyList<MeshSubnetRow> subnets,
        MeshPathSlot? editing,
        Func<MeshPathDraft, Task<string?>> save,
        bool canBidirectional = false,
        Func<string, Task<bool>>? behindBridge = null)
    {
        this.canBidirectional = canBidirectional;
        this.behindBridge = behindBridge;
        bidirectional = editing?.Draft.Bidirectional ?? false;
        this.strings = strings;
        this.members = members;
        this.subnets = subnets;
        isMember = editing?.Draft.IsMember ?? true;
        target = editing?.Draft.Target ?? "";
        via = editing is null ? new List<string>() : editing.Draft.Via.ToList();
        MeshDialogs.Prepare(this, strings, strings[editing is null ? "mesh.path.add" : "mesh.path.edit"], "Mesh.PathEditor.Dialog");
        PrimaryButtonText = strings["action.save"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;

        var column = MeshDialogs.Column(460);
        var bar = MeshDialogs.ErrorBar("Mesh.PathEditor.Error");

        // The kind of target, and the target.
        var targetPart = new StackPanel { Spacing = 8 };
        targetPart.Children.Add(MeshDialogs.Heading(strings["mesh.path.target_kind"]));
        foreach (var name in new[] { "mesh.view.members", "mesh.view.subnets" })
        {
            var item = new RadioButton { Content = strings[name] };
            AutomationProperties.SetAutomationId(item, "Mesh.PathEditor.Kind." + (name.EndsWith("members", StringComparison.Ordinal) ? "member" : "subnet"));
            kind.Items.Add(item);
        }
        AutomationProperties.SetAutomationId(kind, "Mesh.PathEditor.Kind");
        AutomationProperties.SetName(kind, strings["mesh.path.target_kind"]);
        kind.SelectedIndex = isMember ? 0 : 1;
        kind.SelectionChanged += OnKindChosen;
        targetPart.Children.Add(kind);
        targetBox.Header = strings["mesh.column.target"];
        AutomationProperties.SetAutomationId(targetBox, "Mesh.PathEditor.Target");
        AutomationProperties.SetName(targetBox, strings["mesh.column.target"]);
        targetBox.SelectionChanged += OnTargetChosen;
        targetPart.Children.Add(targetBox);
        advertiser = MeshDialogs.Note("", "Mesh.PathEditor.Advertiser");
        targetPart.Children.Add(advertiser);
        column.Children.Add(targetPart);

        // The waypoints.
        var waypointPart = new StackPanel { Spacing = 8 };
        waypointPart.Children.Add(MeshDialogs.Heading(strings["mesh.path.waypoints"]));
        waypointPart.Children.Add(waypoints);
        addWaypoint.Content = strings["mesh.path.waypoint_add"];
        AutomationProperties.SetAutomationId(addWaypoint, "Mesh.PathEditor.AddWaypoint");
        addWaypoint.Click += OnAddWaypoint;
        waypointPart.Children.Add(addWaypoint);
        column.Children.Add(waypointPart);

        // 双向: the replies come back the same way. Offered while the engine takes it, or kept on a path that has it.
        if (canBidirectional || bidirectional)
        {
            var bothPart = new StackPanel { Spacing = 8 };
            var line = new Grid { ColumnSpacing = 16 };
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            line.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            line.Children.Add(new TextBlock { Text = strings["mesh.path.bidirectional"], VerticalAlignment = VerticalAlignment.Center });
            both.IsOn = bidirectional;
            both.IsEnabled = canBidirectional;
            AutomationProperties.SetAutomationId(both, "Mesh.PathEditor.Bidirectional");
            AutomationProperties.SetName(both, strings["mesh.path.bidirectional"]);
            both.Toggled += OnBothToggled;
            Grid.SetColumn(both, 1);
            line.Children.Add(both);
            bothPart.Children.Add(line);
            bothNote = MeshDialogs.Note("", "Mesh.PathEditor.Bidirectional.Note");
            bothPart.Children.Add(bothNote);
            column.Children.Add(bothPart);
        }
        else
        {
            bothNote = MeshDialogs.Note("");
        }

        // The path they make.
        var previewPart = new StackPanel { Spacing = 8 };
        previewPart.Children.Add(MeshDialogs.Heading(strings["mesh.path.preview"]));
        preview = new TextBlock { Style = (Style)Application.Current.Resources["OpticalBodyTextStyle"], TextWrapping = TextWrapping.Wrap };
        AutomationProperties.SetAutomationId(preview, "Mesh.PathEditor.Preview");
        previewPart.Children.Add(preview);
        column.Children.Add(previewPart);
        column.Children.Add(bar);
        Content = column;

        FillTargets();
        Rebuild();
        ShowNotes();
        _ = AskBridgeAsync();
        initial = Key();

        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => MeshPathEditing.Problem(Draft()) is { } problem ? ProblemText(problem) : null,
            () => save(Draft()));
    }

    private string Key() => (isMember ? "m" : "s") + "|" + target + "|" + string.Join(",", via) + "|" + bidirectional;

    private MeshPathDraft Draft() => new(isMember, target, via.ToList(), bidirectional);

    private void OnBothToggled(object sender, RoutedEventArgs e)
    {
        bidirectional = both.IsOn;
        ShowNotes();
    }

    // What to know before turning 「双向」 on, or why the path cannot be changed.
    private void ShowNotes()
    {
        bothNote.Text = canBidirectional ? MeshBidirectional.Explanation(strings, bridge) : strings["mesh.path.bidirectional_locked"];
    }

    // Whether the subnet being edited holds an external network behind a bridge: asked of the shared layer, and the answer of the latest ask counts.
    private async Task AskBridgeAsync()
    {
        var place = ++asked;
        var found = !isMember && target.Length > 0 && behindBridge is not null && await behindBridge(target);
        if (place == asked && found != bridge)
        {
            bridge = found;
            ShowNotes();
        }
        else if (place == asked)
        {
            bridge = found;
        }
    }

    private string ProblemText(string problem) =>
        problem == "mesh.path.problem_waypoints" ? strings.Format(problem, MeshPathEditing.MaxWaypoints) : strings[problem];

    // The choices of the target box: the members, or the subnets that have a route.
    private void FillTargets()
    {
        filling = true;
        targetBox.Items.Clear();
        var at = -1;
        if (isMember)
        {
            for (var index = 0; index < members.Count; index++)
            {
                targetBox.Items.Add(members[index].Name);
                if (members[index].Id == target)
                {
                    at = index;
                }
            }
        }
        else
        {
            for (var index = 0; index < subnets.Count; index++)
            {
                targetBox.Items.Add(subnets[index].Display);
                if (subnets[index].Cidr == target)
                {
                    at = index;
                }
            }
        }
        targetBox.SelectedIndex = at;
        filling = false;
        ShowAdvertiser();
    }

    // A path to a subnet says who advertises it.
    private void ShowAdvertiser()
    {
        var who = isMember ? null : subnets.FirstOrDefault(row => row.Cidr == target)?.Advertiser;
        advertiser.Text = who is null ? "" : strings.Format("mesh.path.advertiser", who);
        advertiser.Visibility = who is null ? Visibility.Collapsed : Visibility.Visible;
    }

    private void OnKindChosen(object sender, SelectionChangedEventArgs e)
    {
        var member = kind.SelectedIndex != 1;
        if (filling || member == isMember)
        {
            return;
        }
        isMember = member;
        target = "";
        FillTargets();
        Rebuild();
        _ = AskBridgeAsync();
    }

    private void OnTargetChosen(object sender, SelectionChangedEventArgs e)
    {
        var at = targetBox.SelectedIndex;
        if (filling || at < 0)
        {
            return;
        }
        target = isMember ? members[at].Id : subnets[at].Cidr;
        // The target is not a waypoint of its own path.
        via.RemoveAll(id => id == target);
        ShowAdvertiser();
        Rebuild();
        _ = AskBridgeAsync();
    }

    private void OnAddWaypoint(object sender, RoutedEventArgs e)
    {
        var free = members.FirstOrDefault(member => member.Id != target && !via.Contains(member.Id));
        if (free is null || via.Count >= MeshPathEditing.MaxWaypoints)
        {
            return;
        }
        via.Add(free.Id);
        Rebuild();
    }

    // The rows of the waypoints (a member each, with its place in the order), and the line of the path.
    private void Rebuild()
    {
        waypoints.Children.Clear();
        var choices = members.Where(member => member.Id != target).ToList();
        for (var index = 0; index < via.Count; index++)
        {
            var at = index;
            var row = new Grid { ColumnSpacing = 8 };
            row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (var button = 0; button < 3; button++)
            {
                row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            }
            var box = new ComboBox { HorizontalAlignment = HorizontalAlignment.Stretch };
            foreach (var choice in choices)
            {
                box.Items.Add(choice.Name);
            }
            box.SelectedIndex = choices.FindIndex(choice => choice.Id == via[at]);
            box.SelectionChanged += (_, _) =>
            {
                if (box.SelectedIndex >= 0 && box.SelectedIndex < choices.Count && via[at] != choices[box.SelectedIndex].Id)
                {
                    via[at] = choices[box.SelectedIndex].Id;
                    UpdatePreview();
                }
            };
            AutomationProperties.SetAutomationId(box, "Mesh.PathEditor.Waypoint." + at);
            AutomationProperties.SetName(box, strings["mesh.path.waypoints"] + " " + (at + 1));
            row.Children.Add(box);
            row.Children.Add(Tool(1, "", strings["mesh.path.up"], "Mesh.PathEditor.Up." + at, at > 0, () => Move(at, -1)));
            row.Children.Add(Tool(2, "", strings["mesh.path.down"], "Mesh.PathEditor.Down." + at, at < via.Count - 1, () => Move(at, 1)));
            row.Children.Add(Tool(3, "", strings["mesh.path.waypoint_remove"], "Mesh.PathEditor.Remove." + at, true, () =>
            {
                via.RemoveAt(at);
                Rebuild();
            }));
            waypoints.Children.Add(row);
        }
        addWaypoint.IsEnabled = via.Count < MeshPathEditing.MaxWaypoints && members.Any(member => member.Id != target && !via.Contains(member.Id));
        UpdatePreview();
    }

    private void Move(int at, int by)
    {
        (via[at], via[at + by]) = (via[at + by], via[at]);
        Rebuild();
    }

    private static Button Tool(int column, string glyph, string name, string id, bool enabled, Action press)
    {
        var button = new Button
        {
            Width = 36,
            Height = 32,
            Padding = new Thickness(0),
            VerticalAlignment = VerticalAlignment.Center,
            Background = (Brush)Application.Current.Resources["SubtleFillColorTransparentBrush"],
            BorderThickness = new Thickness(0),
            IsEnabled = enabled,
            Content = new FontIcon { FontSize = (double)Application.Current.Resources["BrandTypeBodySize"], Glyph = glyph },
        };
        AutomationProperties.SetAutomationId(button, id);
        AutomationProperties.SetName(button, name);
        ToolTipService.SetToolTip(button, name);
        button.Click += (_, _) => press();
        Grid.SetColumn(button, column);
        return button;
    }

    private void UpdatePreview() => preview.Text = MeshPathEditing.Preview(strings, Draft(), members);
}

using AnixOps.Net.Presentation;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Pages;

/// <summary>
/// 添加授权 (docs/mesh-ui.md, 本机, 作为双向途经点): the member (only one whose key was verified) and the one address or subnet it may
/// reach through this device. What is sent is the page's; whether the grant is valid is the core's, which says why not.
/// </summary>
internal sealed class MeshGrantDialog : ContentDialog, IDirtyDialog
{
    private readonly ComboBox member = new() { HorizontalAlignment = HorizontalAlignment.Stretch };
    private readonly TextBox target = new();

    public bool IsDirty => target.Text.Trim().Length > 0;

    /// <param name="members">The members that can be granted.</param>
    /// <param name="save">Sends the setting with the grant added; answers the reason it was refused, or null.</param>
    public MeshGrantDialog(Strings strings, IReadOnlyList<MeshVerifiedMember> members, Func<MeshGrant, Task<string?>> save)
    {
        MeshDialogs.Prepare(this, strings, strings["mesh.waypoint.grant_add"], "Mesh.Grant.Dialog");
        PrimaryButtonText = strings["mesh.waypoint.grant_add"];
        CloseButtonText = strings["action.cancel"];
        DefaultButton = ContentDialogButton.Primary;
        IsPrimaryButtonEnabled = members.Count > 0;

        var column = MeshDialogs.Column(460);
        var bar = MeshDialogs.ErrorBar("Mesh.Grant.Error");
        member.Header = strings["mesh.waypoint.member"];
        foreach (var item in members)
        {
            member.Items.Add(item.Name);
        }
        member.SelectedIndex = members.Count > 0 ? 0 : -1;
        AutomationProperties.SetAutomationId(member, "Mesh.Grant.Member");
        AutomationProperties.SetName(member, strings["mesh.waypoint.member"]);
        column.Children.Add(member);
        target.Header = strings["mesh.waypoint.target"];
        AutomationProperties.SetAutomationId(target, "Mesh.Grant.Target");
        AutomationProperties.SetName(target, strings["mesh.waypoint.target"]);
        column.Children.Add(target);
        column.Children.Add(MeshDialogs.Note(strings["mesh.waypoint.target_hint"], "Mesh.Grant.Hint"));
        if (members.Count == 0)
        {
            column.Children.Add(MeshDialogs.Note(strings["mesh.waypoint.no_verified"], "Mesh.Grant.NoVerified"));
        }
        column.Children.Add(bar);
        Content = column;

        MeshGrant? Chosen() => MeshBidirectional.NewGrant(member.SelectedIndex >= 0 && member.SelectedIndex < members.Count ? members[member.SelectedIndex] : null, target.Text);
        MeshDialogs.OnPrimary(
            this,
            bar,
            strings,
            () => Chosen() is null ? MeshText.Failure(strings, "invalid_argument") : null,
            () => save(Chosen()!));
    }
}

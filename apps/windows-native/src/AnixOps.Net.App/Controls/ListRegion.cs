using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Automation.Peers;
using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// A list of rows that is one place on the keyboard's way and one list to assistive technology: it takes focus (Tab, with the
/// system's focus rectangle), is named, and is a <c>List</c> in UI Automation, so that a screen reader says what the list is
/// before it reads the rows in it, which keep their own controls and stops.
/// </summary>
public sealed partial class ListRegion : ContentControl
{
    public ListRegion(string name, string automationId, UIElement rows)
    {
        IsTabStop = true;
        UseSystemFocusVisuals = true;
        HorizontalContentAlignment = HorizontalAlignment.Stretch;
        VerticalContentAlignment = VerticalAlignment.Stretch;
        Padding = new Thickness(0);
        Content = rows;
        AutomationProperties.SetName(this, name);
        AutomationProperties.SetAutomationId(this, automationId);
    }

    protected override AutomationPeer OnCreateAutomationPeer() => new ListRegionPeer(this);

    private sealed class ListRegionPeer : FrameworkElementAutomationPeer
    {
        public ListRegionPeer(ListRegion owner)
            : base(owner)
        {
        }

        protected override AutomationControlType GetAutomationControlTypeCore() => AutomationControlType.List;

        protected override string GetClassNameCore() => nameof(ListRegion);

        protected override bool IsKeyboardFocusableCore() => true;
    }
}

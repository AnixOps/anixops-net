using Microsoft.UI.Xaml;

namespace AnixOps.Net.App;

/// <summary>
/// What a part of the window is to the screenshot geometry check (docs/ui-ux.md, "截图几何检查"), written in the
/// XAML or in the code that makes the element, the way the Android UI names its parts with test tags. The roles are
/// the ones of .github/scripts/ui_geometry.py:
/// <list type="bullet">
/// <item><c>page-content</c>: the column a page puts its content in, inside the side margin.</item>
/// <item><c>section</c>: a rounded card that holds rows (the card itself, not its heading).</item>
/// <item><c>row</c>: one line of a card or of a list, as high as the line is (the padding belongs to the row).</item>
/// <item><c>separator</c>: a line between rows.</item>
/// <item><c>badge</c>: a small mark with a word in it; <c>icon</c>: a status dot or any other picture that is not a
/// FontIcon (those are icons by their type).</item>
/// </list>
/// Text, buttons, switches, check boxes, radio buttons and font icons need no tag: they are what their type says.
/// Nothing is guessed from the picture.
/// </summary>
public static class UiGeometry
{
    public static readonly DependencyProperty RoleProperty = DependencyProperty.RegisterAttached(
        "Role", typeof(string), typeof(UiGeometry), new PropertyMetadata(string.Empty));

    /// <summary>The element's lists of items are window chrome (the navigation sidebar), not page content.</summary>
    public static readonly DependencyProperty ChromeProperty = DependencyProperty.RegisterAttached(
        "Chrome", typeof(bool), typeof(UiGeometry), new PropertyMetadata(false));

    /// <summary>
    /// The element is a sheet that lies over the page (the details pane when the window is too narrow to put it beside
    /// the lists). What is under it is not on the picture whole, so the layout dump leaves it out.
    /// </summary>
    public static readonly DependencyProperty OccludesProperty = DependencyProperty.RegisterAttached(
        "Occludes", typeof(bool), typeof(UiGeometry), new PropertyMetadata(false));

    public static bool GetOccludes(DependencyObject element) => (bool)element.GetValue(OccludesProperty);

    public static void SetOccludes(DependencyObject element, bool value) => element.SetValue(OccludesProperty, value);

    public static string GetRole(DependencyObject element) => (string)element.GetValue(RoleProperty);

    public static void SetRole(DependencyObject element, string value) => element.SetValue(RoleProperty, value);

    public static bool GetChrome(DependencyObject element) => (bool)element.GetValue(ChromeProperty);

    public static void SetChrome(DependencyObject element, bool value) => element.SetValue(ChromeProperty, value);
}

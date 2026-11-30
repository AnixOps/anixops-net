using Microsoft.UI.Xaml.Controls;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// The language every text is laid out in. WinUI takes the font a character falls back to (for the ideographs that
/// Segoe UI has not) from the element's Language, which is the system's unless it is set: a Simplified Chinese text
/// then falls back to the face of another locale and shows 組 for 组. The window sets it once on its root element
/// (the interface language does not change while the app runs), and the pages and controls below inherit it. What is not
/// under the root does not: the ContentDialogs (they set it on themselves) and the items of a MenuFlyout (set here).
/// </summary>
internal static class UiLanguage
{
    /// <summary>The BCP 47 tag of an interface language of <c>Strings</c> ("zh" is Simplified Chinese: zh-Hans).</summary>
    public static string Tag(string language) => language == "zh" ? "zh-Hans" : language;

    /// <summary>Sets the language on the items of a menu, and of the menus under them.</summary>
    public static void Apply(MenuFlyout menu, string language) => Items(menu.Items, Tag(language));

    private static void Items(IList<MenuFlyoutItemBase> items, string tag)
    {
        foreach (var item in items)
        {
            if (item.Language != tag)
            {
                item.Language = tag;
            }
            if (item is MenuFlyoutSubItem sub)
            {
                Items(sub.Items, tag);
            }
        }
    }
}

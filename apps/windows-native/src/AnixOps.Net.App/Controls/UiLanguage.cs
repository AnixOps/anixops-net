using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace AnixOps.Net.App.Controls;

/// <summary>
/// The language every text of a page is laid out in. WinUI takes the font a character falls back to (for the ideographs
/// that Segoe UI has not) from the element's Language, which is the system's unless it is set: a Simplified Chinese
/// text then falls back to the face of another locale and shows 組 for 组. The interface language is set on the page,
/// on every element made since (a visual tree does not hand it on to what is made in code until it is in it, and a
/// flyout's items are not in the page's tree at all).
/// </summary>
internal static class UiLanguage
{
    /// <summary>The BCP 47 tag of an interface language of <c>Strings</c> ("zh" is Simplified Chinese: zh-Hans).</summary>
    public static string Tag(string language) => language == "zh" ? "zh-Hans" : language;

    /// <summary>Sets the language on <paramref name="root"/> and everything under it.</summary>
    public static void Apply(FrameworkElement root, string language)
    {
        var tag = Tag(language);
        Walk(root, tag);
    }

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

    private static void Walk(DependencyObject node, string tag)
    {
        if (node is FrameworkElement element && element.Language != tag)
        {
            element.Language = tag;
        }
        var count = VisualTreeHelper.GetChildrenCount(node);
        for (var index = 0; index < count; index++)
        {
            Walk(VisualTreeHelper.GetChild(node, index), tag);
        }
    }
}

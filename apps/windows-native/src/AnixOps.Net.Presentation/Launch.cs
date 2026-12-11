namespace AnixOps.Net.Presentation;

/// <summary>Which colours the window uses.</summary>
public enum Appearance
{
    /// <summary>Follow Windows.</summary>
    System,
    Light,
    Dark,
}

/// <summary>
/// How the app was started. The options exist so that tests and screenshots can fix what otherwise follows
/// the system: <c>--language zh|zh-Hant|en</c>, <c>--theme light|dark</c>, <c>--page &lt;id&gt;</c>,
/// <c>--demo-rows &lt;count&gt;</c>, <c>--measure &lt;file&gt;</c>, <c>--pipe &lt;name&gt;</c>, <c>--demo-mesh</c> (no value) and
/// <c>--mesh-variant pending|rejected|paths|joining|offline|edit|edit-no-listen</c> and
/// <c>--settings-tab general|network|appearance|notifications|privacy|advanced</c>, <c>--first-run show|skip</c>; an argument that is an
/// <c>anixops://</c> link is kept as a link.
/// </summary>
/// <param name="Language">The language asked for, or null to follow Windows.</param>
/// <param name="Appearance">The colours asked for.</param>
/// <param name="Page">The section to open on.</param>
/// <param name="DemoRows">How many made-up requests the request list shows instead of real ones.</param>
/// <param name="Measure">A file to write the request list's timings to; the app measures itself and exits.</param>
/// <param name="Pipe">The name of the core service's pipe (without <c>\\.\pipe\</c>), or null for the installed service's.</param>
/// <param name="DemoMesh">The mesh page shows the made-up network of <see cref="MeshDemo"/> instead of the core's own, and its
/// sidebar entry is always there. Nothing that changes state is sent.</param>
/// <param name="Settings">The settings window opens over the main window (<c>--page settings</c>, or <c>--settings-tab</c>): settings is a window and not a page.</param>
/// <param name="SettingsTab">The tab the settings window opens on (<c>--settings-tab</c>), or null for the first.</param>
/// <param name="MeshVariant">With <see cref="DemoMesh"/>: <c>pending</c> or <c>rejected</c> for the demo network whose region change
/// request is waiting or was refused, <c>paths</c> for the one with cross-region links and custom paths, <c>joining</c> for a network that is still being joined and has no members yet, <c>offline</c> for the core's placeholder while no engine runs; null for the plain one.</param>
/// <param name="DemoRules">The rules page shows made-up rules, hits and rule sets instead of the core's (<c>--demo-rules</c>, no value); nothing that changes state is sent.</param>
/// <param name="RulesTab">The tab of the rules page to open on (<c>--rules-tab mine|sets|data|dns</c>), or null.</param>
/// <param name="Links">The <c>anixops://</c> links the system handed the program (the registered protocol starts it with the link as its argument).</param>
/// <param name="FirstRun">Ask for the user agreement and the mode (<c>--first-run show</c>), or never (<c>--first-run skip</c>); null asks on a person's own start only (<see cref="AppPrefs.AsksOnStart"/>).</param>
public sealed record Launch(
    string? Language,
    Appearance Appearance,
    string Page,
    int DemoRows = 0,
    string? Measure = null,
    string? Pipe = null,
    bool DemoMesh = false,
    string? MeshVariant = null,
    bool DemoRules = false,
    string? RulesTab = null,
    bool Settings = false,
    string? SettingsTab = null,
    IReadOnlyList<string>? Links = null,
    bool? FirstRun = null)
{
    /// <summary>The links the program was started with; none is the empty list.</summary>
    public IReadOnlyList<string> LinkList => Links ?? [];

    /// <summary>The most demo requests that can be asked for.</summary>
    public const int MostDemoRows = 1_000_000;

    /// <summary>Reads the command line (without the program name). Unknown options and values are ignored:
    /// a shortcut written for a newer version must still open the app.</summary>
    public static Launch Parse(IEnumerable<string> arguments)
    {
        string? language = null;
        var appearance = Appearance.System;
        var page = Sections.Overview;
        var demoRows = 0;
        string? measure = null;
        string? pipe = null;
        var demoMesh = false;
        string? meshVariant = null;
        var demoRules = false;
        string? rulesTab = null;
        var settings = false;
        string? settingsTab = null;
        var links = new List<string>();
        bool? firstRun = null;
        using var rest = arguments.GetEnumerator();
        while (rest.MoveNext())
        {
            var name = rest.Current;
            // A link the system hands the program is not an option, whatever it holds (<c>import?url=a=b</c>).
            if (name.StartsWith("anixops:", StringComparison.OrdinalIgnoreCase))
            {
                links.Add(name);
                continue;
            }
            string? value = null;
            var equals = name.IndexOf('=');
            if (name.StartsWith("--", StringComparison.Ordinal) && equals > 0)
            {
                value = name[(equals + 1)..];
                name = name[..equals];
            }
            if (name == "--demo-mesh")
            {
                // A switch: it takes no value, so the next argument is not eaten.
                demoMesh = value is null || value == "true";
                continue;
            }
            if (name == "--demo-rules")
            {
                demoRules = value is null || value == "true";
                continue;
            }
            if (name is not ("--language" or "--theme" or "--page" or "--demo-rows" or "--measure" or "--pipe" or "--mesh-variant" or "--rules-tab" or "--settings-tab" or "--first-run"))
            {
                continue;
            }
            if (value is null)
            {
                if (!rest.MoveNext())
                {
                    break;
                }
                value = rest.Current;
            }
            switch (name)
            {
                case "--language" when Strings.Languages.Contains(value):
                    language = value;
                    break;
                case "--theme" when value == "light":
                    appearance = Appearance.Light;
                    break;
                case "--theme" when value == "dark":
                    appearance = Appearance.Dark;
                    break;
                case "--page" when value == Sections.Settings:
                    settings = true;
                    break;
                case "--settings-tab" when SettingsTabs.All.Contains(value):
                    settings = true;
                    settingsTab = value;
                    break;
                case "--page" when Sections.Find(value) is not null:
                    page = value;
                    break;
                case "--demo-rows" when int.TryParse(value, System.Globalization.NumberStyles.None, System.Globalization.CultureInfo.InvariantCulture, out var count)
                    && count <= MostDemoRows:
                    demoRows = count;
                    break;
                case "--measure" when value.Length > 0:
                    measure = value;
                    break;
                case "--pipe" when value.Length > 0 && !value.Contains('\\'):
                    pipe = value;
                    break;
                case "--mesh-variant" when MeshDemo.Variants.Contains(value):
                    meshVariant = value;
                    break;
                case "--rules-tab" when RuleCommands.TabFromId(value) is not null:
                    rulesTab = value;
                    break;
                case "--first-run" when value is "show" or "skip":
                    firstRun = value == "show";
                    break;
            }
        }
        return new Launch(language, appearance, page, demoRows, measure, pipe, demoMesh, meshVariant, demoRules, rulesTab, settings, settingsTab, links.Count > 0 ? links : null, firstRun);
    }
}

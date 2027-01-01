using System.Text;
using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class AppModeTests
{
    [Fact]
    public void TheProxyHasEveryPageAndDebuggingTheOnesThatMatter()
    {
        foreach (var section in Sections.All)
        {
            Assert.True(AppPrefs.Offers(AppMode.Proxy, section.Id, current: false), section.Id);
        }
        Assert.False(AppPrefs.Offers(AppMode.Debug, Sections.Overview, current: false));
        Assert.False(AppPrefs.Offers(AppMode.Debug, Sections.Activity, current: false));
        foreach (var id in new[] { Sections.Requests, Sections.Extensions, Sections.Proxies, Sections.Rules })
        {
            Assert.True(AppPrefs.Offers(AppMode.Debug, id, current: false), id);
        }
        // The page that is open keeps its entry.
        Assert.True(AppPrefs.Offers(AppMode.Debug, Sections.Overview, current: true));
        Assert.Equal(Sections.Overview, AppPrefs.Home(AppMode.Proxy));
        Assert.Equal(Sections.Requests, AppPrefs.Home(AppMode.Debug));
        Assert.NotNull(Sections.Find(AppPrefs.Home(AppMode.Debug)));
    }

    [Fact]
    public void TheChoiceIsReadAndWrittenAsItWas()
    {
        var prefs = new AppPrefs(AppMode.Debug, 1);
        Assert.Equal(prefs, AppPrefs.Parse(Encoding.UTF8.GetBytes(prefs.ToJson())));
        Assert.Equal(AppPrefs.Default, AppPrefs.Parse("not json"u8));
        Assert.Equal(AppPrefs.Default, AppPrefs.Parse("""{"mode":"elsewhere","terms":-1}"""u8));
        foreach (var language in Strings.Languages)
        {
            Assert.All(AppPrefs.Modes, mode => Assert.False(string.IsNullOrEmpty(Strings.For(language)[AppPrefs.Wording(mode)])));
        }
    }

    [Fact]
    public void ItIsKeptInAFileThatIsReadAgain()
    {
        var path = Path.Combine(Path.GetTempPath(), $"anixops-app-prefs-{Guid.NewGuid():N}", "app.json");
        try
        {
            Assert.Equal(AppPrefs.Default, AppPrefs.Load(path));
            new AppPrefs(AppMode.Proxy, AppPrefs.TermsVersion).Save(path);
            Assert.Equal(new AppPrefs(AppMode.Proxy, AppPrefs.TermsVersion), AppPrefs.Load(path));
        }
        finally
        {
            Directory.Delete(Path.GetDirectoryName(path)!, recursive: true);
        }
    }

    [Fact]
    public void TheExtensionsAreCalledRewriteInDebugMode()
    {
        var extensions = Sections.Find(Sections.Extensions)!;
        Assert.Equal("nav.extensions", AppPrefs.Title(AppMode.Proxy, extensions));
        Assert.Equal("nav.rewrite", AppPrefs.Title(AppMode.Debug, extensions));
        Assert.Equal("nav.rules", AppPrefs.Title(AppMode.Debug, Sections.Find(Sections.Rules)!));
    }

    [Fact]
    public void TheFirstStartAsksForBothAndAnEarlierUserOnlyForTheAgreement()
    {
        var fresh = AppPrefs.Default;
        Assert.True(fresh.NeedsTerms);
        Assert.True(fresh.NeedsMode);
        var earlier = fresh.SettleExisting(usedBefore: true);
        Assert.Equal(AppMode.Proxy, earlier.Mode);
        Assert.True(earlier.NeedsTerms);
        Assert.False(earlier.NeedsMode);
        Assert.False((earlier with { Terms = AppPrefs.TermsVersion }).NeedsTerms);
        // A chosen mode is not replaced.
        Assert.Equal(AppMode.Debug, new AppPrefs(AppMode.Debug, null).SettleExisting(usedBefore: true).Mode);
    }

    [Fact]
    public void ATestIsNotAsked()
    {
        Assert.True(AppPrefs.AsksOnStart(pipeGiven: false, forced: null));
        Assert.False(AppPrefs.AsksOnStart(pipeGiven: true, forced: null));
        Assert.True(AppPrefs.AsksOnStart(pipeGiven: true, forced: true));
        Assert.False(AppPrefs.AsksOnStart(pipeGiven: false, forced: false));
    }
}

public sealed class AppLinksTests
{
    private static JsonElement Json(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    private static readonly Dictionary<string, string> Parsed = new()
    {
        ["anixops://connect"] = """{ "action": "connect" }""",
        ["anixops://toggle"] = """{ "action": "toggle" }""",
        ["anixops://mode?set=global"] = """{ "action": "mode", "mode": "global" }""",
        ["anixops://select?node=Tokyo"] = """{ "action": "select", "node": "Tokyo" }""",
        ["anixops://select?node=Kyoto"] = """{ "action": "select", "node": "Kyoto" }""",
        ["anixops://select?policy=Auto&node=Osaka"] = """{ "action": "select_member", "policy": "Auto", "member": "Osaka" }""",
        ["anixops://import?url=x"] = """{ "action": "import", "url": "https://a.example/sub" }""",
        ["anixops://mode?set=fast"] = """{ "error": "unknown_mode", "detail": "fast" }""",
    };

    /// <summary>A core that answers from a list and remembers what it was asked.</summary>
    private static (Func<string, JsonElement, Task<JsonElement>> Ask, List<(string Command, string Args)> Asked) Core(string connection)
    {
        var asked = new List<(string, string)>();
        Task<JsonElement> Ask(string command, JsonElement args)
        {
            asked.Add((command, args.GetRawText()));
            return Task.FromResult(command switch
            {
                "view.parse_app_link" => Json(Parsed[args.GetProperty("link").GetString()!]),
                "runtime_snapshot" => Json($$"""{ "connection": "{{connection}}" }"""),
                "list_nodes" => Json("""[{ "id": "n1", "label": "Tokyo" }, { "id": "n2", "label": "Osaka" }]"""),
                "view.find_link_node" => args.GetProperty("name").GetString() == "Tokyo" ? Json("""{ "id": "n1", "label": "Tokyo" }""") : Json("null"),
                "list_native_groups" => Json("""[{ "tag": "Auto", "outbounds": ["Osaka"] }]"""),
                "view.find_link_member" => Json("""{ "tag": "Auto", "outbound": "Osaka" }"""),
                _ => Json("{}"),
            });
        }
        return (Ask, asked);
    }

    private static string[] Commands(List<(string Command, string Args)> asked) =>
        asked.Select(item => item.Command).Where(command => !command.StartsWith("view.", StringComparison.Ordinal)).ToArray();

    [Fact]
    public void LinksArePickedOutOfTheArgumentsAndTheCoreAnswer()
    {
        Assert.Equal(new[] { "anixops://connect", "ANIXOPS://toggle" }, AppLinks.Of(["--page", "rules", "anixops://connect", "ANIXOPS://toggle", "https://x"]));
        Assert.Equal(new[] { "anixops://connect" }, AppLinks.Read(Json("""["anixops://connect"]""")));
        Assert.Empty(AppLinks.Read(Json("null")));
    }

    [Fact]
    public async Task ConnectAndToggleDoWhatTheButtonDoes()
    {
        var (ask, asked) = Core("Not connected");
        Assert.Equal(new LinkOutcome(LinkOutcomeKind.Done), await AppLinks.ExecuteAsync(ask, "anixops://connect"));
        Assert.Equal(new[] { "connect" }, Commands(asked));

        (ask, asked) = Core("Not connected");
        await AppLinks.ExecuteAsync(ask, "anixops://toggle");
        Assert.Equal(new[] { "runtime_snapshot", "connect" }, Commands(asked));

        (ask, asked) = Core("Connected");
        await AppLinks.ExecuteAsync(ask, "anixops://toggle");
        Assert.Equal(new[] { "runtime_snapshot", "disconnect" }, Commands(asked));
    }

    [Fact]
    public async Task TheRoutingModeAndTheNodesAreSetByTheCommandsOfThePages()
    {
        var (ask, asked) = Core("Connected");
        Assert.Equal(LinkOutcomeKind.Done, (await AppLinks.ExecuteAsync(ask, "anixops://mode?set=global")).Kind);
        Assert.Equal(("set_routing_mode", """{"mode":"global"}"""), asked.Last());

        (ask, asked) = Core("Connected");
        Assert.Equal(LinkOutcomeKind.Done, (await AppLinks.ExecuteAsync(ask, "anixops://select?node=Tokyo")).Kind);
        Assert.Equal(("switch_node", """{"nodeId":"n1"}"""), asked.Last());

        (ask, asked) = Core("Connected");
        Assert.Equal(new LinkOutcome(LinkOutcomeKind.Missing, "Kyoto"), await AppLinks.ExecuteAsync(ask, "anixops://select?node=Kyoto"));
        Assert.DoesNotContain("switch_node", Commands(asked));

        (ask, asked) = Core("Connected");
        Assert.Equal(LinkOutcomeKind.Done, (await AppLinks.ExecuteAsync(ask, "anixops://select?policy=Auto&node=Osaka")).Kind);
        Assert.Equal(("select_native_group_outbound", """{"groupTag":"Auto","outboundTag":"Osaka"}"""), asked.Last());
    }

    [Fact]
    public async Task AnImportWaitsForTheUserAndABadLinkSaysWhy()
    {
        var (ask, asked) = Core("Connected");
        Assert.Equal(new LinkOutcome(LinkOutcomeKind.Import, "https://a.example/sub"), await AppLinks.ExecuteAsync(ask, "anixops://import?url=x"));
        Assert.Empty(Commands(asked));
        Assert.Equal(new LinkOutcome(LinkOutcomeKind.Invalid, "unknown_mode: fast"), await AppLinks.ExecuteAsync(ask, "anixops://mode?set=fast"));
    }
}

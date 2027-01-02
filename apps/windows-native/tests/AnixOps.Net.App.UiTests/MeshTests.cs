using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Threading;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The mesh page, pictured in demo mode: the CI core has the mesh closed, so the demo snapshot stands in for it.</summary>
public sealed class MeshTests
{
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMembersViewIsPictured(string language, string theme)
    {
        var strings = Strings.For(language);
        // The demo snapshot is made in the app, but the shared views that read it are the core's: the service is needed.
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.WaitForName("Page.Title", strings["nav.mesh"]);
        // The header appears once the demo answers have been read.
        app.Find("Mesh.Network");
        app.Find("Mesh.Views");
        app.Screenshot($"mesh-members-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheMembersLoadingStateIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "joining", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The network is being joined and has no members yet: skeleton rows (they show once the wait took 300 ms), not
        // an empty list and not a line of text.
        app.Find("Mesh.Loading");
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Empty");
        app.Screenshot($"mesh-members-loading-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("en", "light")]
    public void TheOfflinePlaceholderShowsANoticeAndNoSkeleton(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "offline", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // No engine runs: the page says so and the list is a line of text, never skeleton rows that read as progress.
        app.Find("Mesh.Notice.0");
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Loading");
        app.Find("Mesh.Empty");
        app.Screenshot($"mesh-offline-{theme}-{language}");
        // The settings wait for the engine and do not claim the engine refused them.
        app.Select("Mesh.More");
        app.Select("Mesh.More.Settings");
        app.Find("Mesh.Settings.Dialog");
        Assert.Equal(strings["mesh.settings.offline"], app.Find("Mesh.Settings.None").Current.Name);
        Assert.NotEqual(strings["mesh.failure.unsupported"], app.Find("Mesh.Settings.None").Current.Name);
    }

    [Fact]
    public void ThePressOfAColumnNameSortsAndThePressAgainReverses()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The list starts sorted by name, ascending; the name of the column says so.
        app.WaitForHelp("Mesh.Head.name", strings["mesh.sort.ascending"]);
        app.Select("Mesh.Head.name");
        app.WaitForHelp("Mesh.Head.name", strings["mesh.sort.descending"]);
        app.Select("Mesh.Head.latency");
        app.WaitForHelp("Mesh.Head.latency", strings["mesh.sort.ascending"]);
        app.WaitForHelp("Mesh.Head.name", "");
    }

    [Fact]
    public void ACopyButtonSaysCopiedInItsOwnPlaceAndThenGoesBack()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.CopyDomain");
        app.WaitForName("Mesh.CopyDomain", strings["node.copied"]);
        app.WaitForName("Mesh.CopyDomain", strings["mesh.domain.copy"]);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    [InlineData("en", "dark")]
    public void TheSubnetsViewIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Subnets");
        app.Find("Mesh.SubnetRow.192.168.20.0/24");
        // The host group unfolds into its virtual machines.
        app.Select("Mesh.SubnetToggle.10.127.3.0/24");
        app.Find("Mesh.Child.subnet.10.127.3.0/24.build-1");
        // The external range is a row of its own, named by its whole range.
        app.Find("Mesh.SubnetRow.100.101.2.3/32");
        app.Screenshot($"mesh-subnets-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    [InlineData("en", "dark")]
    public void ThePathsViewIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "paths", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Paths");
        app.Find("Mesh.Paths.Policy");
        app.Find("Mesh.Paths.Link.0");
        var rows = Enumerable.Range(1, 4).Select(id => app.Find($"Mesh.Paths.Custom.p-{id}")).ToArray();
        var viewport = app.Find("Mesh.ListScroll");
        if (viewport.TryGetCurrentPattern(ScrollPattern.Pattern, out var pattern) &&
            pattern is ScrollPattern scroll && scroll.Current.VerticallyScrollable)
        {
            scroll.SetScrollPercent(ScrollPattern.NoScroll, 100);
        }
        app.WaitUntil(() => rows.All(row => !row.Current.IsOffscreen &&
            viewport.Current.BoundingRectangle.Contains(row.Current.BoundingRectangle)), "all four custom paths in view");
        if (app.Screenshot($"mesh-paths-{theme}-{language}") is { } picture)
        {
            using var layout = JsonDocument.Parse(File.ReadAllBytes(Path.ChangeExtension(picture, ".layout.json")));
            AssertCustomPathRows(layout.RootElement.GetProperty("nodes"), Strings.For(language));
        }
    }

    // The bidirectional paths (demo variant `bidirectional`): one in effect and one that fell back, 双向不可用.
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheBidirectionalPathsArePictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "bidirectional", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Paths");
        var active = app.Find("Mesh.Paths.Custom.p-1");
        var fallback = app.Find("Mesh.Paths.Custom.p-2");
        Assert.Contains(strings["mesh.path.bidirectional_active"], active.Current.Name);
        Assert.Contains(strings["mesh.path.bidirectional_fallback"], fallback.Current.Name);
        Assert.Contains(strings["mesh.path.bidirectional"], fallback.Current.Name);
        // The paths sit below the policy and the links: scrolled to the end as a person would.
        var viewport = app.Find("Mesh.ListScroll");
        if (viewport.TryGetCurrentPattern(ScrollPattern.Pattern, out var pattern) &&
            pattern is ScrollPattern scroll && scroll.Current.VerticallyScrollable)
        {
            scroll.SetScrollPercent(ScrollPattern.NoScroll, 100);
        }
        app.WaitUntil(() => new[] { active, fallback }.All(row => !row.Current.IsOffscreen &&
            viewport.Current.BoundingRectangle.Contains(row.Current.BoundingRectangle)), "both bidirectional paths in view");
        app.Screenshot($"mesh-bidirectional-paths-{theme}-{language}");
    }

    // The setting 「作为双向途经点」 on the page of this device: the switch, the two grants and the button that adds one.
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheWaypointSettingWithItsGrantsIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "bidirectional", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        var waypoint = app.Find("Mesh.Own.Waypoint");
        var add = app.Find("Mesh.Own.Waypoint.GrantAdd");
        var rows = new[] { app.Find("Mesh.Own.Waypoint.Grant.0"), app.Find("Mesh.Own.Waypoint.Grant.1") };
        app.Find("Mesh.Own.Waypoint.GrantRemove.0");
        // The setting is below the roles: scrolled into view as a person would.
        if (rows[1].Current.IsOffscreen && rows[1].TryGetCurrentPattern(ScrollItemPattern.Pattern, out var scroll))
        {
            ((ScrollItemPattern)scroll).ScrollIntoView();
        }
        app.WaitUntil(() => !waypoint.Current.IsOffscreen && !add.Current.IsOffscreen && rows.All(row => !row.Current.IsOffscreen), "the waypoint setting and its grants in view");
        app.Screenshot($"mesh-bidirectional-own-{theme}-{language}");
    }

    // The grant list with no grant (F5): the sentence that says so, the button that adds one, and nothing to take back.
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    public void TheEmptyListOfGrantsIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "bidirectional-empty", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        var none = app.Find("Mesh.Own.Waypoint.None");
        var add = app.Find("Mesh.Own.Waypoint.GrantAdd");
        Assert.Equal(Strings.For(language)["mesh.waypoint.grant_none"], none.Current.Name);
        if (none.Current.IsOffscreen && none.TryGetCurrentPattern(ScrollItemPattern.Pattern, out var scroll))
        {
            ((ScrollItemPattern)scroll).ScrollIntoView();
        }
        app.WaitUntil(() => !none.Current.IsOffscreen && !add.Current.IsOffscreen, "the empty list of grants and its button in view");
        app.Screenshot($"mesh-bidirectional-empty-{theme}-{language}");
    }

    // The form that adds a grant: the member (one whose key was verified), the address or subnet, and one main action.
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheFormOfAddingAGrantIsPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "bidirectional", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        app.Select("Mesh.Own.Waypoint.GrantAdd");
        app.Find("Mesh.Grant.Dialog");
        app.Find("Mesh.Grant.Member");
        app.Find("Mesh.Grant.Target");
        app.Find("Mesh.Grant.Hint");
        Assert.True(app.Find("PrimaryButton").Current.IsEnabled);
        app.Screenshot($"mesh-grant-{theme}-{language}", form: true);
    }

    // 受管接入 in the states of the shared samples: not enrolled (the form), enrolled with the native protocol switch off,
    // pending, on, and failed.
    [Theory]
    [InlineData("join", "zh", "light")]
    [InlineData("join", "zh", "dark")]
    [InlineData("join", "en", "light")]
    [InlineData("off", "zh", "light")]
    [InlineData("off", "zh", "dark")]
    [InlineData("pending", "zh", "light")]
    [InlineData("pending", "zh", "dark")]
    [InlineData("active", "zh", "light")]
    [InlineData("active", "zh", "dark")]
    [InlineData("active", "en", "light")]
    [InlineData("failed", "zh", "light")]
    [InlineData("failed", "zh", "dark")]
    public void TheManagedAccessDialogIsPictured(string state, string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", $"managed-{state}",
            "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Managed");
        app.Find("Mesh.Managed.Dialog");
        var phase = state == "join" ? "idle" : "enrolled";
        app.WaitForName("Mesh.Managed.Status", strings[$"mesh.managed.phase.{phase}"]);
        app.Find(state == "join" ? "Mesh.Managed.Credential" : "Mesh.Managed.Native.eu");
        app.Screenshot($"mesh-managed-{state}-{theme}-{language}", form: true);
    }

    private static void AssertCustomPathRows(JsonElement nodes, Strings strings)
    {
        var advertiser = strings.Format("mesh.path.advertiser", "ams-gw");
        var noForward = strings.Format("mesh.path.no_forward", "fra-border");
        var hopLimit = strings["mesh.path.hop_limit"];
        (string Target, string State, string Detail)[] expected =
        [
            ("192.0.2.0/24", strings["mesh.path.pending"], $"{advertiser} · lon-host"),
            ("pve-home", strings["mesh.mark.first_hop_only"], $"fra-border → lon-host · {noForward}"),
            ("198.51.100.0/24", strings["mesh.mark.fallback"], $"{advertiser} · fra-border → lon-host · {hopLimit}"),
            ("203.0.113.0/24", strings["mesh.path.active"], $"{advertiser} · lon-host"),
        ];
        for (var index = 0; index < expected.Length; index++)
        {
            var name = $"Mesh.Paths.Custom.p-{index + 1}";
            var row = Assert.Single(nodes.EnumerateArray(), node => node.GetProperty("name").GetString() == name);
            var id = row.GetProperty("id").GetString();
            var text = nodes.EnumerateArray().Where(node => node.GetProperty("role").GetString() == "text" &&
                node.GetProperty("parent").GetString() == id).ToArray();
            var (targetLabel, stateLabel, detailLabel) = expected[index];
            var target = Assert.Single(text, node => node.GetProperty("label").GetString() == targetLabel);
            var state = Assert.Single(text, node => node.GetProperty("label").GetString() == stateLabel);
            var detail = Assert.Single(text, node => node.GetProperty("label").GetString() == detailLabel);
            Assert.Equal(1, detail.GetProperty("lines").GetInt32());
            Assert.True(detail.GetProperty("baselinePx").GetDouble() > Math.Max(
                target.GetProperty("baselinePx").GetDouble(), state.GetProperty("baselinePx").GetDouble()),
                $"{name} secondary text is below the target and state");
        }
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheDetailsOfAMemberArePictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // lon-host is a host: it advertises virtual machines.
        app.Select("Mesh.Select.m-3");
        app.WaitForName("Mesh.Detail.Title", "lon-host");
        app.Find("Mesh.Detail.Copy.domain");
        app.Find("Mesh.Detail.Copy.address");
        Assert.Equal(strings["mesh.detail.close"], app.Find("Mesh.Detail.Close").Current.Name);
        app.Screenshot($"mesh-detail-{theme}-{language}");
    }

    [Fact]
    public void TheDetailsOfASubnetAreOpenedAndClosed()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Subnets");
        app.Select("Mesh.SubnetSelect.10.127.3.0/24");
        app.WaitForName("Mesh.Detail.Title", "10.127.3.0/24");
        app.Select("Mesh.Detail.Close");
        app.WaitUntilGone("Mesh.Detail.Title");
    }

    [Fact]
    public void TheJoinSwitchIsEnabledInDemoModeAndSaysWhyItChangesNothing()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        var join = app.Find("Mesh.Join");
        // A switch that is on and greyed out reads as broken: it is enabled, and a press is answered on the page.
        Assert.True(join.Current.IsEnabled);
        Assert.Equal(ToggleState.On, ((TogglePattern)join.GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
        ((TogglePattern)join.GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        app.Find("Mesh.Refusal");
        // Nothing was sent: the switch is as the network is.
        Assert.Equal(ToggleState.On, ((TogglePattern)app.Find("Mesh.Join").GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
    }

    [Fact]
    public void TheJoinSwitchAnswersARealMouseClick()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The real mouse, no pattern: Toggled fires only if the switch's template has the parts WinUI takes pointer input from.
        app.ClickWithMouse("Mesh.Join");
        app.Find("Mesh.Refusal");
    }

    // The page of this device (本机): identity, region, roles, advertised subnets and how it runs.
    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheOwnViewIsPictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        app.Find("Mesh.Own.Identity.name");
        app.Find("Mesh.Own.Copy.address");
        app.Find("Mesh.Own.Region");
        // The demo's device has a suggestion: it can ask for the change.
        Assert.Equal(strings["mesh.region.request"], app.Find("Mesh.Own.Region.Request").Current.Name);
        app.Find("Mesh.Own.Relay");
        app.Find("Mesh.Own.HostMode");
        app.Find("Mesh.Own.Subnet.0.Withdraw");
        app.Find("Mesh.Own.Subnet.1.Advertise");
        app.Find("Mesh.Own.Running.listen");
        app.Screenshot($"mesh-own-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void ARefusedRegionRequestIsPicturedWithItsReason(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "rejected", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        app.WaitForName("Mesh.Own.Region.Status", strings["mesh.notice.region_rejected"]);
        app.WaitForName("Mesh.Own.Region.Reason", strings.Format("mesh.region.reason", strings["mesh.demo.reject_reason"]));
        // A refused request can only be made again.
        Assert.Equal(strings["mesh.region.request"], app.Find("Mesh.Own.Region.Request").Current.Name);
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Own.Region.Withdraw");
        app.Screenshot($"mesh-own-rejected-{theme}-{language}");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("en", "light")]
    public void APendingRegionRequestCanOnlyBeWithdrawn(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "pending", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        app.WaitForName("Mesh.Own.Region.Status", strings.Format("mesh.region.pending_request", MeshText.Region(strings, "ap")));
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Own.Region.Request");
        Assert.Equal(strings["mesh.region.withdraw"], app.Find("Mesh.Own.Region.Withdraw").Current.Name);
        app.Screenshot($"mesh-own-pending-{theme}-{language}");
    }

    [Fact]
    public void ARoleSwitchInDemoModeChangesNothingAndSaysWhy()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        var relay = app.Find("Mesh.Own.Relay");
        Assert.True(relay.Current.IsEnabled);
        Assert.Equal(ToggleState.On, ((TogglePattern)relay.GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
        ((TogglePattern)relay.GetCurrentPattern(TogglePattern.Pattern)).Toggle();
        app.Find("Mesh.Refusal");
        // Nothing was sent: the switch is as the device is.
        Assert.Equal(ToggleState.On, ((TogglePattern)app.Find("Mesh.Own.Relay").GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
    }

    [Fact]
    public void ARemovedPathIsGoneInDemoModeWithTheSameWord()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "paths", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Paths");
        app.Find("Mesh.Paths.Add");
        // One More button a row; the menu holds 编辑, a separator and 移除 (S3, O3).
        app.Select("Mesh.Paths.More.p-1");
        app.Find("Mesh.Paths.Edit.p-1");
        app.Select("Mesh.Paths.Remove.p-1");
        app.Find("Mesh.Refusal");
        app.Find("Mesh.Paths.Custom.p-1");
    }

    // Taking a grant back is done at once, not asked about (T0), and said with the way back; in demo mode nothing is sent, so the grant stays
    // and no way back is offered (the undo itself is MeshBidirectionalTests.AGrantTakenBackIsPutBackAtItsPlaceAndNeverTwice).
    [Fact]
    public void ATakenBackGrantStaysInDemoModeWithTheSameWordAndNoQuestion()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "bidirectional", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Own");
        app.Select("Mesh.Own.Waypoint.GrantRemove.0");
        app.Find("Mesh.Refusal");
        app.Find("Mesh.Own.Waypoint.Grant.0");
        Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId is "Mesh.Paths.Undo" or "PrimaryButton");
    }

    [Fact]
    public void TheMoreMenuPutsRemovingAfterAddingAndTheRemovalAsksForTheName()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        Assert.Equal(strings["mesh.menu"], app.Find("Mesh.More").Current.Name);
        app.Select("Mesh.More");
        app.Find("Mesh.More.Settings");
        app.Find("Mesh.More.Add");
        app.Find("Mesh.More.Remove");
        app.WaitUntilGone("Mesh.More.Edit");
        var ids = app.Elements().Select(element => element.Current.AutomationId).ToList();
        Assert.True(ids.IndexOf("Mesh.More.Settings") < ids.IndexOf("Mesh.More.Add") && ids.IndexOf("Mesh.More.Add") < ids.IndexOf("Mesh.More.Remove"));
        app.Select("Mesh.More.Remove");
        app.Find("Mesh.Remove.Dialog");
        // No name is typed: the confirming button is ready at once.
        Assert.True(app.Find("PrimaryButton").Current.IsEnabled);
        app.Select("PrimaryButton");
        // Demo mode sends nothing: the dialog stays and says so.
        app.Find("Mesh.Remove.Error");
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheNetworkSettingsAreOpenedFromTheMenuAndPictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Settings");
        app.Find("Mesh.Settings.Dialog");
        app.Find("Mesh.Settings.Dns");
        app.Find("Mesh.Settings.Suffix");
        app.Find("Mesh.Settings.Policy");
        Assert.Equal(strings["mesh.settings.dns_enabled"], app.Find("Mesh.Settings.Dns").Current.Name);
        app.Screenshot($"mesh-settings-{theme}-{language}", form: true);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheFormOfAddingANetworkIsPictured(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Add");
        app.Find("Mesh.Add.Dialog");
        app.Find("Mesh.Add.Name");
        app.Find("Mesh.Add.Secret");
        app.Find("Mesh.Add.Peers");
        app.Find("Mesh.Add.Address");
        app.Find("Mesh.Add.Security");
        // The service here is the real one, and its engine takes a blank address (the shared layer's autoAddress is true):
        // once the service has answered, the note says the address may be left blank, and the range field, which belongs to
        // the blank address, is there with its note. The switch for internal domain names is the platform's own, on at first.
        app.WaitForName("Mesh.Add.AddressHint", strings["mesh.add.address_hint"]);
        app.Find("Mesh.Add.Range");
        app.Find("Mesh.Add.RangeHint");
        var dns = app.Find("Mesh.Add.Dns");
        Assert.Equal(strings["mesh.add.dns"], dns.Current.Name);
        Assert.Equal(ToggleState.On, ((TogglePattern)dns.GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState);
        app.Screenshot($"mesh-add-{theme}-{language}", form: true);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void AnAddressThatIsStillBeingAcquiredSaysWhyAndOpensTheEditorForTheRange(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", language, "--theme", theme, "--page", Sections.Mesh,
            "--demo-mesh", "--mesh-variant", "acquiring", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        // The banner is the shared layer's (view.address_acquiring): the title and the reason, and the button 「网络设置」 for the range.
        string? action = null;
        app.WaitUntil(() => (action = app.Elements().Select(element => element.Current.AutomationId)
            .FirstOrDefault(id => id.StartsWith("Mesh.Notice.", StringComparison.Ordinal) && id.EndsWith(".Range", StringComparison.Ordinal))) is not null,
            "the banner of the address that is being acquired offered no button for the range");
        Assert.Equal(strings["mesh.action.network_settings"], app.Find(action!).Current.Name);
        app.Screenshot($"mesh-acquiring-{theme}-{language}");
        app.Select(action!);
        app.Find("Mesh.Edit.Dialog");
        // The real service says autoAddress is true: the address may be left blank and the range field is there.
        app.WaitForName("Mesh.Edit.AddressHint", strings["mesh.add.address_hint"]);
        app.Find("Mesh.Edit.Range");
    }

    [Fact]
    public void AddingANetworkReportsAnInvalidPeerBeforeTheOtherFieldsAreFilled()
    {
        var strings = Strings.For("en");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", "en", "--theme", "light", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Add");
        app.Find("Mesh.Add.Dialog");
        var join = app.Find("PrimaryButton");

        const string firstPeer = "udp://192.0.2.10:11010";
        const string invalidPeer = "udp://[2001:db8::1%invalid]:11010";
        var peerError = strings.Format("mesh.add.problem_peer", invalidPeer);
        app.SetText("Mesh.Add.Peers", firstPeer + "\r\n" + invalidPeer);
        app.WaitForName("Mesh.Add.Error", peerError);
        Assert.False(join.Current.IsEnabled);

        const string scopedPeer = "udp://[2001:db8::1%3]:11010";
        app.SetText("Mesh.Add.Peers", firstPeer + "\r\n" + scopedPeer);
        app.WaitUntil(() => app.Elements().All(element =>
            element.Current.AutomationId != "Mesh.Add.Error" || element.Current.Name != peerError),
            "the peer error stayed after the scope was corrected");
        Assert.False(join.Current.IsEnabled);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheNetworkEditorPrefillsTheProfileAndAllowsAnEmptySecret(string language, string theme)
    {
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", language, "--theme", theme, "--page", Sections.Mesh,
            "--demo-mesh", "--mesh-variant", "edit", "--pipe", service.PipeName);
        OpenNetworkEditor(app, strings);
        var name = (ValuePattern)app.Find("Mesh.Edit.Name").GetCurrentPattern(ValuePattern.Pattern);
        Assert.True(name.Current.IsReadOnly);
        Assert.Equal("office", name.Current.Value);
        var peers = (ValuePattern)app.Find("Mesh.Edit.Peers").GetCurrentPattern(ValuePattern.Pattern);
        Assert.Equal("udp://192.0.2.10:11010", peers.Current.Value);
        var address = (ValuePattern)app.Find("Mesh.Edit.Address").GetCurrentPattern(ValuePattern.Pattern);
        Assert.Equal("192.0.2.5/24", address.Current.Value);
        var listen = (ValuePattern)app.Find("Mesh.Edit.Listen").GetCurrentPattern(ValuePattern.Pattern);
        Assert.Equal("11010", listen.Current.Value);
        Assert.True(app.Find("Mesh.Edit.Secret").Current.IsPassword);
        AssertEncryptionSelected(app, strings, "ForwardSecrecy", "mesh.security.forward_secrecy");
        var save = app.Find("PrimaryButton");
        Assert.Equal(strings["action.save"], save.Current.Name);
        app.Screenshot($"mesh-edit-{theme}-{language}", form: true);
        Assert.False(save.Current.IsEnabled);

        if (language == "zh" && theme == "light")
        {
            CheckEditValidationAndRefusal(app, strings, save, listen, peers);
        }
    }

    private static void CheckEditValidationAndRefusal(AppSession app, Strings strings, AutomationElement save,
        ValuePattern listen, ValuePattern peers)
    {
        listen.SetValue("11011");
        app.WaitUntil(() => save.Current.IsEnabled, "changing only the listen port did not enable Save");
        listen.SetValue("11010");
        app.WaitUntil(() => !save.Current.IsEnabled, "restoring the original port did not disable Save");
        listen.SetValue("");
        Assert.Equal("", listen.Current.Value);
        Assert.False(save.Current.IsEnabled);
        listen.SetValue("65536");
        app.WaitForName("Mesh.Edit.Error", strings["mesh.add.problem_port"]);
        Assert.False(save.Current.IsEnabled);
        listen.SetValue("11011");

        const string invalidPeer = "udp://[2001:db8::1%invalid]:11010";
        peers.SetValue(invalidPeer);
        app.WaitForName("Mesh.Edit.Error", strings.Format("mesh.add.problem_peer", invalidPeer));
        app.WaitUntil(() => !save.Current.IsEnabled, "an invalid IPv6 scope did not disable Save");
        const string scopedPeer = "udp://[2001:db8::1%3]:11010";
        peers.SetValue(scopedPeer);
        app.WaitUntil(() => save.Current.IsEnabled, "a valid IPv6 scope did not enable Save");

        app.Select("PrimaryButton");
        app.WaitForName("Mesh.Edit.Error", strings["mesh.failure.demo_change"]);
        app.WaitUntil(() => app.Find("CloseButton").Current.IsEnabled, "Cancel stayed disabled after the edit was refused");
        Assert.Equal("11011", listen.Current.Value);
        Assert.Equal(scopedPeer, peers.Current.Value);
        Assert.True(save.Current.IsEnabled);
        app.Select("CloseButton");
        app.Find("Mesh.Discard.Dialog");
    }

    [Fact]
    public void TheNarrowEditorShowsTheStandardExplanationAndTheSaveRefusalWithoutAListenPort()
    {
        var strings = Strings.For("zh");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "zh", "--theme", "dark", "--page", Sections.Mesh,
            "--demo-mesh", "--mesh-variant", "edit-no-listen", "--pipe", service.PipeName);
        OpenNetworkEditor(app, strings);
        // The least size the window allows (WindowLimits): a 480 wide window is not reachable any more, the dialog is narrowest here.
        app.ResizeToLeast();
        app.WaitUntilGone("Mesh.Edit.Listen");
        AssertEncryptionSelected(app, strings, "Standard", "mesh.add.standard");
        app.WaitForName("Mesh.Edit.StandardNote", strings["mesh.add.standard_note"]);
        // The dialog scrolls the explanation into view itself; the test does not scroll for it.
        var note = app.Find("Mesh.Edit.StandardNote");
        try
        {
            app.WaitUntil(() => !note.Current.IsOffscreen, "the standard explanation is outside the viewport");
        }
        catch (TimeoutException)
        {
            // Where everything was, for the log and the artifact: the explanation, the dialog and the window.
            app.Screenshot("mesh-edit-narrow-unscrolled-dark-zh", form: true);
            throw new TimeoutException($"the standard explanation is outside the viewport: note {note.Current.BoundingRectangle}, "
                + $"dialog {app.Find("Mesh.Edit.Dialog").Current.BoundingRectangle}, range {app.Find("Mesh.Edit.Range").Current.BoundingRectangle}");
        }
        var save = app.Find("PrimaryButton");
        Assert.False(save.Current.IsEnabled);
        app.Screenshot("mesh-edit-narrow-dark-zh", form: true);

        const string changedAddress = "192.0.2.6/24";
        var address = (ValuePattern)app.Find("Mesh.Edit.Address").GetCurrentPattern(ValuePattern.Pattern);
        address.SetValue(changedAddress);
        app.WaitUntil(() => save.Current.IsEnabled, "changing the address did not enable Save");
        app.Select("PrimaryButton");
        app.WaitForName("Mesh.Edit.Error", strings["mesh.failure.edit_not_saved"]);
        app.WaitUntil(() => !app.Find("Mesh.Edit.Error").Current.IsOffscreen, "the save refusal is outside the viewport");
        app.WaitUntil(() => save.Current.IsEnabled, "Save did not become available for a retry");
        Assert.Equal(changedAddress, address.Current.Value);
        app.Screenshot("mesh-edit-refused-narrow-dark-zh", form: true);
    }

    [Fact]
    public void TypingAnInvalidListenPortAtTheLeastSizeKeepsTheScrolledFormInPlace()
    {
        var strings = Strings.For("zh");
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "zh", "--theme", "light", "--page", Sections.Mesh,
            "--demo-mesh", "--mesh-variant", "edit", "--pipe", service.PipeName);
        OpenNetworkEditor(app, strings);
        app.ResizeToLeast();
        var listen = app.Find("Mesh.Edit.Listen");
        // Setup, not the behaviour under test: scroll the lowest field into view, as a person does to reach it. The error bar
        // lies at the top of the form, so a scroll that follows the error would now move the form away from this field.
        if (listen.Current.IsOffscreen)
        {
            Assert.True(listen.TryGetCurrentPattern(ScrollItemPattern.Pattern, out var scroll), "the Listen field cannot be scrolled into view");
            ((ScrollItemPattern)scroll).ScrollIntoView();
        }
        app.WaitUntil(() => !listen.Current.IsOffscreen, "the Listen field is outside the viewport before typing");
        // The form really scrolled: the field at the top is out of the viewport, otherwise nothing below could be moved.
        var name = app.Find("Mesh.Edit.Name");
        app.WaitUntil(() => name.Current.IsOffscreen, "the form did not scroll: the Name field is still in the viewport");
        var value = (ValuePattern)listen.GetCurrentPattern(ValuePattern.Pattern);
        listen.SetFocus();
        // An invalid port: the validation message opens in the error bar at the top while the field has the focus.
        value.SetValue("99999x");
        app.WaitForName("Mesh.Edit.Error", strings["mesh.add.problem_port"]);
        // Give the dialog's deferred scroll time to run; neither the field being typed in nor the form's offset may change.
        System.Threading.Thread.Sleep(600);
        Assert.False(app.Find("Mesh.Edit.Listen").Current.IsOffscreen, "the validation message scrolled the Listen field out of the viewport");
        Assert.True(app.Find("Mesh.Edit.Name").Current.IsOffscreen, "the validation message scrolled the form back to the top");
    }

    private static void OpenNetworkEditor(AppSession app, Strings strings)
    {
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        Assert.Equal(strings["mesh.network.edit"], app.Find("Mesh.More.Edit").Current.Name);
        app.Select("Mesh.More.Edit");
        var dialog = app.Find("Mesh.Edit.Dialog");
        var title = strings.Format("mesh.edit.title", "office");
        app.WaitUntil(() => dialog.Current.Name == title || dialog.FindFirst(TreeScope.Descendants,
            new PropertyCondition(AutomationElement.NameProperty, title)) is not null, "the edit title did not name the network");
    }

    private static void AssertEncryptionSelected(AppSession app, Strings strings, string option, string label)
    {
        var radio = app.Find("Mesh.Edit.Security." + option);
        Assert.Equal(strings[label], radio.Current.Name);
        Assert.Equal(ControlType.RadioButton, radio.Current.ControlType);
        Assert.True(((SelectionItemPattern)radio.GetCurrentPattern(SelectionItemPattern.Pattern)).Current.IsSelected);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheEditorOfAPathIsOpenedFromTheRowMenuAndPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--mesh-variant", "paths", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.View.Paths");
        app.Select("Mesh.Paths.More.p-1");
        app.Select("Mesh.Paths.Edit.p-1");
        app.Find("Mesh.PathEditor.Dialog");
        app.Find("Mesh.PathEditor.Target");
        app.Find("Mesh.PathEditor.Preview");
        app.Screenshot($"mesh-path-edit-{theme}-{language}", form: true);
    }

    [Theory]
    [InlineData("zh", "light")]
    [InlineData("zh", "dark")]
    [InlineData("en", "light")]
    public void TheRemovalOfANetworkIsAskedAndPictured(string language, string theme)
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Remove");
        app.Find("Mesh.Remove.Dialog");
        Assert.True(app.Find("PrimaryButton").Current.IsEnabled);
        app.Screenshot($"mesh-remove-{theme}-{language}", form: true);
    }

    [Fact]
    public void CancellingAFormWithEditsAsksToDiscardThem()
    {
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start("--language", "en", "--page", Sections.Mesh, "--demo-mesh", "--pipe", service.PipeName);
        app.Find("Mesh.Network");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Add");
        app.Find("Mesh.Add.Dialog");
        // Nothing was changed: Cancel closes at once.
        app.Select("CloseButton");
        app.WaitUntilGone("Mesh.Add.Dialog");
        app.Select("Mesh.More");
        app.Select("Mesh.More.Add");
        app.SetText("Mesh.Add.Name", "lab");
        app.Select("CloseButton");
        app.Find("Mesh.Discard.Dialog");
        // Keep editing brings the form back as it was left.
        app.Select("CloseButton");
        app.Find("Mesh.Add.Dialog");
        app.Select("CloseButton");
        app.Find("Mesh.Discard.Dialog");
        app.Select("PrimaryButton");
        app.WaitUntilGone("Mesh.Add.Dialog");
    }

    private static void Wait(Func<bool> condition, string failure)
    {
        var until = DateTime.UtcNow + TimeSpan.FromSeconds(20);
        while (!condition())
        {
            Assert.True(DateTime.UtcNow < until, failure);
            Thread.Sleep(100);
        }
    }

    /// <summary>
    /// The user's field report: with the proxy off and one network joined, the join switch seemed not to turn off. Against the
    /// real service in mesh-only mode, turning it off must show Off at once (not snap back to On), say "Leaving" while the
    /// engine stops, and end with the network not joined, the switch Off and usable again, and the mesh adapter gone. It makes
    /// the Wintun adapter, so it runs only where it is asked for (a CI step of its own), like the mesh-alone service tests.
    /// </summary>
    [Fact]
    public async System.Threading.Tasks.Task TheJoinSwitchTurnsOffAndStaysOffWhileTheEngineStops()
    {
        if (Environment.GetEnvironmentVariable("ANIXOPS_NET_TUN_TESTS") != "1" || Environment.GetEnvironmentVariable("ANIXOPS_NET_INSTALLED") == "1" || !ServiceProcess.Available())
        {
            return;
        }
        const string Network = "ui-mesh-leave";
        const string AdapterName = "AnixOps Net";
        var strings = Strings.For(Strings.English);
        using var service = ServiceProcess.Start();
        await using var second = await SecondWindow.JoinAsync(service.PipeName);
        // No --page: the 组网 entry is in the sidebar only once the core says a mesh can run, so the page is opened from there below.
        using var app = AppSession.Start("--language", Strings.English, "--theme", "light", "--pipe", service.PipeName);
        bool Adapter() => System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces().Any(candidate => candidate.Name == AdapterName);
        ToggleState Switch() => ((TogglePattern)app.Find("Mesh.Join").GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState;
        void WaitUntil(Func<bool> done, Func<string> failure, int seconds)
        {
            var until = DateTime.UtcNow.AddSeconds(seconds);
            while (!done())
            {
                Assert.True(DateTime.UtcNow < until, failure());
                Thread.Sleep(100);
            }
        }

        try
        {
            // A legacy network: it needs no member list to be joined (the same as the service's own mesh-alone test).
            await second.AskAsync("save_mesh_network", """
                { "config": { "config_version": 1,
                  "network": { "name": "ui-mesh-leave", "secret": "ui-mesh-leave-secret", "kind": "legacy" },
                  "node": { "role": "access", "address": "10.144.145.5/24" },
                  "peers": [{ "server": "192.0.2.1", "port": 11010, "transport": "tcp" }] } }
                """);
            WaitUntil(() => Adapter(), () => "the engine for the mesh alone made no adapter", 60);
            // The entry shows once the core reports the joined network; open the page from the sidebar.
            app.Select(Sections.All.First(section => section.Id == Sections.Mesh).AutomationId);
            // The page asks again on its own timer: the joined network shows within a minute, or the failure says what the
            // page showed instead (the mesh automation ids and their names, and a picture).
            string Shown() => string.Join("; ", app.Elements()
                .Where(element => element.Current.AutomationId.StartsWith("Mesh.", StringComparison.Ordinal))
                .Select(element => $"{element.Current.AutomationId}='{element.Current.Name}'"));
            WaitUntil(
                () => app.Elements().Any(element => element.Current.AutomationId == "Mesh.Network"),
                () =>
                {
                    app.Screenshot("mesh-leave-no-network");
                    return $"the joined network is not on the page; it shows: {Shown()}";
                },
                60);
            WaitUntil(() => app.Find("Mesh.Join").Current.IsEnabled && Switch() == ToggleState.On, () => $"the switch is {Switch()} and not usable while joined", 60);

            ((TogglePattern)app.Find("Mesh.Join").GetCurrentPattern(TogglePattern.Pattern)).Toggle();
            // Right after the press, while the core is still stopping the engine: the wanted state, not the old one, and no
            // usable switch. (It may already be done on a quick machine; then the end state below still holds.)
            var seenBusy = false;
            var started = DateTime.UtcNow;
            while (DateTime.UtcNow - started < TimeSpan.FromSeconds(60))
            {
                var enabled = app.Find("Mesh.Join").Current.IsEnabled;
                var state = Switch();
                // Never On after the press: not while busy, and not once the core has answered.
                Assert.Equal(ToggleState.Off, state);
                if (!enabled)
                {
                    seenBusy = true;
                    // The line and the switch are drawn together, but read one after the other: the line counts only when the
                    // switch is still disabled after it was read (the press may end between the two reads).
                    var line = app.Find("Mesh.State").Current.Name;
                    if (line != strings["mesh.state.leaving"] && !app.Find("Mesh.Join").Current.IsEnabled)
                    {
                        app.Screenshot("mesh-leave-busy-line");
                        Assert.Fail($"{(DateTime.UtcNow - started).TotalMilliseconds:F0} ms after the press the switch is disabled but the line reads '{line}', not 'Leaving…'; adapter {(Adapter() ? "present" : "gone")}; the page shows: {Shown()}; switch enabled now: {app.Find("Mesh.Join").Current.IsEnabled}");
                    }
                }
                else if (seenBusy || !Adapter())
                {
                    break;
                }
                Thread.Sleep(50);
            }
            Assert.True(app.Find("Mesh.Join").Current.IsEnabled, "the switch stayed disabled for 60 s after the press");
            Assert.Equal(ToggleState.Off, Switch());
            Assert.DoesNotContain(app.Elements(), element => element.Current.AutomationId == "Mesh.Refusal");
            WaitUntil(() => !Adapter(), () => "the mesh adapter is still there after leaving the network", 60);
            // Still Off a moment later: the page did not turn back to the old answer.
            Thread.Sleep(2000);
            Assert.Equal(ToggleState.Off, Switch());
            Assert.True(app.Find("Mesh.Join").Current.IsEnabled);
        }
        finally
        {
            try
            {
                await second.AskAsync("set_mesh_joined", $$"""{ "network": "{{Network}}", "joined": false }""");
                await second.AskAsync("remove_mesh_network", $$"""{ "network": "{{Network}}" }""");
            }
            catch (Exception error)
            {
                Console.Error.WriteLine($"cleaning up the network failed: {error.Message}");
            }
        }
    }
}

using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The page of this device and the forms that change the network, without a window: what is worked out from the demo
/// snapshot (region and its request, roles, advertised subnets, how it runs), the commands that are made, and what the forms
/// accept, in Chinese, Traditional Chinese and English.
/// </summary>
public sealed class MeshOwnTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);
    private static readonly Strings Traditional = Strings.For(Strings.TraditionalChinese);
    private static readonly Strings[] Languages = [Chinese, Traditional, English];

    private static MeshRegion Region(MeshRegionChange? request = null, MeshRegionSuggestion? suggestion = null, bool canRequest = true, bool canWithdraw = false) =>
        new("eu", request, suggestion, [new MeshRegionTarget("ap", 80), new MeshRegionTarget("na", null)], canRequest, canWithdraw);

    // The answer of an engine that lists every mesh command it runs (capabilities.mesh_commands).
    private static MeshRegion Commands() =>
        new("eu", null, null, [], false, false, CanEditPaths: true, CanSetRelay: true, CanSetHostMode: true, CanAdvertise: true, CanSetPolicy: true);

    private static MeshOwnShown Own(Strings strings, string? variant = null, MeshRegion? region = null)
    {
        var status = MeshDemo.Status(strings, variant);
        // The shared layer's answer for the NAT type the demo snapshot gives.
        return MeshOwnShown.From(strings, MeshOwn.Read(status), region, null, MeshDirect.Read(Parse("""{"direct": null, "nat": "cone"}""")))!;
    }

    private static JsonElement Parse(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    [Fact]
    public void ThePageHasNothingToShowWithoutTheDevice()
    {
        Assert.Null(MeshOwn.Read(Parse("""{"network": {"id": "x"}}""")));
        Assert.Null(MeshOwnShown.From(English, null, null, null));
    }

    [Fact]
    public void TheIdentityIsNameDomainAndAddressInThatOrder()
    {
        foreach (var strings in Languages)
        {
            var own = Own(strings);
            Assert.Equal(new[] { "name", "domain", "address" }, own.Identity.Select(line => line.Key).ToArray());
            Assert.Equal(strings["mesh.name"], own.Identity[0].Label);
            Assert.Equal("par-pc", own.Identity[0].Value);
            // The domain and the address are in the address font and can be copied; the name is neither.
            Assert.False(own.Identity[0].Mono);
            Assert.Null(own.Identity[0].Copy);
            Assert.True(own.Identity[1].Mono);
            Assert.Equal(strings["mesh.domain.copy"], own.Identity[1].Copy);
            Assert.True(own.Identity[2].Mono);
            Assert.Equal("10.144.144.5/24", own.Identity[2].Value);
            Assert.Equal(strings["mesh.address.copy"], own.Identity[2].Copy);
        }
    }

    [Fact]
    public void TheDomainOfTheMemberListFillsInWhenTheSnapshotHasNone()
    {
        var own = new MeshOwn("a", null, "10.0.0.2/24", "eu", null, null, null, null, null, null, [], null, null);
        var shown = MeshOwnShown.From(English, own, null, "a.eu.mesh.internal")!;
        Assert.Equal("a.eu.mesh.internal", shown.Identity.Single(line => line.Key == "domain").Value);
        Assert.DoesNotContain(MeshOwnShown.From(English, own, null, null)!.Identity, line => line.Key == "domain");
    }

    [Fact]
    public void TheRegionRowSaysWhyTheDeviceIsThere()
    {
        foreach (var strings in Languages)
        {
            var region = Own(strings).Region!;
            Assert.Equal(MeshText.RegionLine(strings, "eu", "auto", "fra-border"), region.Current);
            Assert.Contains("fra-border", region.Current);
        }
    }

    [Fact]
    public void ASuggestionIsOfferedAndPreselected()
    {
        foreach (var strings in Languages)
        {
            var region = Own(strings, null, Region(suggestion: new MeshRegionSuggestion("ap"))).Region!;
            Assert.NotNull(region.Status);
            Assert.Equal(MeshTone.Info, region.Status!.Tone);
            Assert.Equal(strings.Format("mesh.notice.region_suggestion", MeshText.Region(strings, "ap")), region.Status.Text);
            Assert.Null(region.Status.Reason);
            Assert.True(region.CanRequest);
            Assert.False(region.CanWithdraw);
            Assert.Equal("ap", region.Preselected);
        }
    }

    [Fact]
    public void APendingRequestCannotBeAskedAgainButCanBeWithdrawn()
    {
        foreach (var strings in Languages)
        {
            var pending = new MeshRegionChange("ap", "pending", null);
            var region = Own(strings, "pending", Region(pending, canRequest: true, canWithdraw: true)).Region!;
            Assert.Equal(MeshTone.Info, region.Status!.Tone);
            Assert.Equal(strings.Format("mesh.region.pending_request", MeshText.Region(strings, "ap")), region.Status.Text);
            Assert.False(region.CanRequest);
            Assert.True(region.CanWithdraw);
            Assert.Equal("ap", region.Preselected);
        }
    }

    [Fact]
    public void ARefusedRequestSaysWhyOnALineOfItsOwn()
    {
        foreach (var strings in Languages)
        {
            var rejected = new MeshRegionChange("ap", "rejected", strings["mesh.demo.reject_reason"]);
            var region = Own(strings, "rejected", Region(rejected, canRequest: true, canWithdraw: true)).Region!;
            Assert.Equal(MeshTone.Warning, region.Status!.Tone);
            Assert.Equal(strings["mesh.notice.region_rejected"], region.Status.Text);
            Assert.Equal(strings.Format("mesh.region.reason", strings["mesh.demo.reject_reason"]), region.Status.Reason);
            // A refused request can only be made again: withdrawing shows for a pending request alone.
            Assert.True(region.CanRequest);
            Assert.False(region.CanWithdraw);
        }
        var noReason = Own(English, "rejected", Region(new MeshRegionChange("ap", "rejected", null))).Region!;
        Assert.Null(noReason.Status!.Reason);
    }

    [Fact]
    public void TheRegionAnswerIsRead()
    {
        var answer = Parse("""
            {"code": "eu", "request": {"region": "ap", "state": "rejected", "rejectReason": "full"},
             "suggestion": {"region": "na"}, "targets": [{"code": "ap", "latencyMs": 80}, {"code": "na"}, {"code": ""}],
             "canRequest": true, "canWithdraw": false}
            """);
        var region = MeshRegion.Read(answer);
        Assert.Equal("eu", region.Code);
        Assert.Equal(new MeshRegionChange("ap", "rejected", "full"), region.Request);
        Assert.Equal("na", region.Suggestion!.Region);
        Assert.Equal(2, region.Targets.Count);
        Assert.Equal(80, region.Targets[0].LatencyMs);
        Assert.Null(region.Targets[1].LatencyMs);
        Assert.True(region.CanRequest);
        Assert.False(region.CanWithdraw);

        var empty = MeshRegion.Read(Parse("{}"));
        Assert.Null(empty.Request);
        Assert.Empty(empty.Targets);
        Assert.False(empty.CanRequest);
    }

    [Fact]
    public void TheRolesAreWhatTheSnapshotSays()
    {
        var roles = Own(English, null, Commands()).Roles!;
        Assert.True(roles.Relay);
        Assert.False(roles.HostMode);
        var none = MeshOwnShown.From(English, MeshOwn.Read(Parse("""{"self": {"name": "a"}}""")), null, null)!;
        Assert.Null(none.Roles);
    }

    [Fact]
    public void TheRegionQuestionSaysThisIsADesktopWindow()
    {
        // The shared layer offers the relay switch only to a desktop's full node, so the window must say what it is.
        var args = MeshRegion.Args(Parse("""{"network": {"state": "joined"}, "self": {"role": "server"}}"""), Parse("""{"capabilities": {"mesh": true}}"""));
        Assert.Equal("desktop", args.GetProperty("platform").GetString());
        Assert.Equal("joined", args.GetProperty("status").GetProperty("network").GetProperty("state").GetString());
        Assert.True(args.GetProperty("capabilities").GetProperty("capabilities").GetProperty("mesh").GetBoolean());
    }

    [Fact]
    public void TheRuntimeEditControlsAreDrawnOnlyForTheCommandsTheEngineRuns()
    {
        // Kernel 0.4 answers no mesh_commands: every flag is false, and so is a reply that is not there.
        var absent = MeshRegion.Read(Parse("""{"code": "eu", "canRequest": true}"""));
        Assert.False(absent.CanEditPaths || absent.CanSetPolicy || absent.CanSetRelay || absent.CanSetHostMode || absent.CanAdvertise);
        var listed = MeshRegion.Read(Parse("""{"canEditPaths": true, "canSetPolicy": true, "canSetRelay": true, "canSetHostMode": true, "canAdvertise": true}"""));
        Assert.True(listed.CanEditPaths && listed.CanSetPolicy && listed.CanSetRelay && listed.CanSetHostMode && listed.CanAdvertise);

        foreach (MeshRegion? region in new MeshRegion?[] { null, absent })
        {
            var own = Own(English, null, region);
            Assert.Null(own.Roles);
            // The advertised range stays in the list without 停止通告; the suggestions are left out.
            var row = Assert.Single(own.Advertising!);
            Assert.Equal("192.168.50.0/24", row.Cidr);
            Assert.Null(row.Action);
        }
        var relayOnly = Own(English, null, Commands() with { CanSetHostMode = false, CanAdvertise = false }).Roles!;
        Assert.True(relayOnly.Relay);
        Assert.Null(relayOnly.HostMode);
    }

    [Fact]
    public void AdvertisedRangesComeBeforeTheSuggestionsAndAPublicRangeHasNoButton()
    {
        foreach (var strings in Languages)
        {
            var own = Own(strings, null, Commands());
            Assert.Equal(new[] { "192.168.50.0/24", "10.8.0.0/24", "203.0.113.0/24" }, own.Advertising!.Select(row => row.Cidr).ToArray());
            Assert.Equal("withdraw", own.Advertising![0].Action);
            Assert.Null(own.Advertising[0].Hint);
            Assert.Equal("advertise", own.Advertising[1].Action);
            Assert.Equal(strings.Format("mesh.advertise.suggested", "en0"), own.Advertising[1].Hint);
            Assert.Null(own.Advertising[2].Action);
            Assert.Equal(strings["mesh.advertise.public"], own.Advertising[2].Hint);
            Assert.Null(own.AdvertisingEmpty);
        }
    }

    [Fact]
    public void ASuggestedRangeThatIsAlreadyAdvertisedIsListedOnce()
    {
        var own = MeshOwn.Read(Parse("""
            {"self": {"name": "a", "advertised": [{"cidr": "10.8.0.0/24"}],
              "suggestedSubnets": [{"cidr": "10.8.0.0/24", "interface": "en0"}, {"cidr": "172.16.0.0/16"}]}}
            """));
        var shown = MeshOwnShown.From(English, own, Commands(), null)!;
        Assert.Equal(new[] { "10.8.0.0/24", "172.16.0.0/16" }, shown.Advertising!.Select(row => row.Cidr).ToArray());
        Assert.Equal("withdraw", shown.Advertising![0].Action);
        Assert.Equal(English["mesh.advertise.suggested_plain"], shown.Advertising[1].Hint);
    }

    [Fact]
    public void NoAdvertisingFieldsMeansNoPartAndEmptyListsSayNone()
    {
        Assert.Null(MeshOwnShown.From(English, MeshOwn.Read(Parse("""{"self": {"name": "a"}}""")), null, null)!.Advertising);
        foreach (var strings in Languages)
        {
            var empty = MeshOwnShown.From(strings, MeshOwn.Read(Parse("""{"self": {"name": "a", "advertised": []}}""")), null, null)!;
            Assert.Empty(empty.Advertising!);
            Assert.Equal(strings["mesh.advertise.none"], empty.AdvertisingEmpty);
        }
    }

    [Fact]
    public void HowTheDeviceRunsIsTheListeningPortsTheNatTheForwardingAndTheBackbone()
    {
        foreach (var strings in Languages)
        {
            var running = Own(strings).Running;
            Assert.Equal(new[] { "listen", "nat", "forwarding" }, running.Select(line => line.Key).ToArray());
            Assert.Equal("TCP 11010 · UDP 11010", running[0].Value);
            Assert.True(running[0].Mono);
            Assert.Equal(strings["mesh.nat"], running[1].Label);
            Assert.Equal(strings["mesh.nat.cone"], running[1].Value);
            Assert.False(running[1].Mono);
            Assert.Equal(strings["mesh.forwarding.on"], running[2].Value);
            Assert.False(running[2].Mono);
        }
        var border = MeshOwn.Read(Parse("""{"self": {"name": "a", "ipForwarding": "not_needed", "backbone": {"state": "partial", "linksUp": 1, "linksTotal": 2}}}"""));
        var lines = MeshOwnShown.From(English, border, null, null)!.Running;
        Assert.Equal(new[] { "forwarding", "backbone" }, lines.Select(line => line.Key).ToArray());
        Assert.Equal("1/2 links up · Partly down", lines[1].Value);
    }

    [Fact]
    public void TheBackboneIsTheStateAloneWithoutCounts()
    {
        Assert.Equal("Normal", MeshText.Backbone(English, new MeshBackbone("ok", null, null)));
        Assert.Equal("已连通 2/2 · 正常", MeshText.Backbone(Chinese, new MeshBackbone("ok", 2, 2)));
        Assert.Equal(English["mesh.backbone.unavailable"], MeshText.Backbone(English, new MeshBackbone("strange", null, null)));
        Assert.Null(MeshText.IpForwarding(English, "strange"));
        Assert.Null(MeshText.IpForwarding(English, null));
    }

    // The commands.

    [Fact]
    public void ARegionRequestCarriesTheReasonOnlyWhenThereIsOne()
    {
        var with = MeshControl.RequestRegion("office", "ap", "closer to the office").GetProperty("request");
        Assert.Equal("mesh_request_region", with.GetProperty("cmd").GetString());
        Assert.Equal("office", with.GetProperty("network").GetString());
        Assert.Equal("ap", with.GetProperty("region").GetString());
        Assert.Equal("closer to the office", with.GetProperty("reason").GetString());
        Assert.False(MeshControl.RequestRegion("office", "ap", null).GetProperty("request").TryGetProperty("reason", out _));
        Assert.Equal("mesh_withdraw_region_request", MeshControl.WithdrawRegionRequest("office").GetProperty("request").GetProperty("cmd").GetString());
    }

    [Fact]
    public void TheReasonIsTrimmedAndAtMostFiveHundredCharacters()
    {
        Assert.Null(MeshControl.Reason("   "));
        Assert.Equal("a b", MeshControl.Reason("  a b \n"));
        Assert.Equal(500, MeshControl.Reason(new string('x', 800))!.Length);
        // A pair of surrogates is not cut in two.
        var cut = MeshControl.Reason(new string('x', 499) + "\U0001F600")!;
        Assert.Equal(499, cut.Length);
    }

    [Fact]
    public void TheRolesAndSubnetsAreSwitchedByTheirOwnCommands()
    {
        var relay = MeshControl.SetRelay("office", true).GetProperty("request");
        Assert.Equal("mesh_set_relay", relay.GetProperty("cmd").GetString());
        Assert.True(relay.GetProperty("enabled").GetBoolean());
        Assert.Equal("mesh_set_host_mode", MeshControl.SetHostMode("office", false).GetProperty("request").GetProperty("cmd").GetString());
        var advertise = MeshControl.Advertise("office", "10.8.0.0/24").GetProperty("request");
        Assert.Equal("mesh_advertise", advertise.GetProperty("cmd").GetString());
        Assert.Equal("10.8.0.0/24", advertise.GetProperty("cidr").GetString());
        Assert.Equal("mesh_withdraw", MeshControl.Withdraw("office", "10.8.0.0/24").GetProperty("request").GetProperty("cmd").GetString());
    }

    [Fact]
    public void TheDomainCommandNamesTheNetworkLikeThePolicy()
    {
        var dns = MeshControl.SetDns("office", true, "lab.internal").GetProperty("request");
        Assert.Equal("mesh_set_dns", dns.GetProperty("cmd").GetString());
        // Naming the network makes the core keep the choice in that network's saved configuration.
        Assert.Equal("office", dns.GetProperty("network").GetString());
        Assert.True(dns.GetProperty("enabled").GetBoolean());
        Assert.Equal("lab.internal", dns.GetProperty("suffix").GetString());
        var policy = MeshControl.SetPolicy("office", "hops").GetProperty("request");
        Assert.Equal("office", policy.GetProperty("network").GetString());
        Assert.Equal("hops", policy.GetProperty("policy").GetString());
    }

    [Fact]
    public void SavingAndRemovingANetworkAreTheCoresOwnCommands()
    {
        var form = new MeshNetworkForm("lab", "s3cret", "203.0.113.10", "10.0.0.2/24", false) { Plan = Fixed("10.0.0.2/24") };
        var save = MeshControl.Save(form.Config()!.Value);
        Assert.Equal("lab", save.GetProperty("config").GetProperty("network").GetProperty("name").GetString());
        Assert.Equal("office", MeshControl.Remove("office").GetProperty("network").GetString());
        Assert.Equal(new[] { "a", "b" }, MeshControl.SavedNames(Parse("""[{"name": "a"}, {"id": "x"}, {"name": "b"}]""")).ToArray());
        Assert.Empty(MeshControl.SavedNames(Parse("{}")));
    }

    // The form of 添加网络. What the address and range fields say is the shared layer's (view.address_plan); a plan stands in for it here.

    private static MeshAddressPlan Fixed(string address) => new("fixed", address, null, null);

    private static MeshAddressPlan Auto(string? range = null) => new("auto", null, range, null);

    private static MeshAddressPlan Refused(string mode, string problem) => new(mode, null, null, problem);

    [Fact]
    public void TheFormIsCheckedInTheOrderOfItsFields()
    {
        Assert.Equal(MeshFormProblem.Name, new MeshNetworkForm("  ", "s", "a.example", "", false).Problem);
        Assert.Equal(MeshFormProblem.Name, new MeshNetworkForm("a/b", "s", "a.example", "", false).Problem);
        Assert.Equal(MeshFormProblem.Name, new MeshNetworkForm(new string('n', 65), "s", "a.example", "", false).Problem);
        Assert.Equal(MeshFormProblem.Secret, new MeshNetworkForm("lab", "", "a.example", "", false).Problem);
        Assert.Equal(MeshFormProblem.Peers, new MeshNetworkForm("lab", "s", " \n ", "", false).Problem);
        var bad = new MeshNetworkForm("lab", "s", "a.example\nbad host:1\nb.example", "", false);
        Assert.Equal(MeshFormProblem.Peer, bad.Problem);
        Assert.Equal("bad host:1", bad.ProblemLine);
        Assert.Equal(MeshFormProblem.Address, new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/31", false) { Plan = Refused("fixed", "address") }.Problem);
        Assert.Null(new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", false) { Plan = Fixed("10.0.0.2/24") }.Problem);
        Assert.NotNull(new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", false) { Plan = Fixed("10.0.0.2/24") }.Config());
        // Until the shared layer has judged the address and range nothing can be saved.
        var unjudged = new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", false);
        Assert.Equal(MeshFormProblem.AddressPending, unjudged.Problem);
        Assert.Null(unjudged.Config());
    }

    [Fact]
    public void TheEncryptionModeIsChosenByTheUser()
    {
        // The form starts without a mode and never picks one.
        var none = new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", null) { Plan = Fixed("10.0.0.2/24") };
        Assert.Equal(MeshFormProblem.EncryptionMissing, none.Problem);
        Assert.Null(none.Config());
        Assert.Null((none with { Standard = false }).Problem);
        Assert.Null((none with { Standard = true }).Problem);
        // Every earlier problem is still said first.
        Assert.Equal(MeshFormProblem.Address, (none with { Address = "10.0.0.2", Plan = Refused("fixed", "address") }).Problem);
        Assert.Equal(MeshFormProblem.Name, (none with { Name = "" }).Problem);
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    public void ABlankVirtualAddressIsTheAutomaticOneAndWritesNoNodeAddress(string address)
    {
        var form = new MeshNetworkForm("lab", "s", "a.example", address, true) { Plan = Auto() };
        Assert.Null(form.Problem);
        var node = form.Config()!.Value.GetProperty("node");
        Assert.False(node.TryGetProperty("address", out _));
        Assert.False(node.TryGetProperty("auto_network", out _));
        // The range goes with it, as the network the address is taken from.
        var ranged = (form with { Range = "10.9.0.0/24", Plan = Auto("10.9.0.0/24") }).Config()!.Value.GetProperty("node");
        Assert.Equal("10.9.0.0/24", ranged.GetProperty("auto_network").GetString());
        Assert.False(ranged.TryGetProperty("address", out _));
    }

    [Theory]
    [InlineData("auto", "range", MeshFormProblem.Range)]
    [InlineData("fixed", "range_with_address", MeshFormProblem.RangeWithAddress)]
    [InlineData("auto", "auto_needs_standard", MeshFormProblem.AutoNeedsStandard)]
    [InlineData("fixed", "address", MeshFormProblem.Address)]
    [InlineData("fixed", "a-code-from-a-later-service", MeshFormProblem.Address)]
    public void AProblemTheSharedLayerNamesRefusesTheFormAndSavesNothing(string mode, string code, MeshFormProblem problem)
    {
        var form = new MeshNetworkForm("lab", "s", "a.example", "", true) { Plan = Refused(mode, code) };
        Assert.Equal(problem, form.Problem);
        Assert.Null(form.Config());
    }

    [Fact]
    public void TheDomainNamesSwitchStartsOnAndIsWrittenAsDnsEnabled()
    {
        var form = new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", true) { Plan = Fixed("10.0.0.2/24") };
        Assert.True(form.Dns);
        Assert.True(form.Config()!.Value.GetProperty("dns").GetProperty("enabled").GetBoolean());
        Assert.False((form with { Dns = false }).Config()!.Value.GetProperty("dns").GetProperty("enabled").GetBoolean());
    }

    [Fact]
    public void AnAnswerThatIsNotAPlanIsAServiceOfAnotherVersion()
    {
        foreach (var json in new[] { "null", "[]", "{}", """{"mode": ""}""" })
        {
            var error = Assert.Throws<JsonException>(() => MeshAddressPlan.Read(Parse(json)));
            Assert.True(CoreCompat.Incompatible(error));
        }
    }

    [Fact]
    public void TheAcquiringBannerNamesTheReasonAndOffersTheRangeOnlyWhenTheUserMustSetIt()
    {
        foreach (var strings in Languages)
        {
            var need = MeshAcquiring.Read(Parse("""{"id": "mesh.joining.assigning_address", "reasonId": "mesh.acquire.need_range", "action": "network_settings"}"""))!;
            var shown = need.Shown(strings);
            Assert.Equal(strings["mesh.joining.assigning_address"] + "\n" + strings["mesh.acquire.need_range"], shown.Text);
            Assert.Equal(MeshAcquiring.RangeAction, shown.Action);
            Assert.Equal(strings["mesh.action.network_settings"], shown.ActionText);
            var waiting = MeshAcquiring.Read(Parse("""{"id": "mesh.joining.assigning_address", "reasonId": "mesh.acquire.initial_sync", "action": null}"""))!.Shown(strings);
            Assert.Null(waiting.Action);
            Assert.Null(waiting.ActionText);
            // An unknown or missing reason shows the title alone.
            var unknown = MeshAcquiring.Read(Parse("""{"id": "mesh.joining.assigning_address", "reasonId": null, "action": null}"""))!.Shown(strings);
            Assert.Equal(strings["mesh.joining.assigning_address"], unknown.Text);
        }
        Assert.Null(MeshAcquiring.Read(Parse("null")));
        Assert.Null(MeshAcquiring.Read(Parse("{}")));
    }

    [Fact]
    public void EveryProblemOfTheFormHasASentenceInEveryLanguage()
    {
        foreach (var strings in Languages)
        {
            foreach (var problem in Enum.GetValues<MeshFormProblem>())
            {
                Assert.False(string.IsNullOrWhiteSpace(MeshNetworkForm.Text(strings, problem, "x:1")));
            }
            Assert.Contains("x:1", MeshNetworkForm.Text(strings, MeshFormProblem.Peer, "x:1"));
        }
    }

    [Theory]
    [InlineData("203.0.113.10", "203.0.113.10", 11010, "tcp")]
    [InlineData("udp://node.example:443", "node.example", 443, "udp")]
    [InlineData("TCP://node-1.example", "node-1.example", 11010, "tcp")]
    [InlineData("[2001:db8::1]:11011", "2001:db8::1", 11011, "tcp")]
    [InlineData("[2001:db8::1]", "2001:db8::1", 11010, "tcp")]
    public void APeerLineIsRead(string line, string server, int port, string transport) =>
        Assert.Equal(new MeshPeer(server, port, transport), MeshNetworkForm.ReadPeer(line));

    [Theory]
    [InlineData("")]
    [InlineData(":11010")]
    [InlineData("a:b:c")]
    [InlineData("a.example:0")]
    [InlineData("a.example:65536")]
    [InlineData("a_b.example")]
    [InlineData("[2001:db8::1")]
    [InlineData("[10.0.0.1]")]
    [InlineData("2001:db8::1")]
    public void ALineThatIsNoPeerIsRefused(string line) => Assert.Null(MeshNetworkForm.ReadPeer(line));

    [Theory]
    [InlineData("10.144.144.5/24", true)]
    [InlineData("10.0.0.2/8", true)]
    [InlineData("10.0.0.2/30", true)]
    [InlineData("10.0.0.2/7", false)]
    [InlineData("10.0.0.2/31", false)]
    [InlineData("10.0.0.2", false)]
    [InlineData("10.0.2/24", false)]
    [InlineData("fd00::1/64", false)]
    public void TheVirtualAddressIsAnIpv4AddressWithAPrefixOfEightToThirty(string text, bool valid) =>
        Assert.Equal(valid, MeshNetworkForm.ValidAddress(text));

    [Fact]
    public void TheConfigurationIsTheKernelsStructureWithTheSecret()
    {
        var config = new MeshNetworkForm(" lab ", "s3cret", "203.0.113.10\nudp://b.example:443", "10.0.0.2/24", false) { Plan = Fixed("10.0.0.2/24") }.Config()!.Value;
        Assert.Equal(1, config.GetProperty("config_version").GetInt32());
        var network = config.GetProperty("network");
        Assert.Equal("lab", network.GetProperty("name").GetString());
        Assert.Equal("s3cret", network.GetProperty("secret").GetString());
        Assert.Equal("managed", network.GetProperty("kind").GetString());
        Assert.True(network.GetProperty("secure_mode").GetBoolean());
        // A personal computer is a full node: no role is written (the kernel's default applies) and no listening port
        // (the core adds one when it saves the network); an access node would be refused one.
        Assert.False(config.GetProperty("node").TryGetProperty("role", out _));
        Assert.False(config.GetProperty("node").TryGetProperty("listen", out _));
        Assert.Equal("10.0.0.2/24", config.GetProperty("node").GetProperty("address").GetString());
        var peers = config.GetProperty("peers");
        Assert.Equal(2, peers.GetArrayLength());
        Assert.Equal(11010, peers[0].GetProperty("port").GetInt32());
        Assert.Equal("udp", peers[1].GetProperty("transport").GetString());

        var standard = new MeshNetworkForm("lab", "s", "a.example", "10.0.0.2/24", true) { Plan = Fixed("10.0.0.2/24") }.Config()!.Value;
        Assert.Equal("legacy", standard.GetProperty("network").GetProperty("kind").GetString());
        Assert.False(standard.GetProperty("network").GetProperty("secure_mode").GetBoolean());
        Assert.Equal("10.0.0.2/24", standard.GetProperty("node").GetProperty("address").GetString());
        Assert.Null(new MeshNetworkForm("", "s", "a.example", "", false).Config());
    }

    // The network settings.

    [Fact]
    public void TheSettingsAreReadFromTheSnapshotAndWhatItLacksIsNull()
    {
        var settings = MeshSettings.Read(MeshDemo.Status(English, null))!;
        Assert.Equal("office", settings.Network);
        Assert.True(settings.DnsEnabled);
        Assert.Equal("mesh.internal", settings.Suffix);
        Assert.Equal("latency", settings.Policy);

        var bare = MeshSettings.Read(Parse("""{"network": {"id": "x", "name": "X"}}"""))!;
        Assert.Null(bare.DnsEnabled);
        Assert.Null(bare.Suffix);
        Assert.Null(bare.Policy);
        Assert.Null(MeshSettings.Read(Parse("{}")));
    }

    [Theory]
    [InlineData("mesh.internal", true)]
    [InlineData("lab.eu.internal", true)]
    [InlineData("Lab.INTERNAL", true)]
    [InlineData("internal", false)]
    [InlineData("mesh.local", false)]
    [InlineData("a..internal", false)]
    [InlineData(".internal", false)]
    [InlineData("a b.internal", false)]
    [InlineData("é.internal", false)]
    public void ASuffixHasTwoLabelsAndEndsInInternal(string suffix, bool valid) =>
        Assert.Equal(valid, MeshSettings.ValidSuffix(suffix));

    [Fact]
    public void ASuffixIsAtMostOneHundredSeventyTwoBytes()
    {
        Assert.False(MeshSettings.ValidSuffix(new string('a', 170) + ".internal"));
        Assert.True(MeshSettings.ValidSuffix(new string('a', 160) + ".internal"));
    }

    // The custom paths.

    private static JsonElement PathsSnapshot() => MeshDemo.Status(English, "paths");

    [Fact]
    public void TheCustomPathsAreReadWithTheirWaypoints()
    {
        var slots = MeshPathEditing.Current(PathsSnapshot());
        Assert.Equal(4, slots.Count);
        Assert.Equal("p-1", slots[0].Id);
        Assert.False(slots[0].Draft.IsMember);
        Assert.Equal("192.0.2.0/24", slots[0].Draft.Target);
        Assert.Equal(new[] { "m-3" }, slots[0].Draft.Via.ToArray());
        Assert.True(slots[1].Draft.IsMember);
        Assert.Equal("m-5", slots[1].Draft.Target);
        Assert.Equal(new[] { "m-1", "m-3" }, slots[1].Draft.Via.ToArray());
        Assert.Equal(new[] { "m-1", "m-2", "m-3", "m-5" }, MeshPathEditing.Members(PathsSnapshot()).Select(member => member.Id).Order().ToArray());
    }

    [Fact]
    public void TheListSentNamesMembersByTheirAddressWithoutThePrefix()
    {
        var status = PathsSnapshot();
        var without = MeshPathEditing.Routing(status, remove: "p-1")!;
        Assert.Equal(3, without.Count);
        Assert.Equal("10.144.144.6", without[0].GetProperty("to_peer").GetString());
        Assert.Equal(new[] { "10.144.144.1", "10.144.144.3" }, without[0].GetProperty("via").EnumerateArray().Select(item => item.GetString()).ToArray());

        var added = MeshPathEditing.Routing(status, add: new MeshPathDraft(false, "192.0.2.128/25", ["m-2"]))!;
        Assert.Equal(5, added.Count);
        Assert.Equal("192.0.2.128/25", added[4].GetProperty("to_subnet").GetString());
    }

    [Fact]
    public void APathToTheSameTargetReplacesTheOldOne()
    {
        var replaced = MeshPathEditing.Routing(PathsSnapshot(), remove: "p-1", add: new MeshPathDraft(false, "192.0.2.0/24", ["m-1", "m-2"]))!;
        Assert.Equal(4, replaced.Count);
        var status = PathsSnapshot();
        var gateway = status.GetProperty("members").EnumerateArray().Single(member => member.GetProperty("id").GetString() == "m-2");
        var again = MeshPathEditing.Routing(status, add: new MeshPathDraft(false, "192.0.2.0/24", ["m-2"]))!;
        Assert.Equal(4, again.Count);
        Assert.Equal(gateway.GetProperty("address").GetString()!.Split('/')[0], Assert.Single(again[3].GetProperty("via").EnumerateArray()).GetString());
    }

    // The snapshot names a node that is not a member now by its address: it is sent back as it is, so that the paths
    // through it can still be removed.
    [Fact]
    public void APathThroughANodeThatLeftDoesNotBlockRemoval()
    {
        var status = JsonSerializer.Deserialize<JsonElement>("""
            {"members":[],"paths":[
              {"id":"p-1","target":{"subnet":"192.0.2.0/24"},"via":["192.0.2.9"]},
              {"id":"p-2","target":{"peer":"192.0.2.8"},"via":["192.0.2.9"]}]}
            """);
        var left = Assert.Single(MeshPathEditing.Routing(status, remove: "p-1")!);
        Assert.Equal("192.0.2.8", left.GetProperty("to_peer").GetString());
        Assert.Equal("192.0.2.9", Assert.Single(left.GetProperty("via").EnumerateArray()).GetString());
    }

    [Fact]
    public void AListWithAMemberThatHasNoAddressIsNotSent()
    {
        Assert.Null(MeshPathEditing.Routing(PathsSnapshot(), add: new MeshPathDraft(true, "m-5", ["m-404"])));
        Assert.Null(MeshPathEditing.Routing(PathsSnapshot(), add: new MeshPathDraft(true, "m-5", [])));
        Assert.Null(MeshPathEditing.Routing(PathsSnapshot(), add: new MeshPathDraft(true, "m-5", ["m-1", "m-2", "m-3", "m-1", "m-2", "m-3", "m-1"])));
    }

    [Theory]
    [InlineData("192.168.20.0/24", true)]
    [InlineData("fd00::/8", true)]
    [InlineData("192.168.20.0/33", false)]
    [InlineData("fd00::/129", false)]
    [InlineData("1/24", false)]
    [InlineData("192.168.20.0", false)]
    [InlineData("nonsense/24", false)]
    public void ASubnetIsAnAddressWithAPrefix(string text, bool valid) => Assert.Equal(valid, MeshPathEditing.Subnet(text));

    [Fact]
    public void ADraftIsCheckedInTheOrderTargetKindWaypoints()
    {
        Assert.Equal("mesh.path.problem_target", MeshPathEditing.Problem(new MeshPathDraft(true, " ", ["m-1"])));
        Assert.Equal("mesh.path.problem_subnet", MeshPathEditing.Problem(new MeshPathDraft(false, "10.0.0", ["m-1"])));
        Assert.Equal("mesh.path.problem_waypoints", MeshPathEditing.Problem(new MeshPathDraft(true, "m-5", [])));
        Assert.Equal("mesh.path.problem_waypoints", MeshPathEditing.Problem(new MeshPathDraft(true, "m-5", ["a", "b", "c", "d", "e", "f", "g"])));
        Assert.Null(MeshPathEditing.Problem(new MeshPathDraft(true, "m-5", ["m-1"])));
        foreach (var strings in Languages)
        {
            foreach (var id in new[] { "mesh.path.problem_target", "mesh.path.problem_subnet", "mesh.path.problem_waypoints", "mesh.failure.path_address" })
            {
                Assert.False(string.IsNullOrWhiteSpace(strings[id]));
            }
        }
    }

    [Fact]
    public void ThePreviewStartsWithThisDeviceAndEndsWithTheTarget()
    {
        var members = MeshPathEditing.Members(PathsSnapshot());
        var preview = MeshPathEditing.Preview(English, new MeshPathDraft(true, "m-5", ["m-1", "m-3"]), members);
        Assert.Equal(string.Join(MeshPathsShown.Arrow, English["mesh.connection.self"], "fra-border", "lon-host", "pve-home"), preview);
        var subnet = MeshPathEditing.Preview(Chinese, new MeshPathDraft(false, "10.0.0.0/8", ["m-1"]), members);
        Assert.EndsWith(MeshPathsShown.Arrow + "10.0.0.0/8", subnet);
        Assert.Equal(English["mesh.connection.self"], MeshPathEditing.Preview(English, new MeshPathDraft(true, "", []), members));
    }

    [Fact]
    public void EverySentenceOfTheNewPartsExistsInEveryLanguage()
    {
        var ids = new[]
        {
            "mesh.menu", "mesh.action.network_settings", "mesh.network.add", "mesh.network.remove", "mesh.network.remove_body",
            "mesh.own.identity", "mesh.own.roles", "mesh.own.advertised", "mesh.own.running", "mesh.own.none",
            "mesh.region.request", "mesh.region.withdraw", "mesh.region.submit", "mesh.region.warning", "mesh.region.no_targets",
            "mesh.role.relay", "mesh.role.relay_note", "mesh.role.host_mode", "mesh.advertise.start", "mesh.advertise.stop",
            "mesh.path.add", "mesh.path.edit", "mesh.path.remove", "mesh.path.undo", "mesh.settings.dns_enabled", "mesh.settings.suffix",
            "mesh.failure.demo_change", "mesh.entry.attention",
            "mesh.failure.relay_waypoint_on", "mesh.failure.relay_not_full", "mesh.failure.relay_not_saved", "mesh.failure.relay_not_restored",
        };
        foreach (var strings in Languages)
        {
            foreach (var id in ids)
            {
                Assert.False(string.IsNullOrWhiteSpace(strings[id]), id);
            }
        }
        Assert.Equal("有提示", Chinese["mesh.entry.attention"]);
        Assert.Equal("为其他成员转发", Chinese["mesh.role.relay"]);
    }
}

using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The mesh page without a window: what it reads from the core's answers (the shared samples of
/// crates/client-view/fixtures/cases.json and the demo snapshot) and the sentences it writes from them, in Chinese
/// and in English.
/// </summary>
public sealed class MeshTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);
    private static readonly Strings Traditional = Strings.For(Strings.TraditionalChinese);

    private static List<JsonElement> Cases(string command)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "cases.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        return document.RootElement.EnumerateArray()
            .Where(sample => sample.GetProperty("command").GetString() == command)
            .Select(sample => sample.Clone())
            .ToList();
    }

    private static JsonElement Status(JsonElement sample) => sample.GetProperty("args").GetProperty("status");

    // Some samples ask without any status at all (the entry of a core that answers nothing); they have no snapshot to match.
    private static bool HasStatus(JsonElement sample) => sample.GetProperty("args").TryGetProperty("status", out _);

    // The members, the notices and the entry the shared layer made of one and the same snapshot.
    private static MeshAnswers Answers(string snapshotMarker)
    {
        var members = Cases("view.mesh_members").Where(HasStatus).First(sample => Status(sample).GetRawText().Contains(snapshotMarker));
        var status = Status(members).GetRawText();
        var notices = Cases("view.mesh_notices").Where(HasStatus).First(sample => Status(sample).GetRawText() == status);
        var entry = Cases("view.mesh_entry").Where(HasStatus).First(sample => Status(sample).GetRawText() == status);
        return new MeshAnswers(
            MeshStatus.Read(Status(members)),
            MeshEntry.Read(entry.GetProperty("answer")),
            MeshMembers.Read(members.GetProperty("answer")),
            MeshNotice.Read(notices.GetProperty("answer")));
    }

    // The snapshot with the four regions, a refused request and a suggestion, as the sample members of other regions use it.
    private static MeshAnswers Regions() => Answers("\"oc\"");

    private static MeshShown Network(Strings strings, MeshAnswers answers, MeshQuery? query = null) =>
        MeshShown.Show(strings, MeshLink.Connected, demo: false, answers, unavailable: false, query ?? new MeshQuery(), refusal: null);

    [Fact]
    public void TheEntrySitsRightAfterTheProxies()
    {
        var ids = Sections.All.Select(section => section.Id).ToList();
        Assert.Equal(ids.IndexOf(Sections.Proxies) + 1, ids.IndexOf(Sections.Mesh));
        Assert.Equal("nav.mesh", Sections.Find(Sections.Mesh)!.Title);
        Assert.Equal("page.mesh.summary", Sections.Find(Sections.Mesh)!.Summary);
        Assert.Equal("组网", Chinese["nav.mesh"]);
        Assert.Equal("組網", Traditional["nav.mesh"]);
        Assert.Equal("Mesh", English["nav.mesh"]);
    }

    [Fact]
    public void TheLaunchOptionsOfTheDemoAreRead()
    {
        // A switch takes no value: the option after it is still read.
        var launch = Launch.Parse(["--demo-mesh", "--page", "mesh", "--mesh-variant", "rejected"]);
        Assert.True(launch.DemoMesh);
        Assert.Equal(Sections.Mesh, launch.Page);
        Assert.Equal("rejected", launch.MeshVariant);

        var plain = Launch.Parse(["--page", "mesh"]);
        Assert.False(plain.DemoMesh);
        Assert.Null(plain.MeshVariant);
        Assert.Equal(new Launch(null, Appearance.System, Sections.Overview), Launch.Parse([]));

        Assert.Null(Launch.Parse(["--demo-mesh", "--mesh-variant", "sideways"]).MeshVariant);
        Assert.Equal("pending", Launch.Parse(["--mesh-variant=pending"]).MeshVariant);
        Assert.False(Launch.Parse(["--demo-mesh=false"]).DemoMesh);
    }

    [Fact]
    public void ACoreWithoutAMeshIsNotAvailable()
    {
        Assert.False(MeshStatus.Read(JsonDocument.Parse("""{"ok": false, "error": {"code": "unsupported"}}""").RootElement).Available);
        Assert.False(MeshStatus.Read(JsonDocument.Parse("""{"available": false}""").RootElement).Available);
        Assert.False(MeshStatus.Read(JsonDocument.Parse("[]").RootElement).Available);
        Assert.True(MeshStatus.Read(JsonDocument.Parse("""{"available": true}""").RootElement).Available);
        Assert.Equal("unsupported", MeshStatus.RefusalCode(JsonDocument.Parse("""{"ok": false, "error": {"code": "unsupported"}}""").RootElement));
        Assert.Null(MeshStatus.RefusalCode(JsonDocument.Parse("""{"ok": true}""").RootElement));
    }

    [Fact]
    public void EverySampleEntryIsRead()
    {
        var cases = Cases("view.mesh_entry");
        Assert.True(cases.Count >= 3, "the entry samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var read = MeshEntry.Read(answer);
            Assert.Equal(answer.GetProperty("available").GetBoolean(), read.Available);
            if (answer.TryGetProperty("online", out var online))
            {
                Assert.Equal(online.GetInt64(), read.Online);
                Assert.Equal(answer.GetProperty("total").GetInt64(), read.Total);
                Assert.Equal(answer.GetProperty("attention").GetBoolean(), read.Attention);
            }
        }
    }

    [Fact]
    public void TheLatencyTonesAreTheSharedLayers()
    {
        var cases = Cases("view.mesh_latency_tone");
        Assert.True(cases.Count >= 3, "the tone samples are missing");
        foreach (var sample in cases)
        {
            long? milliseconds = sample.GetProperty("args").TryGetProperty("latencyMs", out var value) ? value.GetInt64() : null;
            Assert.Equal(sample.GetProperty("answer").GetString(), MeshText.ToneName(milliseconds));
        }
        Assert.Equal(MeshTone.Good, MeshText.LatencyTone(119));
        Assert.Equal(MeshTone.Warning, MeshText.LatencyTone(120));
        Assert.Equal(MeshTone.Danger, MeshText.LatencyTone(250));
        Assert.Equal(MeshTone.Neutral, MeshText.LatencyTone(null));
    }

    [Fact]
    public void EverySampleListOfMembersIsReadAndShownInEveryLanguage()
    {
        var cases = Cases("view.mesh_members");
        Assert.True(cases.Count >= 7, "the member samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var read = MeshMembers.Read(answer);
            Assert.Equal(answer.GetProperty("groups").GetArrayLength(), read.Groups.Count);
            for (var index = 0; index < read.Groups.Count; index++)
            {
                var group = answer.GetProperty("groups")[index];
                Assert.Equal(group.GetProperty("rows").GetArrayLength(), read.Groups[index].Rows.Count);
                Assert.Equal(group.GetProperty("summary").ValueKind == JsonValueKind.Object, read.Groups[index].Summary is not null);
            }
            // A sample whose status names no network is read, but the page shows no network for it.
            if (!Status(sample).TryGetProperty("network", out _))
            {
                continue;
            }
            foreach (var strings in new[] { English, Chinese, Traditional })
            {
                var shown = MeshShown.Show(
                    strings,
                    MeshLink.Connected,
                    demo: false,
                    new MeshAnswers(MeshStatus.Read(Status(sample)), MeshEntry.Read(JsonDocument.Parse("""{"available": true}""").RootElement), read, []),
                    unavailable: false,
                    new MeshQuery(),
                    refusal: null);
                var members = shown.Members!;
                Assert.Equal(read.Groups.Count, members.Groups.Count);
                foreach (var row in members.Groups.SelectMany(group => group.Rows))
                {
                    Assert.False(string.IsNullOrWhiteSpace(row.Name));
                    Assert.False(string.IsNullOrWhiteSpace(row.Connection));
                    Assert.False(string.IsNullOrWhiteSpace(row.Latency));
                    Assert.All(row.Tags, tag => Assert.False(string.IsNullOrWhiteSpace(tag.Text)));
                }
            }
        }
    }

    [Fact]
    public void TheMembersAreGroupedByRegionWithOtherRegionsAsOneLine()
    {
        var shown = Network(English, Regions());
        Assert.Equal(MeshPageKind.Network, shown.Kind);
        var groups = shown.Members!.Groups;
        Assert.Equal(["Europe", "Asia Pacific", "Mainland China", "oc"], groups.Select(group => group.Title));

        // The local region lists its members, with a header.
        var local = groups[0];
        Assert.True(local.Open);
        Assert.Null(local.Summary);
        Assert.Equal("4 members", local.Count);
        Assert.Equal(["par-laptop", "fra-border", "lon-host", "pve-home"], local.Rows.Select(row => row.Name));

        var own = local.Rows[0];
        Assert.Equal(["Endpoint", "This device"], own.Tags.Select(tag => tag.Text));
        Assert.Equal("This device", own.Connection);
        Assert.Equal(MeshShown.Unknown, own.Latency);
        Assert.Equal(MeshShown.Unknown, own.Transport);

        var border = local.Rows[1];
        Assert.Equal("10.144.144.1/24", border.Address);
        Assert.Equal("Border", Assert.Single(border.Tags).Text);
        Assert.Equal("Peer-to-peer", border.Connection);
        Assert.Equal("UDP", border.Transport);
        Assert.Equal("11", border.Latency);
        Assert.Equal(MeshTone.Good, border.LatencyTone);
        Assert.Equal(MeshTone.Good, border.State);
        Assert.Equal("fra-border\nfra-border.eu.mesh.internal", border.Tooltip);

        var bridge = local.Rows[3];
        Assert.Contains(bridge.Tags, tag => tag.Text == "External network bridge" && tag.Tone == MeshTone.Warning);

        // Another region is one line: its state, the way out, the loss where the link reports it, and its ranges.
        var asia = groups[1];
        Assert.False(asia.Open);
        var line = asia.Summary!;
        Assert.Equal("Reachable", line.State);
        Assert.Equal(MeshTone.Good, line.StateTone);
        Assert.Null(line.Via);
        Assert.Equal("190", line.Latency);
        Assert.Equal("Exit border fra-border · Loss 1%", line.Detail);
        var range = Assert.Single(line.Ranges);
        Assert.Equal("10.151.0.0/16", range.Text);
        Assert.Equal("Summary", range.Kind!.Text);

        var china = groups[2].Summary!;
        Assert.Equal("Down", china.State);
        Assert.Equal(MeshTone.Danger, china.StateTone);
        Assert.Equal(MeshShown.Unknown, china.Latency);
        Assert.Equal("Exit border fra-border · Loss 100%", china.Detail);
        Assert.Equal(MeshTone.Danger, Assert.Single(china.Ranges).State);
        Assert.True(groups[2].Open);

        // A region without a link, a member or a loss has no detail line.
        var oceania = groups[3].Summary!;
        Assert.Null(oceania.Detail);
        Assert.Empty(oceania.Ranges);
    }

    [Fact]
    public void TheSameListReadsInChinese()
    {
        var shown = Network(Chinese, Regions());
        var groups = shown.Members!.Groups;
        Assert.Equal(["欧洲", "亚太", "中国大陆", "oc"], groups.Select(group => group.Title));
        Assert.Equal("4 台", groups[0].Count);
        Assert.Equal("可达", groups[1].Summary!.State);
        Assert.Equal("出口边界 fra-border · 丢包 1%", groups[1].Summary!.Detail);
        Assert.Equal("中断", groups[2].Summary!.State);
        Assert.Equal("直连", groups[0].Rows[1].Connection);
        Assert.Equal("边界", groups[0].Rows[1].Tags[0].Text);
        Assert.Equal("本机", groups[0].Rows[0].Connection);
    }

    [Fact]
    public void TheHeaderNamesTheNetworkItsStateAndHowItIsEncrypted()
    {
        var header = Network(English, Regions()).Header!;
        Assert.Equal("office", header.Name);
        Assert.Equal("Joined · 4/4 online", header.Status);
        Assert.Equal(MeshTone.Good, header.StatusTone);
        Assert.Equal("Forward secrecy", header.Security);
        Assert.Equal(MeshTone.Accent, header.SecurityTone);
        Assert.Equal("par-laptop.eu.mesh.internal", header.Domain);
        Assert.Equal("10.144.144.5/24", header.Address);
        Assert.Equal("Europe · Lowest latency to fra-border", header.Region);
        Assert.True(header.Joined);

        var chinese = Network(Chinese, Regions()).Header!;
        Assert.Equal("已加入 · 4/4 台在线", chinese.Status);
        Assert.Equal("欧洲 · 到 fra-border 延迟最低", chinese.Region);
    }

    [Fact]
    public void NoEncryptionIsMarkedDangerousAndNoForwardSecrecyAWarning()
    {
        Assert.Equal(MeshTone.Danger, MeshText.SecurityTone("none"));
        Assert.Equal(MeshTone.Warning, MeshText.SecurityTone("standard"));
        Assert.Equal("未加密", MeshText.Security(Chinese, "none"));
        Assert.Equal("未启用前向保密", MeshText.Security(Chinese, "standard"));
        Assert.Equal("未啟用前向保密", MeshText.Security(Traditional, "standard"));
        Assert.Null(MeshText.Security(English, null));
    }

    [Fact]
    public void ARequestForAnotherRegionSaysSoInTheRegionLine()
    {
        Assert.Equal("Asia Pacific · Pending approval", MeshText.RegionLine(English, "ap", "pending", "fra-border"));
        Assert.Equal("亚太 · 已固定", MeshText.RegionLine(Chinese, "ap", "pinned", null));
        Assert.Equal("Europe", MeshText.RegionLine(English, "eu", "auto", null));
    }

    [Fact]
    public void RegionCodesAreNamedInTheLanguageOfTheWindow()
    {
        Assert.Equal(["中国大陆", "亚太", "欧洲", "北美"], new[] { "cn", "ap", "eu", "na" }.Select(code => MeshText.Region(Chinese, code)));
        Assert.Equal(["中國大陸", "亞太", "歐洲", "北美"], new[] { "cn", "ap", "eu", "na" }.Select(code => MeshText.Region(Traditional, code)));
        Assert.Equal(["Mainland China", "Asia Pacific", "Europe", "North America"], new[] { "cn", "ap", "eu", "na" }.Select(code => MeshText.Region(English, code)));
        // Another code, and a name that is already one, are shown as they are.
        Assert.Equal("oc", MeshText.Region(English, "oc"));
        Assert.Equal("大洋洲", MeshText.Region(English, "大洋洲"));
    }

    [Fact]
    public void ADetouredRegionIsNamedWithTheWayAround()
    {
        var summary = new MeshRegionSummary("detour", "fra-border", "ap", 300, 0.123, []);
        var shown = MeshShown.Summary(English, summary);
        Assert.Equal("Detoured", shown.State);
        Assert.Equal(MeshTone.Warning, shown.StateTone);
        Assert.Equal("Via Asia Pacific", shown.Via);
        Assert.Equal(MeshTone.Danger, shown.LatencyTone);
        Assert.Equal("Exit border fra-border · Loss 12.3%", shown.Detail);
        Assert.Equal("经亚太", MeshShown.Summary(Chinese, summary).Via);
    }

    [Fact]
    public void EverySampleNoticeHasASentenceInEveryLanguage()
    {
        var cases = Cases("view.mesh_notices");
        Assert.True(cases.Count >= 10, "the notice samples are missing");
        foreach (var sample in cases)
        {
            foreach (var notice in MeshNotice.Read(sample.GetProperty("answer")))
            {
                foreach (var strings in new[] { English, Chinese, Traditional })
                {
                    var text = MeshText.Notice(strings, notice);
                    Assert.False(string.IsNullOrWhiteSpace(text), notice.Id);
                    Assert.DoesNotContain("{", text);
                }
            }
        }
    }

    [Fact]
    public void NoticesAreWrittenFromTheirIdAndValues()
    {
        MeshNotice Notice(string id, string key, string values) =>
            new(id, key, JsonDocument.Parse(values).RootElement.EnumerateArray().Select(value => value.Clone()).ToList(), null, false);

        Assert.Equal(
            "自定义路径已回落：sha-host 不可达。192.168.20.0/24 使用默认路径。",
            MeshText.Notice(Chinese, Notice("mesh.notice.path_fallback", "fallback:p-1:m-9", """["sha-host", "192.168.20.0/24"]""")));
        Assert.Equal(
            "Custom path fell back: hop limit exceeded. 192.168.20.0/24 uses the default path.",
            MeshText.Notice(English, Notice("mesh.notice.path_hop_limit", "fallback:p-1:m-9", """["192.168.20.0/24"]""")));
        // The shared layer gives region codes; the window names them.
        Assert.Equal(
            "欧洲至中国大陆已改经亚太：直连链路丢包 12%。",
            MeshText.Notice(Chinese, Notice("mesh.notice.detour_loss", "detour:eu:cn:ap", """["eu", "cn", "ap", 12]""")));
        Assert.Equal(
            "Europe to Mainland China now routed via Asia Pacific: direct link latency 400 ms.",
            MeshText.Notice(English, Notice("mesh.notice.detour_latency", "detour:eu:cn:ap", """["eu", "cn", "ap", 400]""")));
        Assert.Equal(
            "Europe to Mainland China now routed via Asia Pacific: direct link latency too high.",
            MeshText.Notice(English, Notice("mesh.notice.detour_latency", "detour:eu:cn:ap", """["eu", "cn", "ap", null]""")));
        Assert.Equal(
            "至亚太的跨区链路中断：亚太的成员与子网暂不可达。",
            MeshText.Notice(Chinese, Notice("mesh.notice.link_down", "link_down:ap", """["ap"]""")));
        Assert.Equal(
            "2 台成员不可达：a、b。",
            MeshText.Notice(Chinese, Notice("mesh.notice.partial", "partial", """[2, ["a", "b"]]""")));
        Assert.Equal(
            "2 members unreachable: a, b.",
            MeshText.Notice(English, Notice("mesh.notice.partial", "partial", """[2, ["a", "b"]]""")));
        Assert.Equal(
            "2 台成员的地址未受管，地址可能变化。",
            MeshText.Notice(Chinese, Notice("mesh.notice.address_unmanaged", "address_unmanaged", """[2]""")));
        Assert.Equal(
            "Unmanaged member addresses: 2. These addresses may change.",
            MeshText.Notice(English, Notice("mesh.notice.address_unmanaged", "address_unmanaged", """[2]""")));
        Assert.Equal(
            "宿主组 10.127.3.0/24 不可达。",
            MeshText.Notice(Chinese, Notice("mesh.notice.host_group_unreachable", "host_group:10.127.3.0/24", """["10.127.3.0/24", null]""")));
        Assert.Equal(
            "变更地区的申请已被拒绝。原因：capacity",
            MeshText.Notice(Chinese, Notice("mesh.notice.region_rejected", "region_rejected:rq-1", """["ap", "capacity"]""")));
        Assert.Equal(
            "至亚太的延迟持续较低，可申请变更至亚太。",
            MeshText.Notice(Chinese, Notice("mesh.notice.region_suggestion", "region_suggestion:ap", """["ap"]""")));
    }

    [Fact]
    public void AFailureIsWrittenFromItsCodeAndKeepsItsDetail()
    {
        MeshNotice Failure(string code, string detail) =>
            new("mesh.notice." + code, "failure:" + code, [JsonDocument.Parse($"\"{detail}\"").RootElement], null, false);

        var port = Failure("port_in_use", "11010");
        Assert.Equal("无法启动组网：监听端口已被占用。", MeshText.Notice(Chinese, port));
        Assert.Equal("Mesh cannot start: the listening port is in use.", MeshText.Notice(English, port));
        Assert.Equal("11010", MeshText.NoticeDetail(port));
        // A refused peer's key carries the node id after the code; the code is still found.
        var peer = new MeshNotice("mesh.notice.peer_not_native", "failure:peer_not_native:node-7f3a", [JsonDocument.Parse("\"lon-host (node-7f3a)\"").RootElement], null, false);
        Assert.Equal("已拒绝对端连接：对端非本系统节点。", MeshText.Notice(Chinese, peer));
        // A failure code this version does not know is the general sentence.
        Assert.Equal("操作未完成。", MeshText.Notice(Chinese, Failure("something_new", "x")));
        // Notices that are not failures have no detail.
        Assert.Null(MeshText.NoticeDetail(new MeshNotice("mesh.notice.partial", "partial", [], null, false)));
    }

    [Fact]
    public void TheRegionNoticesBelongToTheRegionRowNotToTheBanners()
    {
        var answers = Regions();
        Assert.Contains(answers.Notices, notice => notice.Id == "mesh.notice.region_rejected");
        Assert.Contains(answers.Notices, notice => notice.Id == "mesh.notice.region_suggestion");
        var shown = Network(Chinese, answers);
        Assert.Equal(
            ["至中国大陆的跨区链路中断：中国大陆的成员与子网暂不可达。", "宿主组 10.127.3.0/24 不可达：网关 lon-host 不可达。"],
            shown.Notices.Select(notice => notice.Text));
    }

    [Fact]
    public void ARowThatUnfoldsKeepsAtMostFiveChildrenAndSaysHowManyAreLeft()
    {
        var children = Enumerable.Range(1, 8).Select(index => new MeshChild("subnet", $"192.168.{index}.0/24", null, null, false)).ToList();
        var row = new MeshRow("m-2", "ams-gw", false, "gateway", "online", "10.144.144.2/24", "ams-gw.eu.mesh.internal", "relay", 2, "tcp", 130, "medium", "subnets", 8, children, 5, false, ["unmanaged"]);
        var shown = MeshShown.Row(English, row);
        Assert.Equal(5, shown.Visible);
        Assert.Equal(8, shown.Children.Count);
        Assert.Equal("3 more", shown.Remaining);
        Assert.Equal("8 subnets", shown.Contains);
        Assert.Equal("Relayed, 2 hops", shown.Connection);
        Assert.Equal("130", shown.Latency);
        Assert.Equal(MeshTone.Warning, shown.LatencyTone);
        Assert.Equal(["Gateway", "Address unmanaged"], shown.Tags.Select(tag => tag.Text));
        Assert.Equal("另 3 项", MeshShown.Row(Chinese, row).Remaining);

        var all = MeshShown.Row(English, row with { VisibleChildren = 8 });
        Assert.Null(all.Remaining);
    }

    [Fact]
    public void AnUnreachableMemberSaysTimedOut()
    {
        var row = new MeshRow("m-9", "sha-host", false, "host", "unreachable", null, null, "unreachable", 0, null, null, "timeout", null, 0, [], 0, false, []);
        var shown = MeshShown.Row(English, row);
        Assert.Equal("Timed out", shown.Latency);
        Assert.Equal(MeshTone.Danger, shown.State);
        Assert.Equal(MeshTone.Neutral, shown.LatencyTone);
        Assert.Equal("Unreachable", shown.Connection);
        Assert.Equal(MeshShown.Unknown, shown.Address);
        Assert.Equal("逾時", MeshShown.Row(Traditional, row).Latency);
    }

    [Fact]
    public void WhatStandsInPlaceOfThePageSaysWhy()
    {
        var query = new MeshQuery();
        var answers = Regions();
        Assert.Equal(English["core.unavailable"], MeshShown.Show(English, MeshLink.Unavailable, false, null, false, query, null).Message);
        Assert.Equal(English["core.connecting"], MeshShown.Show(English, MeshLink.Connecting, false, answers, false, query, null).Message);
        var none = MeshShown.Show(Chinese, MeshLink.Connected, false, null, unavailable: true, query, null);
        Assert.Equal(MeshPageKind.Message, none.Kind);
        Assert.Equal("当前内核不支持此操作。", none.Message);
        Assert.Equal(MeshPageKind.Waiting, MeshShown.Show(Chinese, MeshLink.Connected, false, null, unavailable: false, query, null).Kind);

        var empty = new MeshAnswers(MeshStatus.Read(JsonDocument.Parse("""{"available": true}""").RootElement), MeshEntry.Read(JsonDocument.Parse("""{"available": true}""").RootElement), MeshMembers.Read(JsonDocument.Parse("{}").RootElement), []);
        var noNetwork = MeshShown.Show(English, MeshLink.Connected, false, empty, false, query, null);
        Assert.Equal(MeshPageKind.NoNetwork, noNetwork.Kind);
        Assert.Equal("No networks", noNetwork.Message);
    }

    [Fact]
    public void AnEmptyListSaysWhetherASearchIsToBlame()
    {
        var empty = MeshMembers.Read(JsonDocument.Parse("""{"groupBy": "region", "groups": []}""").RootElement);
        var answers = Regions() with { Members = empty };
        Assert.Equal("No members", Network(English, answers).Members!.Empty);
        Assert.Equal("无匹配的成员", Network(Chinese, answers, new MeshQuery(Search: "zzz")).Members!.Empty);
        Assert.Equal("無相符的成員", Network(Traditional, answers, new MeshQuery(Filter: "online")).Members!.Empty);
    }

    [Fact]
    public void AFailedJoinIsWrittenFromTheCodeTheCoreGave()
    {
        var shown = MeshShown.Show(English, MeshLink.Connected, false, Regions(), false, new MeshQuery(), refusal: "unsupported");
        Assert.Equal("The current engine does not support this operation.", shown.Refusal);
        Assert.Equal("操作未完成：没有可撤回的申请。", MeshText.Failure(Chinese, "region_request_not_found"));
        Assert.Equal("操作未完成。", MeshText.Failure(Chinese, null));
        Assert.Equal("Operation not completed.", MeshText.Failure(English, "no_such_code"));
    }

    [Fact]
    public void TheDemoNetworkIsTheOneTheAppleClientsShow()
    {
        var status = MeshStatus.Read(MeshDemo.Status(English, null));
        Assert.True(status.Available);
        var network = status.Network!;
        Assert.Equal("office", network.Id);
        Assert.Equal("joined", network.State);
        Assert.Equal("forward_secrecy", network.Security);
        Assert.Equal("par-phone", status.Self!.Name);
        Assert.Equal("eu", status.Self.Region);
        Assert.Equal("fra-border", status.Self.RegionBorder);
        Assert.Equal(4, status.Raw.GetProperty("members").GetArrayLength());
        Assert.Equal("ap", status.Raw.GetProperty("self").GetProperty("regionSuggestion").GetProperty("region").GetString());
        Assert.False(status.Raw.GetProperty("self").TryGetProperty("regionRequest", out _));
    }

    [Fact]
    public void TheDemoVariantsHaveARegionRequestWaitingOrRefused()
    {
        var pending = MeshDemo.Status(English, "pending").GetProperty("self");
        Assert.Equal("pending", pending.GetProperty("regionState").GetString());
        Assert.Equal("pending", pending.GetProperty("regionRequest").GetProperty("state").GetString());
        Assert.Equal("ap", pending.GetProperty("regionRequest").GetProperty("region").GetString());
        Assert.False(pending.TryGetProperty("regionSuggestion", out _));

        foreach (var strings in new[] { English, Chinese, Traditional })
        {
            var rejected = MeshDemo.Status(strings, "rejected").GetProperty("self");
            Assert.Equal("auto", rejected.GetProperty("regionState").GetString());
            var request = rejected.GetProperty("regionRequest");
            Assert.Equal("rejected", request.GetProperty("state").GetString());
            Assert.Equal(strings["mesh.demo.reject_reason"], request.GetProperty("rejectReason").GetString());
            Assert.False(rejected.TryGetProperty("regionSuggestion", out _));
        }
        // A variant that is not one is the plain demo.
        Assert.False(MeshDemo.Status(English, "sideways").GetProperty("self").TryGetProperty("regionRequest", out _));
    }

    [Fact]
    public void TheDemoSaysItIsMadeUp()
    {
        var shown = MeshShown.Show(English, MeshLink.Connected, demo: true, Regions(), false, new MeshQuery(), null);
        Assert.Equal("Demo data: these members are not a real network.", shown.Demo);
        Assert.Equal("演示数据：这些成员不是真实网络。", MeshShown.Show(Chinese, MeshLink.Connected, true, Regions(), false, new MeshQuery(), null).Demo);
        Assert.Null(Network(English, Regions()).Demo);
        // Without the service the demo says that too, not a made-up answer.
        Assert.Equal(English["core.unavailable"], MeshShown.Show(English, MeshLink.Unavailable, true, null, false, new MeshQuery(), null).Message);
    }

    [Fact]
    public void TheQuestionsCarryTheStatusAndWhatTheListIsNarrowedBy()
    {
        var status = MeshDemo.Status(English, null);
        var args = new MeshQuery("role", "online", "latency", "fra").Args(status);
        Assert.Equal("role", args.GetProperty("groupBy").GetString());
        Assert.Equal("online", args.GetProperty("filter").GetString());
        Assert.Equal("latency", args.GetProperty("sort").GetString());
        Assert.Equal("fra", args.GetProperty("query").GetString());
        Assert.Equal(0, args.GetProperty("devices").GetArrayLength());
        Assert.Equal("office", args.GetProperty("status").GetProperty("network").GetProperty("id").GetString());
        Assert.Equal("mesh_status", MeshStatus.Args().GetProperty("request").GetProperty("cmd").GetString());
        var join = MeshStatus.JoinArgs("office", true);
        Assert.Equal("office", join.GetProperty("network").GetString());
        Assert.True(join.GetProperty("joined").GetBoolean());
    }
}

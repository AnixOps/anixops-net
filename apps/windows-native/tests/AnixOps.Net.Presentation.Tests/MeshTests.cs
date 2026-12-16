using System.Text.Json;
using System.Text.Json.Nodes;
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

    private static JsonElement ReviewAnswer(JsonElement args) =>
        Assert.Single(Cases("view.mesh_form"), sample => JsonElement.DeepEquals(sample.GetProperty("args"), args))
            .GetProperty("answer");

    // The shared layer's judgement of the address and range fields: a fixture whose arguments are exactly the ones sent.
    private static JsonElement PlanAnswer(JsonElement args) =>
        Assert.Single(Cases("view.address_plan"), sample => JsonElement.DeepEquals(sample.GetProperty("args"), args))
            .GetProperty("answer");

    private static MeshNetworkForm Planned(MeshNetworkForm form) =>
        form with { Plan = MeshAddressPlan.Read(PlanAnswer(MeshControl.Plan(form))) };

    private static MeshNetworkForm Reviewed(MeshNetworkForm form) =>
        Planned(form with { Review = MeshFormReview.Read(ReviewAnswer(MeshControl.Review(MeshNetworkForm.Prefill(MeshDemo.EditForm), form))) });

    [Fact]
    public void EditingRequiresExplicitFieldEditSupportAndPreservesRefusals()
    {
        Assert.Null(MeshNetworkForm.EditRefusal(MeshDemo.EditForm));
        var answer = JsonNode.Parse(MeshDemo.EditForm.GetRawText())!.AsObject();
        answer.Remove("fieldEdits");
        var code = MeshNetworkForm.EditRefusal(MeshControl.Element(answer));
        Assert.Equal("edit_requires_update", code);
        Assert.Equal(Chinese["mesh.failure.edit_requires_update"], MeshText.Failure(Chinese, code));
        foreach (var flag in new[] { "false", "null", "1", "\"true\"" })
        {
            answer["fieldEdits"] = JsonNode.Parse(flag);
            Assert.Equal(code, MeshNetworkForm.EditRefusal(MeshControl.Element(answer)));
        }
        var refused = JsonSerializer.SerializeToElement(new { ok = false, error = new { code = "not_allowed" } });
        Assert.Equal("not_allowed", MeshNetworkForm.EditRefusal(refused));
    }

    [Fact]
    public void EditingKeepsTheOriginalTargetAndSendsOnlyTheFormFields()
    {
        var lines = Assert.Single(Cases("view.mesh_peer_lines")).GetProperty("answer").GetString()!;
        var form = Reviewed(MeshNetworkForm.Prefill(MeshDemo.EditForm) with { Peers = lines });
        Assert.Empty(form.Secret);
        Assert.False(MeshNetworkForm.ValidAddress("192.0.2.010/24"));
        Assert.Null(form.Validate(out _, keepSecret: true));
        Assert.Equal(MeshFormProblem.Secret, form.Problem);
        var args = MeshControl.Edit("orchard", form);
        Assert.Equal("orchard", args.GetProperty("network").GetString());
        Assert.Equal(lines, args.GetProperty("peers").GetString());
        Assert.False(args.TryGetProperty("secret", out _));
        Assert.False(args.TryGetProperty("standard", out _));
        Assert.False(args.TryGetProperty("address", out _));
        Assert.False(args.TryGetProperty("listen", out _));
        Assert.False(args.TryGetProperty("config", out _));
    }

    [Fact]
    public async Task UnchangedEditNeverReachesTheSaveCommand()
    {
        var initial = MeshNetworkForm.Prefill(MeshDemo.EditForm);
        var submission = new MeshNetworkSubmission(initial);
        var result = await submission.SendAsync(initial, args => Task.FromResult(ReviewAnswer(args)),
            args => Task.FromResult(PlanAnswer(args)),
            _ => throw new Xunit.Sdk.XunitException("unexpected save"), _ => { });
        Assert.Equal("invalid_argument", result);
        Assert.False(submission.Pending);
    }

    [Fact]
    public void EditRequiresAnEffectiveChangeAndPreservesHiddenOrClearedPorts()
    {
        var initial = MeshNetworkForm.Prefill(MeshDemo.EditForm);
        var submission = new MeshNetworkSubmission(initial);
        Assert.Equal("11010", initial.Listen);
        Assert.False(submission.CanSubmit(Reviewed(initial)));
        foreach (var port in new[] { "", "  ", " 011010 " })
        {
            var form = Reviewed(initial with { Listen = port, Peers = " UDP://192.0.2.10 ", Address = "192.0.2.5/24 " });
            Assert.False(form.Review!.Changed);
            Assert.False(submission.CanSubmit(form));
        }
        foreach (var port in new[] { "+1", "0", "65536", "1 2" })
        {
            var invalid = Planned(initial) with { Listen = port };
            Assert.Equal(MeshFormProblem.Listen, invalid.Validate(out _, keepSecret: true));
            Assert.False(submission.CanSubmit(invalid));
        }
        var changed = Reviewed(initial with { Listen = " 65535 " });
        Assert.True(submission.CanSubmit(changed));
        var portOnly = MeshControl.Edit(initial.Name, changed);
        Assert.Equal("65535", portOnly.GetProperty("listen").GetString());
        Assert.Equal(new[] { "network", "listen" }, portOnly.EnumerateObject().Select(item => item.Name));
        var modeOnly = MeshControl.Edit(initial.Name, Reviewed(initial with { Standard = true }));
        Assert.True(modeOnly.GetProperty("standard").GetBoolean());
        Assert.Equal(new[] { "network", "standard" }, modeOnly.EnumerateObject().Select(item => item.Name));
        foreach (var port in new[] { "", initial.Listen })
        {
            var moved = Reviewed(initial with { Address = "192.0.2.6/24", Listen = port });
            Assert.True(submission.CanSubmit(moved));
            var addressOnly = MeshControl.Edit(initial.Name, moved);
            Assert.Equal(moved.Address, addressOnly.GetProperty("address").GetString());
            // The address and the range are one plan: the range goes with the address, blank when it is cleared.
            Assert.Equal(new[] { "network", "address", "range" }, addressOnly.EnumerateObject().Select(item => item.Name));
            Assert.Equal("", addressOnly.GetProperty("range").GetString());
        }
        foreach (var json in new[] { "{}", """{"listen":null}""" })
        {
            var hidden = MeshNetworkForm.Prefill(JsonSerializer.Deserialize<JsonElement>(json));
            Assert.Null(hidden.Listen);
            Assert.False(MeshControl.Edit(initial.Name, hidden).TryGetProperty("listen", out _));
        }
    }

    [Theory]
    [InlineData("")]
    [InlineData("+3")]
    [InlineData("eth0")]
    [InlineData("4294967296")]
    [InlineData("3%4")]
    public void InvalidPeerScopesAreRejectedInBothForms(string scope)
    {
        var peer = $"udp://[2001:db8::1%{scope}]:11010";
        var form = MeshNetworkForm.Prefill(MeshDemo.EditForm) with { Peers = peer };
        Assert.Null(MeshNetworkForm.ReadPeer(peer));
        var answer = ReviewAnswer(MeshControl.Review(null, form));
        form = form with { Review = MeshFormReview.Read(answer) };
        Assert.Equal(MeshFormProblem.Peer, form.Validate(out var line, keepSecret: true));
        Assert.Equal(peer, line);
    }

    [Fact]
    public async Task ScopedPeersAreCheckedWithoutTheSecretAndRefusalUnlocksTheEditor()
    {
        var initial = MeshNetworkForm.Prefill(MeshDemo.EditForm);
        var submission = new MeshNetworkSubmission(initial);
        var sample = Assert.Single(Cases("view.mesh_peer_lines"));
        var form = initial with { Peers = sample.GetProperty("answer").GetString()! };
        var answer = ReviewAnswer(MeshControl.Review(initial, form));
        form = form with { Review = MeshFormReview.Read(answer) };
        var checkedPeers = new TaskCompletionSource<JsonElement>(TaskCreationOptions.RunContinuationsAsynchronously);
        var saving = new TaskCompletionSource<string?>(TaskCreationOptions.RunContinuationsAsynchronously);
        var sent = new TaskCompletionSource<MeshNetworkForm>(TaskCreationOptions.RunContinuationsAsynchronously);
        var busy = new List<bool>();
        var pending = submission.SendAsync(form, args =>
        {
            Assert.True(JsonElement.DeepEquals(answer, ReviewAnswer(args)));
            Assert.Equal("2001:db8::2%0003", answer.GetProperty("peers")[2].GetProperty("server").GetString());
            return checkedPeers.Task;
        }, args => Task.FromResult(PlanAnswer(args)), value =>
        {
            sent.SetResult(value);
            return saving.Task;
        }, busy.Add);
        Assert.True(submission.Pending);
        Assert.False(submission.CanSubmit(form));
        checkedPeers.SetResult(answer);
        Assert.Equal(Planned(form), await sent.Task.WaitAsync(TimeSpan.FromSeconds(5)));
        Assert.True(submission.Pending);
        Assert.False(submission.CanSubmit(form));
        saving.SetResult("not_allowed");
        Assert.Equal("not_allowed", await pending);
        Assert.False(submission.ReviewFailed);
        Assert.False(submission.Pending);
        Assert.True(submission.CanSubmit(Planned(form)));
        Assert.Equal(new[] { true, false }, busy);
    }

    [Theory]
    [InlineData(null)]
    [InlineData("null")]
    [InlineData("[]")]
    [InlineData("false")]
    public async Task SharedPeerRefusalNeverReachesSave(string? response)
    {
        var initial = MeshNetworkForm.Prefill(MeshDemo.EditForm);
        var form = initial with { Peers = "udp://[2001:db8::1%3]:11010" };
        var submission = new MeshNetworkSubmission(initial);
        Task<JsonElement> Check(JsonElement _) =>
            Task.FromResult(response is null ? default : JsonSerializer.Deserialize<JsonElement>(response));
        Task<JsonElement> NoPlan(JsonElement _) => throw new Xunit.Sdk.XunitException("the address is asked about after the review");
        var error = await Assert.ThrowsAsync<JsonException>(() => submission.CheckAsync(form, Check, NoPlan));
        Assert.True(CoreCompat.Incompatible(error));
        Assert.True(submission.IsDirty(form));
        Assert.False(submission.IsDirty(initial));
        Assert.False(submission.CanSubmit(form));
        var result = await submission.SendAsync(form, Check, NoPlan,
            _ => throw new Xunit.Sdk.XunitException("unexpected save"), _ => { });
        Assert.Equal("unsupported", result);
        Assert.True(submission.ReviewFailed);
        Assert.False(submission.Pending);
    }

    [Fact]
    public async Task MissingReviewServiceKeepsTheAddressEditForRetry()
    {
        var initial = MeshNetworkForm.Prefill(MeshDemo.EditForm);
        var form = initial with { Address = "192.0.2.6/24" };
        var submission = new MeshNetworkSubmission(initial);
        var result = await submission.SendAsync(form,
            _ => Task.FromException<JsonElement>(new IOException()),
            args => Task.FromResult(PlanAnswer(args)),
            _ => throw new Xunit.Sdk.XunitException("unexpected save"), _ => { });
        Assert.Equal("other", result);
        Assert.True(submission.IsDirty(form));
        Assert.True(submission.ReviewFailed);
        Assert.False(submission.Pending);

        Task<JsonElement> Check(JsonElement args) => Task.FromResult(ReviewAnswer(args));
        Task<JsonElement> Plan(JsonElement args) => Task.FromResult(PlanAnswer(args));
        var reviewed = await submission.CheckAsync(form, Check, Plan);
        Assert.True(submission.CanSubmit(reviewed));
        Assert.Null(await submission.SendAsync(form, Check, Plan, value =>
        {
            Assert.Equal(form.Address, value.Address);
            Assert.Empty(value.Secret);
            return Task.FromResult<string?>(null);
        }, _ => { }));
        Assert.False(submission.ReviewFailed);
    }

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
            var unreachable = sample.GetProperty("args").TryGetProperty("unreachable", out var down) && down.GetBoolean();
            Assert.Equal(sample.GetProperty("answer").GetString(), MeshText.ToneName(milliseconds, unreachable));
        }
        Assert.Equal(MeshTone.Good, MeshText.LatencyTone(119));
        Assert.Equal(MeshTone.Warning, MeshText.LatencyTone(120));
        Assert.Equal(MeshTone.Danger, MeshText.LatencyTone(250));
        Assert.Equal(MeshTone.Neutral, MeshText.LatencyTone(null));
        Assert.Equal(MeshTone.Neutral, MeshText.LatencyTone(null, unreachable: true));
    }

    [Fact]
    public void AnOnlineMemberWithNoMeasuredLatencyIsADashNotATimeout()
    {
        // A relayed member is not probed by the kernel: no value is 「—」 in label 3 (N13), and 超时 is for the unreachable.
        var relayed = new MeshRow("m-2", "ams-gw", false, "gateway", "online", null, null, "relay", 1, null, null, "none", null, 0, [], 0, false, []);
        var shown = MeshShown.Row(English, relayed);
        Assert.Equal(MeshShown.Unknown, shown.Latency);
        Assert.Equal(MeshTone.Neutral, shown.LatencyTone);
        Assert.Equal("Timed out", MeshText.Latency(English, null, unreachable: true));
        Assert.Equal(MeshShown.Unknown, MeshText.Latency(English, null, unreachable: false));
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
        Assert.Equal(["Endpoint"], own.Tags.Select(tag => tag.Text));
        // This device is named by its connection column alone, not after the name: the connection and the latency do not apply to it.
        Assert.Equal("This device", own.Connection);
        Assert.Equal(MeshShown.Unknown, own.Latency);
        Assert.True(own.Self);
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
        // This device is named once, in the connection column, and not after its name.
        Assert.DoesNotContain("本机", groups[0].Rows[0].Tags.Select(tag => tag.Text));
        Assert.Equal("本机", groups[0].Rows[0].Connection);
    }

    [Fact]
    public void WhileAPressIsCarriedOutTheHeaderShowsTheWantedStateAndSaysWhatIsUnderWay()
    {
        var answers = Regions();
        // Joined in the answers; the press asked to leave: the switch reads Off at once and the line says so.
        var leaving = MeshShown.Show(English, MeshLink.Connected, false, answers, false, new MeshQuery(), null, pressing: false).Header!;
        Assert.False(leaving.Joined);
        Assert.Equal(English["mesh.state.leaving"], leaving.Status);
        Assert.Equal(MeshTone.Info, leaving.StatusTone);
        Assert.Equal("正在退出…", MeshShown.Show(Chinese, MeshLink.Connected, false, answers, false, new MeshQuery(), null, pressing: false).Header!.Status);
        var joining = MeshShown.Show(English, MeshLink.Connected, false, answers, false, new MeshQuery(), null, pressing: true).Header!;
        Assert.True(joining.Joined);
        Assert.Equal(English["mesh.state.joining"], joining.Status);
        // No press: what the core says.
        Assert.Equal("Joined · 4/4 online", Network(English, answers).Header!.Status);
        Assert.Equal(English["mesh.failure.leave_unconfirmed"], MeshText.Failure(English, "leave_unconfirmed"));
        Assert.Equal(English["mesh.failure.join_unconfirmed"], MeshText.Failure(English, "join_unconfirmed"));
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
        Assert.Equal("Relayed (hops: 2)", shown.Connection);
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

    // The core's placeholder while no engine runs: the saved network, "joining", nothing else.
    private static MeshAnswers Offline() => new(
        MeshStatus.Read(JsonDocument.Parse("""{"network": {"id": "home", "name": "home", "state": "joining", "security": "standard", "engineRunning": false}}""").RootElement),
        MeshEntry.Read(JsonDocument.Parse("""{"available": true}""").RootElement),
        MeshMembers.Read(JsonDocument.Parse("{}").RootElement),
        []);

    [Fact]
    public void UnencryptedNetworksShowTheReasonEditingIsUnavailable()
    {
        using var snapshot = JsonDocument.Parse("""
            {"network":{"id":"orchard","state":"joined","security":"none","canEdit":false,"editRefusal":"edit_unencrypted"}}
            """);
        var answers = Offline() with { Status = MeshStatus.Read(snapshot.RootElement) };
        Assert.False(answers.Status.Network!.CanEdit);
        foreach (var strings in new[] { English, Chinese, Traditional })
        {
            var shown = Network(strings, answers);
            Assert.Equal(strings["mesh.security.none"], shown.Header!.Security);
            Assert.Equal(strings["mesh.failure.edit_unencrypted"], Assert.Single(shown.Notices).Text);
        }
    }

    [Fact]
    public void APausedLocalProxyShowsItsOwnNoticeAndNotTheOfflineOne()
    {
        var paused = Offline() with { Notices = [new MeshNotice("mesh.notice.paused_local_proxy", "failure:paused_local_proxy", [], null, false)] };
        var shown = Network(English, paused);
        Assert.False(shown.Members!.Loading);
        Assert.Equal("failure:paused_local_proxy", Assert.Single(shown.Notices).Key);
        Assert.DoesNotContain(shown.Notices, notice => notice.Key == "mesh.offline");
    }

    [Fact]
    public void ThePlaceholderWithNoEngineIsNotLoadingAndSaysSo()
    {
        var answers = Offline();
        Assert.False(answers.Status.Network!.EngineRunning);
        foreach (var strings in new[] { English, Chinese, Traditional })
        {
            var shown = Network(strings, answers);
            Assert.False(shown.Members!.Loading);
            Assert.Equal(strings["mesh.members.offline"], shown.Members.Empty);
            Assert.Equal(strings["mesh.state.offline"], shown.Header!.Status);
            Assert.Equal(MeshTone.Neutral, shown.Header.StatusTone);
            Assert.Equal(strings["mesh.offline"], Assert.Single(shown.Notices).Text);
        }
        Assert.Equal("组网尚未运行，启动后会自动加入网络。", Network(Chinese, answers).Notices[0].Text);
        // A live answer that is still joining keeps the skeleton and has no such notice.
        var joining = Answers("\"oc\"") with { Status = MeshStatus.Read(JsonDocument.Parse("""{"network": {"id": "home", "state": "joining"}}""").RootElement) };
        var live = Network(English, joining with { Members = MeshMembers.Read(JsonDocument.Parse("{}").RootElement) });
        Assert.True(live.Members!.Loading);
        Assert.DoesNotContain(live.Notices, notice => notice.Key == "mesh.offline");
    }

    [Fact]
    public void TheSettingsOfThePlaceholderAreMarkedOffline()
    {
        var offline = MeshSettings.Read(JsonDocument.Parse("""{"network": {"id": "home", "state": "joining", "engineRunning": false}}""").RootElement)!;
        Assert.False(offline.EngineRunning);
        Assert.Null(offline.DnsEnabled);
        Assert.Null(offline.Policy);
        Assert.True(MeshSettings.Read(JsonDocument.Parse("""{"network": {"id": "home", "dnsEnabled": true}}""").RootElement)!.EngineRunning);
        // Values left in a placeholder are not offered as settings while no engine runs.
        var stale = MeshSettings.Read(JsonDocument.Parse("""{"network": {"id": "home", "dnsEnabled": true, "routingPolicy": "hops", "engineRunning": false}}""").RootElement)!;
        Assert.Null(stale.DnsEnabled);
        Assert.Null(stale.Policy);
        Assert.Equal("组网运行后才能修改网络设置。", Chinese["mesh.settings.offline"]);
        Assert.NotEqual(Chinese["mesh.failure.unsupported"], Chinese["mesh.settings.offline"]);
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
        Assert.Equal("par-pc", status.Self!.Name);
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
        Assert.Equal("Demo data, not a real network.", shown.Demo);
        Assert.Equal("演示数据，不是真实网络。", MeshShown.Show(Chinese, MeshLink.Connected, true, Regions(), false, new MeshQuery(), null).Demo);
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

    // W2: subnets, paths and the details of a member or a subnet.

    // The shared answer of the subnets view whose snapshot or answer holds the marker.
    private static MeshSubnets Subnets(string marker) =>
        MeshSubnets.Read(Cases("view.mesh_subnets").First(sample => sample.GetProperty("answer").GetRawText().Contains(marker)).GetProperty("answer"));

    [Fact]
    public void EverySampleListOfSubnetsIsReadAndShownInEveryLanguage()
    {
        var cases = Cases("view.mesh_subnets");
        Assert.True(cases.Count >= 5, "the subnet samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var read = MeshSubnets.Read(answer);
            Assert.Equal(answer.GetProperty("rows").GetArrayLength(), read.Rows.Count);
            Assert.Equal(answer.GetProperty("refused").GetInt64(), read.Refused);
            foreach (var strings in new[] { English, Chinese, Traditional })
            {
                var shown = MeshSubnetsShown.From(strings, read, new MeshQuery());
                Assert.Equal(read.Rows.Count, shown.Rows.Count);
                foreach (var row in shown.Rows)
                {
                    Assert.False(string.IsNullOrWhiteSpace(row.Display));
                    Assert.False(string.IsNullOrWhiteSpace(row.Advertiser));
                    Assert.False(string.IsNullOrWhiteSpace(row.Region));
                    Assert.False(string.IsNullOrWhiteSpace(row.Latency));
                    Assert.All(row.Marks, mark => Assert.False(string.IsNullOrWhiteSpace(mark)));
                    Assert.All(row.Children, child => Assert.False(string.IsNullOrWhiteSpace(child.Name)));
                    Assert.True(row.Visible <= MeshShown.FoldedChildren);
                }
            }
        }
    }

    [Fact]
    public void TheTypeOfASubnetIsTextAndAHostGroupCountsItsVirtualMachines()
    {
        var rows = MeshSubnetsShown.From(English, Subnets("host_group"), new MeshQuery()).Rows;
        Assert.Equal(["10.127.3.0/24", "100.101.2.3", "192.168.50.0/24", "10.151.0.0/16", "10.152.0.0/16"], rows.Select(row => row.Display));
        Assert.Equal(["Host group · 2", "External network", "Summary", "Summary"], rows.Where(row => row.Type is not null).Select(row => row.Type));
        // A LAN subnet has no type: the cell holds the unknown mark and says "not applicable" to assistive technology.
        Assert.Null(rows[2].Type);

        var chinese = MeshSubnetsShown.From(Chinese, Subnets("host_group"), new MeshQuery()).Rows;
        Assert.Equal(["宿主组 · 2", "外部网络", "汇总", "汇总"], chinese.Where(row => row.Type is not null).Select(row => row.Type));
        Assert.Equal("宿主組 · 2", MeshSubnetsShown.From(Traditional, Subnets("host_group"), new MeshQuery()).Rows[0].Type);

        // A host group with no virtual machine listed is a host group still.
        var empty = new MeshSubnetRow("10.1.0.0/24", "10.1.0.0/24", "host_group", null, null, false, null, [], "eu", null, [], [], null, null, "ok", "mesh", [], []);
        Assert.Equal("Host group", MeshSubnetsShown.TypeText(English, empty));
    }

    [Fact]
    public void ASubnetRowSaysWhoAdvertisesItWhereItIsAndHowFast()
    {
        var rows = MeshSubnetsShown.From(English, Subnets("host_group"), new MeshQuery()).Rows;
        var group = rows[0];
        Assert.Equal("lon-host", group.Advertiser);
        Assert.Equal("Europe", group.Region);
        // Not answering is said in words, and has no colour of its own.
        Assert.Equal("Timed out", group.Latency);
        Assert.Equal(MeshTone.Neutral, group.LatencyTone);

        var external = rows[1];
        Assert.Equal("nas", external.Label);
        Assert.Equal("35", external.Latency);
        Assert.Equal(MeshTone.Good, external.LatencyTone);

        Assert.Equal("190", rows[3].Latency);
        Assert.Equal(MeshTone.Warning, rows[3].LatencyTone);
        Assert.Equal("Asia Pacific", rows[3].Region);
        Assert.Equal("Mainland China", rows[4].Region);
        Assert.Equal("Timed out", rows[4].Latency);
    }

    [Fact]
    public void AHostGroupUnfoldsIntoItsVirtualMachines()
    {
        var group = MeshSubnetsShown.From(English, Subnets("host_group"), new MeshQuery()).Rows[0];
        Assert.Equal(["build-1", "db-1"], group.Children.Select(child => child.Name));
        Assert.All(group.Children, child => Assert.Equal("vm", child.Kind));
        Assert.Equal("build-1.eu.mesh.internal", group.Children[0].Detail);
        Assert.Equal(2, group.Visible);
        Assert.Null(group.Remaining);

        // Other rows have nothing to unfold.
        var rest = MeshSubnetsShown.From(English, Subnets("host_group"), new MeshQuery()).Rows.Skip(1);
        Assert.All(rest, row => Assert.Empty(row.Children));
    }

    [Fact]
    public void MoreThanFiveChildrenAreFoldedIntoAMoreLine()
    {
        var machines = Enumerable.Range(1, 7).Select(number => new MeshVm("vm-" + number, "10.127.3." + (number + 1), null)).ToList();
        var row = new MeshSubnetRow("10.127.3.0/24", "10.127.3.0/24", "host_group", null, "lon-host", false, null, machines, "eu", "lon-host", [], [], 9, "fast", "ok", "mesh", [], []);
        var shown = MeshSubnetsShown.Row(English, row);
        Assert.Equal(7, shown.Children.Count);
        Assert.Equal(5, shown.Visible);
        Assert.Equal("2 more", shown.Remaining);
        Assert.Equal("Host group · 7", shown.Type);
        Assert.Equal("10.127.3.2", shown.Children[0].Detail);
        Assert.Equal("另 2 项", MeshSubnetsShown.Row(Chinese, row).Remaining);
    }

    [Fact]
    public void ASubnetKeptLocalForAnotherAdaptersRouteNamesTheAdapterAndTheRoute()
    {
        var answer = JsonDocument.Parse("""
            {"rows": [{"cidr": "100.64.5.0/24", "display": "100.64.5.0/24", "kind": "lan", "state": "ok", "route": "local",
              "marks": ["foreign_overlap"], "advertisers": [], "vms": [], "path": [], "overlaps": [],
              "overlapSource": {"kind": "route", "interface": "Tailscale", "prefix": "100.64.0.0/10"}},
             {"cidr": "10.100.0.0/24", "display": "10.100.0.0/24", "kind": "lan", "state": "ok", "route": "mesh",
              "marks": [], "advertisers": [], "vms": [], "path": [], "overlaps": []}], "refused": 0}
            """).RootElement;
        var read = MeshSubnets.Read(answer);
        Assert.Equal(new MeshOverlapSource("route", "Tailscale", "100.64.0.0/10"), read.Rows[0].OverlapSource);
        Assert.Null(read.Rows[1].OverlapSource);
        var rows = MeshSubnetsShown.From(Chinese, read, new MeshQuery()).Rows;
        Assert.Equal(["与其他组网软件重叠"], rows[0].Marks);
        Assert.Equal("与网卡 Tailscale 的路由 100.64.0.0/10 重叠，保留本地，未经组网转发", rows[0].Children[^1].Name);
        Assert.Empty(rows[1].Children);
        Assert.Equal(
            "与网卡 WLAN 的网段 100.65.0.0/16 重叠，保留本地，未经组网转发",
            MeshSubnetsShown.OverlapSourceText(Chinese, new MeshOverlapSource("interface_address", "WLAN", "100.65.0.0/16")));
    }

    [Fact]
    public void MarksAreSaidAsTextAndOtherAdvertisersAreListed()
    {
        var rows = MeshSubnetsShown.From(English, Subnets("multi_source"), new MeshQuery()).Rows;
        var multi = rows[0];
        Assert.Equal(["Multiple sources"], multi.Marks);
        Assert.Equal(["ams-gw", "fra-border"], multi.Children.Select(child => child.Name));
        Assert.Equal(["In use", "Standby"], multi.Children.Select(child => child.Detail));

        var overlap = rows[1];
        Assert.Equal(["Overlap", "Overlaps this device's network"], overlap.Marks);
        Assert.Equal("Overlaps 192.168.0.0/16", Assert.Single(overlap.Children).Name);

        var refused = rows[2];
        Assert.Equal(["Refused"], refused.Marks);
        // A refused range was never measured: the cell holds the unknown mark, which says "not applicable" to assistive technology.
        Assert.Equal(MeshShown.Unknown, refused.Latency);
        Assert.Equal(MeshTone.Neutral, refused.LatencyTone);
        Assert.Equal("Not applicable", English["mesh.not_applicable"]);
        Assert.Equal("不适用", Chinese["mesh.not_applicable"]);

        Assert.Equal(["多源"], MeshSubnetsShown.From(Chinese, Subnets("multi_source"), new MeshQuery()).Rows[0].Marks);
    }

    [Fact]
    public void RefusedRangesAreCountedAndAnEmptyListSaysWhy()
    {
        var shown = MeshSubnetsShown.From(English, MeshSubnets.Read(Cases("view.mesh_subnets").First(sample => sample.GetProperty("answer").GetProperty("refused").GetInt64() == 1).GetProperty("answer")), new MeshQuery());
        Assert.Equal("Public ranges refused: 1. No routes installed.", shown.Refused);
        Assert.Null(shown.Empty);

        var nothing = new MeshSubnets([], 0);
        Assert.Equal("No subnets", MeshSubnetsShown.From(English, nothing, new MeshQuery()).Empty);
        Assert.Equal("无匹配的子网", MeshSubnetsShown.From(Chinese, nothing, new MeshQuery(Search: "10.9")).Empty);
        Assert.Null(MeshSubnetsShown.From(English, nothing, new MeshQuery()).Refused);
    }

    [Fact]
    public void TheSubnetsAreAskedWithTheSnapshotAndTheSearch()
    {
        var sample = Cases("view.mesh_subnets").First(HasStatus);
        var args = MeshSubnets.Args(Status(sample), "10.1");
        Assert.Equal("10.1", args.GetProperty("query").GetString());
        // The text of the snapshot depends on how the sample file is laid out, so the two are compared as JSON.
        Assert.True(JsonNode.DeepEquals(JsonNode.Parse(Status(sample).GetRawText()), JsonNode.Parse(args.GetProperty("status").GetRawText())));
        Assert.Equal("view.mesh_subnets", MeshSubnets.Command);
        Assert.Equal("view.mesh_paths", MeshPaths.Command);
    }

    [Fact]
    public void EverySampleOfThePathsIsReadAndShownInEveryLanguage()
    {
        var cases = Cases("view.mesh_paths");
        Assert.True(cases.Count >= 2, "the path samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var read = MeshPaths.Read(answer);
            Assert.Equal(answer.GetProperty("links").ValueKind == JsonValueKind.Array, read.Links is not null);
            Assert.Equal(answer.GetProperty("custom").ValueKind == JsonValueKind.Array, read.Custom is not null);
            foreach (var strings in new[] { English, Chinese, Traditional })
            {
                var shown = MeshPathsShown.From(strings, read);
                Assert.False(string.IsNullOrWhiteSpace(shown.Policy));
                Assert.All(shown.Links, link => Assert.False(string.IsNullOrWhiteSpace(link.Title)));
                Assert.All(shown.Custom, path => Assert.False(string.IsNullOrWhiteSpace(path.Target)));
            }
        }
    }

    [Fact]
    public void TheCrossRegionLinksAndTheCustomPathsAreSaidInWords()
    {
        var sample = Cases("view.mesh_paths").First(candidate => candidate.GetProperty("answer").GetProperty("links").ValueKind == JsonValueKind.Array);
        var read = MeshPaths.Read(sample.GetProperty("answer"));
        var shown = MeshPathsShown.From(English, read);
        Assert.Equal("Lowest latency", shown.Policy);

        var link = Assert.Single(shown.Links);
        Assert.Equal("Europe to Mainland China", link.Title);
        Assert.Equal("Detoured", link.State);
        Assert.Equal(MeshTone.Warning, link.StateTone);
        Assert.Equal("Via Asia Pacific", link.Via);
        Assert.Equal("fra-border", link.Borders);
        Assert.Equal("210", link.Latency);
        Assert.Equal(MeshTone.Warning, link.LatencyTone);
        Assert.Equal("12%", link.Loss);
        Assert.Null(shown.LinksEmpty);

        var path = Assert.Single(shown.Custom);
        Assert.Equal("192.168.20.0/24", path.Target);
        Assert.True(path.Mono);
        Assert.Equal("Advertised by ams-gw", path.Detail);
        Assert.Equal("sha-host", path.Via);
        Assert.Equal("Fallen back", path.State);
        Assert.Equal(MeshTone.Warning, path.StateTone);
        Assert.Equal("sha-host unreachable", path.Problem);

        var chinese = MeshPathsShown.From(Chinese, read);
        Assert.Equal("延迟最低", chinese.Policy);
        Assert.Equal("欧洲至中国大陆", chinese.Links[0].Title);
        Assert.Equal("已绕行", chinese.Links[0].State);
        Assert.Equal("经亚太", chinese.Links[0].Via);
        Assert.Equal("由 ams-gw 通告", chinese.Custom[0].Detail);
        Assert.Equal("已回落", chinese.Custom[0].State);
        Assert.Equal("sha-host 不可达", chinese.Custom[0].Problem);
    }

    [Fact]
    public void TheCustomPathsAreEditableOnlyWhenTheEngineRunsMeshSetPaths()
    {
        var sample = Cases("view.mesh_paths").First(candidate => candidate.GetProperty("answer").GetProperty("custom").ValueKind == JsonValueKind.Array);
        var paths = MeshPaths.Read(sample.GetProperty("answer"));
        var answers = Regions() with { Paths = paths };
        var none = new MeshRegion("eu", null, null, [], false, false);
        var listed = none with { CanEditPaths = true };
        // No region answer, and a kernel 0.4 reply (no mesh_commands): read-only.
        Assert.False(Network(English, answers).Paths!.CanEdit);
        Assert.False(Network(English, answers with { Region = none }).Paths!.CanEdit);
        Assert.True(Network(English, answers with { Region = listed }).Paths!.CanEdit);
    }

    [Fact]
    public void WithoutLinksOrCustomPathsEachSectionSaysSo()
    {
        var sample = Cases("view.mesh_paths").First(candidate => candidate.GetProperty("answer").GetProperty("links").ValueKind != JsonValueKind.Array);
        var shown = MeshPathsShown.From(English, MeshPaths.Read(sample.GetProperty("answer")));
        Assert.Equal("Fewest hops", shown.Policy);
        Assert.Empty(shown.Links);
        Assert.Empty(shown.Custom);
        Assert.Equal("No cross-region links", shown.LinksEmpty);
        Assert.Equal("No custom paths", shown.CustomEmpty);
        Assert.Equal("暂无跨区链路", MeshPathsShown.From(Chinese, MeshPaths.Read(sample.GetProperty("answer"))).LinksEmpty);
        Assert.Equal("跳数最低", MeshPathsShown.PolicyText(Chinese, "hops"));
    }

    [Fact]
    public void ALinkThatIsDownAndOneWithNoLossFigureAreShownPlainly()
    {
        var read = MeshPaths.Read(JsonDocument.Parse("""
            {"policy": "latency",
             "links": [{"from": "eu", "to": "cn", "via": null, "borders": [], "latencyMs": null, "tone": "timeout", "loss": null, "state": "down"}],
             "custom": []}
            """).RootElement);
        var link = Assert.Single(MeshPathsShown.From(English, read).Links);
        Assert.Equal("Down", link.State);
        Assert.Equal(MeshTone.Danger, link.StateTone);
        Assert.Null(link.Via);
        Assert.Equal(MeshShown.Unknown, link.Borders);
        Assert.Equal(MeshShown.Unknown, link.Latency);
        Assert.Equal(MeshTone.Neutral, link.LatencyTone);
        Assert.Equal(MeshShown.Unknown, link.Loss);
        Assert.Equal("No custom paths", MeshPathsShown.From(English, read).CustomEmpty);
    }

    [Theory]
    [InlineData(""" "deviceManaged": true, """, true)]
    [InlineData(""" "deviceManaged": false, """, false)]
    [InlineData("", false)]
    [InlineData(""" "deviceManaged": "true", """, false)]
    public void ADeviceManagedNetworkShowsItsPathsReadOnlyWithOneNote(string field, bool managed)
    {
        var read = MeshPaths.Read(JsonDocument.Parse("{" + field + """ "policy": "hops", "links": null, "custom": null}""").RootElement);
        Assert.Equal(managed, read.DeviceManaged);
        var shown = MeshPathsShown.From(Chinese, read);
        Assert.Equal(managed, shown.ReadOnly);
        Assert.Equal(managed ? "此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。" : null, shown.ManagedNote);
        Assert.Equal("跳数最低", shown.Policy);
        // The refused change reads as the same sentence.
        Assert.Equal(English["mesh.paths.managed"], MeshText.Failure(English, "managed_owner_conflict"));
        Assert.Equal(managed, MeshSettings.Read(JsonDocument.Parse("{\"network\": {\"id\": \"x\"" + (managed ? ", \"deviceManaged\": true" : "") + "}}").RootElement)!.DeviceManaged);
    }

    [Theory]
    [InlineData(""" "notSaved": true, """, true, false)]
    [InlineData(""" "notSaved": false, """, false, false)]
    [InlineData("", false, false)]
    [InlineData(""" "notSaved": "true", """, false, false)]
    [InlineData(""" "deviceManaged": true, "notSaved": true, """, true, true)]
    public void ANetworkThatIsNotSavedShowsItsPathsReadOnlyWithItsOwnNote(string field, bool notSaved, bool managed)
    {
        var read = MeshPaths.Read(JsonDocument.Parse("{" + field + """ "policy": "hops", "links": null, "custom": null}""").RootElement);
        Assert.Equal(notSaved, read.NotSaved);
        var shown = MeshPathsShown.From(Chinese, read);
        Assert.Equal(notSaved || managed, shown.ReadOnly);
        var note = managed ? "此网络由设备配置管理，选路策略与自定义路径只能在管理端修改。"
            : notSaved ? "此网络来自配置文件，选路策略与自定义路径需在配置文件中修改。" : null;
        Assert.Equal(note, shown.ManagedNote);
        var settings = MeshSettings.Read(JsonDocument.Parse("{\"network\": {\"id\": \"x\"" + (notSaved ? ", \"savedHere\": false" : ", \"savedHere\": true") + "}}").RootElement)!;
        Assert.Equal(notSaved, settings.NotSaved);
    }

    [Fact]
    public void TheDemoVariantWithPathsHasLinksAndCustomPaths()
    {
        Assert.Contains("paths", MeshDemo.Variants);
        Assert.Equal("paths", Launch.Parse(["--demo-mesh", "--mesh-variant", "paths"]).MeshVariant);
        var plain = MeshDemo.Status(English, null);
        Assert.Equal(0, plain.GetProperty("links").GetArrayLength());
        Assert.False(plain.TryGetProperty("paths", out _));
        var demo = MeshDemo.Status(English, "paths");
        Assert.Equal(2, demo.GetProperty("links").GetArrayLength());
        Assert.Equal(4, demo.GetProperty("paths").GetArrayLength());
        Assert.True(MeshStatus.Read(demo).Available);
        // The other variants are still the ones of the Apple clients.
        Assert.Equal("pending", MeshDemo.Status(English, "pending").GetProperty("self").GetProperty("regionState").GetString());
    }

    [Fact]
    public void TheBidirectionalDemoVariantHasTwoPathsAndTwoGrantsOfVerifiedMembers()
    {
        Assert.Contains("bidirectional", MeshDemo.Variants);
        Assert.Equal("bidirectional", Launch.Parse(["--demo-mesh", "--mesh-variant", "bidirectional"]).MeshVariant);
        var demo = MeshDemo.Status(English, "bidirectional");
        var paths = demo.GetProperty("paths").EnumerateArray().ToArray();
        Assert.Equal(2, paths.Length);
        Assert.All(paths, path => Assert.True(path.GetProperty("bidirectional").GetBoolean()));
        Assert.Equal("active", paths[0].GetProperty("state").GetString());
        Assert.Equal("fallback", paths[1].GetProperty("state").GetString());
        Assert.Equal("bidirectional_unavailable", paths[1].GetProperty("reason").GetString());
        var waypoint = demo.GetProperty("network").GetProperty("waypoint");
        Assert.True(waypoint.GetProperty("enabled").GetBoolean());
        var keys = demo.GetProperty("members").EnumerateArray()
            .Select(member => member.TryGetProperty("authenticatedStaticKey", out var key) ? key.GetString() : null)
            .OfType<string>().ToArray();
        Assert.Equal(2, keys.Length);
        Assert.All(waypoint.GetProperty("grants").EnumerateArray(), grant => Assert.Contains(grant.GetProperty("memberKey").GetString(), keys));
        // The other variants keep their snapshot.
        Assert.False(MeshDemo.Status(English, "paths").GetProperty("network").TryGetProperty("waypoint", out _));
    }

    [Fact]
    public void TheEmptyBidirectionalDemoVariantHasTheSettingAndNoGrant()
    {
        Assert.Contains("bidirectional-empty", MeshDemo.Variants);
        Assert.Equal("bidirectional-empty", Launch.Parse(["--demo-mesh", "--mesh-variant", "bidirectional-empty"]).MeshVariant);
        var demo = MeshDemo.Status(English, "bidirectional-empty");
        var waypoint = demo.GetProperty("network").GetProperty("waypoint");
        Assert.True(waypoint.GetProperty("enabled").GetBoolean());
        Assert.Equal(0, waypoint.GetProperty("grants").GetArrayLength());
        Assert.Equal(2, demo.GetProperty("members").EnumerateArray().Count(member => member.TryGetProperty("authenticatedStaticKey", out _)));
    }

    // A small snapshot and the list the shared layer would make of it, for the details of a member.
    private const string DetailSnapshot = """
        {"available": true,
         "network": {"id": "office", "name": "office", "state": "joined"},
         "self": {"id": "m-self", "name": "par-laptop", "role": "client", "address": "10.144.144.5/24", "domain": "par-laptop.eu.mesh.internal",
                  "region": "eu", "regionState": "auto", "regionBasis": {"border": "fra-border", "latencyMs": 12}},
         "members": [
           {"id": "m-1", "name": "fra-border", "region": "eu", "path": ["m-1"], "pathState": "auto"},
           {"id": "m-9", "name": "sha-host", "region": "cn", "path": ["m-1", "m-9"], "pathState": "fallback"}]}
        """;

    private const string DetailRows = """
        {"groupBy": "region", "groups": [{"key": "cn", "count": 1, "open": true, "rows": [
          {"id": "m-9", "name": "sha-host", "role": "host", "state": "online", "address": "10.144.144.9/24", "domain": "sha-host.cn.mesh.internal",
           "connection": "cross_region", "hops": 2, "transport": "udp", "latencyMs": 140, "tone": "medium",
           "children": [{"kind": "vm", "name": "build-1", "domain": "build-1.cn.mesh.internal"}, {"kind": "subnet", "name": "192.168.1.0/24"},
                        {"kind": "device", "name": "printer", "address": "192.168.1.9"}],
           "marks": ["unmanaged"]},
          {"id": "m-self", "name": "par-laptop", "self": true, "role": "client", "state": "online", "address": "10.144.144.5/24",
           "domain": "par-laptop.eu.mesh.internal", "connection": "self", "hops": 0}]}]}
        """;

    private static (MeshStatus Status, IReadOnlyList<MeshRow> Rows) DetailSample() =>
        (MeshStatus.Read(JsonDocument.Parse(DetailSnapshot).RootElement),
            MeshMembers.Read(JsonDocument.Parse(DetailRows).RootElement).Groups.SelectMany(group => group.Rows).ToList());

    private static MeshFact Fact(MeshDetailShown detail, string key) =>
        detail.Sections.SelectMany(section => section.Facts).First(fact => fact.Key == key);

    [Fact]
    public void TheDetailsOfAMemberNameItsAddressesItsRegionItsPathAndWhatItAdvertises()
    {
        var (status, rows) = DetailSample();
        var detail = MeshDetailShown.ForMember(English, rows[0], status);
        Assert.Equal("Member details", detail.Heading);
        Assert.Equal("sha-host", detail.Title);
        Assert.Equal("m-9", detail.Id);

        var state = Fact(detail, "state");
        Assert.Equal("Online", state.Value);
        Assert.Equal(MeshTone.Good, state.Dot);

        // The domain and the address can be copied; nothing else can.
        var domain = Fact(detail, "domain");
        Assert.Equal("sha-host.cn.mesh.internal", domain.Value);
        Assert.Equal("Copy internal domain name", domain.CopyLabel);
        var address = Fact(detail, "address");
        Assert.Equal("10.144.144.9/24", address.Value);
        Assert.Equal("Copy virtual address", address.CopyLabel);
        Assert.True(address.Mono);
        Assert.Equal(["domain", "address"], detail.Sections.SelectMany(section => section.Facts).Where(fact => fact.CopyLabel is not null).Select(fact => fact.Key));

        Assert.Equal("Host", Fact(detail, "role").Value);
        Assert.Equal("Mainland China", Fact(detail, "region").Value);
        // The mark of the shared layer is a line of its own.
        Assert.Equal("Address unmanaged", Fact(detail, "mark").Label);

        Assert.Equal("Cross-region (hops: 2)", Fact(detail, "connection").Value);
        Assert.Equal("Fallen back", Fact(detail, "path_state").Value);
        Assert.Equal("140", Fact(detail, "latency").Value);
        Assert.Equal(MeshTone.Warning, Fact(detail, "latency").Dot);

        var hops = detail.Sections.Single(section => section.Key == "hops");
        Assert.Equal(["Via", "Via"], hops.Facts.Select(fact => fact.Label));
        Assert.Equal(["fra-border · Europe", "sha-host · Mainland China · Cross-region link"], hops.Facts.Select(fact => fact.Value));
        Assert.Equal("Route selection", Fact(detail, "path_state").Label);

        Assert.Equal(["192.168.1.0/24"], detail.Sections.Single(section => section.Key == "subnets").Facts.Select(fact => fact.Label));
        var vm = Assert.Single(detail.Sections.Single(section => section.Key == "vms").Facts);
        Assert.Equal("build-1", vm.Label);
        Assert.Equal("build-1.cn.mesh.internal", vm.Value);
        var device = Assert.Single(detail.Sections.Single(section => section.Key == "devices").Facts);
        Assert.Equal("printer", device.Label);
        Assert.Equal("192.168.1.9", device.Value);
    }

    [Fact]
    public void TheDetailsOfThisDeviceGiveTheBasisOfItsRegionAndNoPath()
    {
        var (status, rows) = DetailSample();
        var detail = MeshDetailShown.ForMember(English, rows[1], status);
        Assert.Equal("Europe · Lowest latency to fra-border", Fact(detail, "region").Value);
        Assert.DoesNotContain(detail.Sections, section => section.Key is "path" or "hops");
        Assert.Equal("Endpoint", Fact(detail, "role").Value);
    }

    [Fact]
    public void TheDetailsOfAMemberReadInChinese()
    {
        var (status, rows) = DetailSample();
        var detail = MeshDetailShown.ForMember(Chinese, rows[0], status);
        Assert.Equal("成员详情", detail.Heading);
        Assert.Equal("在线", Fact(detail, "state").Value);
        Assert.Equal("内网域名", Fact(detail, "domain").Label);
        Assert.Equal("跨区 2 跳", Fact(detail, "connection").Value);
        Assert.Equal("已回落", Fact(detail, "path_state").Value);
        Assert.Equal("sha-host · 中国大陆 · 跨区链路", detail.Sections.Single(section => section.Key == "hops").Facts[1].Value);
        Assert.Equal("选路方式", Fact(detail, "path_state").Label);
        Assert.Equal("经过", detail.Sections.Single(section => section.Key == "hops").Facts[0].Label);
        Assert.Equal("当前路径", detail.Sections.Single(section => section.Key == "path").Title);
    }

    [Fact]
    public void AMemberThatCannotBeReachedIsSaidToBe()
    {
        var (status, rows) = DetailSample();
        var down = rows[0] with { State = "unreachable", Connection = "unreachable", LatencyMs = null, Tone = "timeout" };
        var detail = MeshDetailShown.ForMember(English, down, status);
        Assert.Equal("Unreachable", Fact(detail, "state").Value);
        Assert.Equal(MeshTone.Danger, Fact(detail, "state").Dot);
        Assert.Equal("Timed out", Fact(detail, "latency").Value);
        Assert.Equal(MeshTone.Neutral, Fact(detail, "latency").Dot);
        Assert.Equal("Unreachable", Fact(detail, "connection").Value);
    }

    [Fact]
    public void ThePathStatesAreNamed()
    {
        Assert.Equal("Automatic", MeshDetailShown.PathState(English, "auto"));
        Assert.Equal("Automatic", MeshDetailShown.PathState(English, null));
        Assert.Equal("Custom", MeshDetailShown.PathState(English, "custom"));
        Assert.Equal("Fallen back", MeshDetailShown.PathState(English, "fallback"));
        Assert.Equal("First hop only", MeshDetailShown.PathState(English, "first_hop_only"));
        Assert.Equal("仅首跳生效", MeshDetailShown.PathState(Chinese, "first_hop_only"));
    }

    [Fact]
    public void TheDetailsOfASubnetNameItsGatewayItsVirtualMachinesAndItsOverlaps()
    {
        var group = Subnets("host_group").Rows[0];
        var detail = MeshDetailShown.ForSubnet(English, group);
        Assert.Equal("Subnet details", detail.Heading);
        Assert.Equal("10.127.3.0/24", detail.Title);
        Assert.Equal("Host group · 2", Fact(detail, "type").Value);
        Assert.Equal("lon-host", Fact(detail, "advertiser").Value);
        Assert.Equal("lon-host", Fact(detail, "gateway").Value);
        Assert.Equal("Backup gateway configured", Fact(detail, "backup").Label);
        Assert.Null(Fact(detail, "backup").Value);
        Assert.Equal("Timed out", Fact(detail, "latency").Value);
        Assert.Equal(["build-1", "db-1"], detail.Sections.Single(section => section.Key == "vms").Facts.Select(fact => fact.Label));

        var external = MeshDetailShown.ForSubnet(English, Subnets("host_group").Rows[1]);
        Assert.Equal("nas", Fact(external, "label").Value);
        Assert.Equal("pve-home", Fact(external, "bridge").Value);
        Assert.Equal(["pve-home"], external.Sections.Single(section => section.Key == "hops").Facts.Select(fact => fact.Label));

        var overlapping = MeshDetailShown.ForSubnet(English, Subnets("multi_source").Rows[1]);
        Assert.Equal(["192.168.0.0/16"], overlapping.Sections.Single(section => section.Key == "overlaps").Facts.Select(fact => fact.Label));
        Assert.Equal(["Overlap", "Overlaps this device's network"], overlapping.Sections.SelectMany(section => section.Facts).Where(fact => fact.Key == "mark").Select(fact => fact.Label));
        var shared = MeshDetailShown.ForSubnet(English, Subnets("multi_source").Rows[0]);
        Assert.Equal(["In use", "Standby"], shared.Sections.Single(section => section.Key == "advertisers").Facts.Select(fact => fact.Value));
        Assert.Equal("子网详情", MeshDetailShown.ForSubnet(Chinese, group).Heading);
    }

    [Fact]
    public void TheShownPageCarriesTheSubnetsAndThePathsOfTheAnswers()
    {
        var plain = Network(English, Regions());
        Assert.Null(plain.Subnets);
        Assert.Null(plain.Paths);

        var answers = Regions() with { Subnets = Subnets("host_group"), Paths = MeshPaths.Read(Cases("view.mesh_paths")[0].GetProperty("answer")) };
        var shown = Network(English, answers);
        Assert.Equal(5, shown.Subnets!.Rows.Count);
        Assert.Equal("Lowest latency", shown.Paths!.Policy);
    }

    // The shared layer's own samples of view.address_plan: what the form sends, and what it reads back.
    [Fact]
    public void TheAddressPlanSamplesAreWhatTheFormSendsAndReads()
    {
        var samples = Cases("view.address_plan");
        Assert.NotEmpty(samples);
        foreach (var sample in samples)
        {
            var args = sample.GetProperty("args");
            bool? standard = args.TryGetProperty("standard", out var chosen) ? chosen.GetBoolean() : null;
            var form = new MeshNetworkForm("lab", "s", "a.example", args.GetProperty("address").GetString()!, standard)
            {
                Range = args.GetProperty("range").GetString()!,
            };
            // The two fields go trimmed; the mode only once it is chosen.
            var sent = JsonNode.Parse(args.GetRawText())!.AsObject();
            sent["address"] = form.Address.Trim();
            sent["range"] = form.Range.Trim();
            Assert.True(JsonElement.DeepEquals(MeshControl.Element(sent), MeshControl.Plan(form)), args.GetRawText());

            var answer = sample.GetProperty("answer");
            var plan = MeshAddressPlan.Read(answer);
            Assert.Equal(answer.GetProperty("mode").GetString(), plan.Mode);
            Assert.Equal(answer.GetProperty("hintId").GetString(), plan.HintId);
            Assert.Equal(answer.GetProperty("autoAddress").GetBoolean(), plan.AutoAddress);
            var judged = form with { Plan = plan };
            if (plan.Problem is { } problem)
            {
                var expected = problem switch
                {
                    "address_missing" => MeshFormProblem.AddressMissing,
                    "range" => MeshFormProblem.Range,
                    "range_with_address" => MeshFormProblem.RangeWithAddress,
                    "auto_needs_standard" => MeshFormProblem.AutoNeedsStandard,
                    _ => MeshFormProblem.Address,
                };
                Assert.Equal(expected, judged.Validate(out _));
                Assert.Null(judged.Config());
                continue;
            }
            Assert.Equal(standard is null ? MeshFormProblem.EncryptionMissing : null, judged.Validate(out _));
            if (standard is null)
            {
                continue;
            }
            var node = judged.Config()!.Value.GetProperty("node");
            Assert.Equal(plan.Address, node.TryGetProperty("address", out var address) ? address.GetString() : null);
            Assert.Equal(plan.Range, node.TryGetProperty("auto_network", out var range) ? range.GetString() : null);
        }
    }

    [Fact]
    public void TheAcquiringSamplesAreReadIntoTheBanner()
    {
        var samples = Cases("view.address_acquiring");
        Assert.NotEmpty(samples);
        foreach (var sample in samples)
        {
            var answer = sample.GetProperty("answer");
            var acquiring = MeshAcquiring.Read(answer);
            if (answer.ValueKind == JsonValueKind.Null)
            {
                Assert.Null(acquiring);
                continue;
            }
            foreach (var strings in new[] { English, Chinese, Traditional })
            {
                var shown = acquiring!.Shown(strings);
                var reason = answer.GetProperty("reasonId").GetString();
                Assert.Equal(reason is null ? strings["mesh.joining.assigning_address"] : strings["mesh.joining.assigning_address"] + "\n" + strings[reason], shown.Text);
                Assert.Equal(answer.GetProperty("action").GetString() == "network_settings", shown.Action is not null);
            }
        }
    }

    [Fact]
    public void AnAcquiringDeviceShowsTheBannerAfterTheOtherNoticesAndNotWhileOffline()
    {
        var acquiring = new MeshAcquiring("mesh.joining.assigning_address", "mesh.acquire.need_range", "network_settings");
        var answers = Regions() with { Acquiring = acquiring };
        foreach (var strings in new[] { English, Chinese, Traditional })
        {
            var banner = Assert.Single(Network(strings, answers).Notices, notice => notice.Key == "mesh.acquiring");
            Assert.Contains(strings["mesh.acquire.need_range"], banner.Text);
            Assert.Equal(strings["mesh.action.network_settings"], banner.ActionText);
        }
        Assert.DoesNotContain(Network(English, Regions()).Notices, notice => notice.Key == "mesh.acquiring");
        // No engine runs: the offline notice says so, and no reason is shown for an address nothing is looking for.
        Assert.DoesNotContain(Network(English, Offline() with { Acquiring = acquiring }).Notices, notice => notice.Key == "mesh.acquiring");
    }

    [Fact]
    public void TheAcquiringDemoVariantWaitsForARange()
    {
        Assert.Contains("acquiring", MeshDemo.Variants);
        var status = MeshStatus.Read(MeshDemo.Status(English, "acquiring"));
        Assert.Equal("joining", status.Network!.State);
        Assert.True(status.Network.CanEdit);
        Assert.Equal("need_range", status.Raw.GetProperty("self").GetProperty("addressAcquisition").GetProperty("reason").GetString());
        Assert.False(MeshDemo.Status(English, "joining").TryGetProperty("self", out _));
    }
}

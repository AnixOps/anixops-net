using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>The rules page without a window: the rule text and its edits, the rows and counts, the rule tester, rule sets, DNS and the
/// made-up answers of <c>--demo-rules</c>, in Chinese, Traditional Chinese and English. The same checks as the Linux window's
/// (apps/linux-native/src/rules.rs).</summary>
public sealed class RulesTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings[] Languages = [Strings.For(Strings.Chinese), Strings.For(Strings.TraditionalChinese), English];

    private static JsonElement Json(string json) => JsonDocument.Parse(json).RootElement.Clone();

    [Fact]
    public void AHostNameUpstreamWithFakeIpOnIsRefusedInTheInterfaceLanguage()
    {
        const string english = "servers line 2 (b) names its upstream by host name";
        var refusal = "error.dns_fake_ip_hostname: " + english + "\u001f2\u001fb";
        Assert.Equal(
            "第 2 行的服务器“b”使用了域名。开启 Fake-IP 后，请改写为 IP 地址，并用 server-name= 填写证书域名。",
            RuleCommands.DnsFailureText(Strings.For(Strings.Chinese), refusal));
        Assert.Equal(
            "第 2 行的伺服器「b」使用了網域名稱。開啟 Fake-IP 後，請改寫為 IP 位址，並以 server-name= 填寫憑證網域名稱。",
            RuleCommands.DnsFailureText(Strings.For(Strings.TraditionalChinese), refusal));
        Assert.Equal(
            "Server \"b\" on line 2 uses a host name. With Fake-IP on, write it as an IP address and add server-name= for the certificate name.",
            RuleCommands.DnsFailureText(Strings.For(Strings.English), refusal));
        // Any other refusal, a code the window does not know and a coded one without its values stay as the core wrote them.
        var chinese = Strings.For(Strings.Chinese);
        Assert.Equal("hosts line 1 is wrong", RuleCommands.DnsFailureText(chinese, "hosts line 1 is wrong"));
        Assert.Equal("error.other: x", RuleCommands.DnsFailureText(chinese, "error.other: x"));
        Assert.Equal(
            "error.dns_fake_ip_hostname: " + english,
            RuleCommands.DnsFailureText(chinese, "error.dns_fake_ip_hostname: " + english));
    }

    [Fact]
    public void ARuleLineIsReadAndWrittenBack()
    {
        var rule = Rule.Parse("ip-cidr, 203.0.113.0/24, proxy, no-resolve");
        Assert.Equal(new Rule("IP-CIDR", "203.0.113.0/24", "PROXY", true), rule);
        Assert.Equal("IP-CIDR,203.0.113.0/24,PROXY,no-resolve", rule!.Line);
        Assert.Equal("DOMAIN,a.example.com,DIRECT", Rule.Parse("DOMAIN,a.example.com,DIRECT")!.Line);
        Assert.Equal("DOMAIN-SUFFIX example.com", new Rule("DOMAIN-SUFFIX", "example.com", "DIRECT").Label.Replace(",", " "));
    }

    [Theory]
    [InlineData("")]
    [InlineData("   ")]
    [InlineData("# a comment")]
    [InlineData("; a comment")]
    [InlineData("// a comment")]
    public void ABlankLineAndACommentAreNoRule(string line) => Assert.Null(Rule.Parse(line));

    [Fact]
    public void ALineWithoutAPolicyIsShownAsItIs()
    {
        var rule = Rule.Parse("DOMAIN,a.example.com");
        Assert.Equal("DOMAIN", rule!.Kind);
        Assert.Equal("a.example.com", rule.Value);
        Assert.Equal("", rule.Policy);
    }

    [Fact]
    public void AValueWithCommasKeepsThem()
    {
        var rule = Rule.Parse("URL-REGEX,^a,b$,REJECT");
        Assert.Equal("^a,b$", rule!.Value);
        Assert.Equal("REJECT", rule.Policy);
    }

    private const string Text = "# mine\nDOMAIN,a.example.com,DIRECT\n\n; kept\nGEOIP,CN,DIRECT\nDOMAIN-KEYWORD,ad,REJECT\n";

    [Fact]
    public void EditingARuleLeavesTheOtherLinesAsWritten()
    {
        var document = RuleDocument.Parse(Text);
        Assert.Equal(3, document.Count);
        Assert.Equal(Text, document.Text);
        Assert.True(document.Replace(1, new Rule("GEOIP", "US", "PROXY")));
        Assert.Equal("# mine\nDOMAIN,a.example.com,DIRECT\n\n; kept\nGEOIP,US,PROXY\nDOMAIN-KEYWORD,ad,REJECT\n", document.Text);
        Assert.True(document.Remove(0));
        Assert.Equal("# mine\n\n; kept\nGEOIP,US,PROXY\nDOMAIN-KEYWORD,ad,REJECT\n", document.Text);
        Assert.False(document.Remove(9));
        Assert.False(document.Replace(9, new Rule("DOMAIN", "x", "DIRECT")));
    }

    [Fact]
    public void ARuleIsInsertedAfterTheChosenOneOrAtTheEnd()
    {
        var document = RuleDocument.Parse(Text);
        var added = new Rule("DOMAIN", "b.example.com", "PROXY");
        var after = document.Copy();
        after.Insert(0, added);
        Assert.Equal(added, after.Rules[1]);
        var end = document.Copy();
        end.Insert(null, added);
        Assert.Equal(added, end.Rules[3]);
        // The copy did not change the original.
        Assert.Equal(Text, document.Text);
        Assert.Equal("DOMAIN,b.example.com,PROXY\n", RuleDocument.Parse("").Copy().Also(copy => copy.Insert(null, added)).Text);
    }

    [Fact]
    public void AnEmptyTextHasNoRulesAndNoLines()
    {
        var document = RuleDocument.Parse("");
        Assert.Equal(0, document.Count);
        Assert.Equal("", document.Text);
    }

    private static RuleHits Hits() => RuleHits.Read(Json("""
        {"generation":1,"rules":[
        {"rule":"DOMAIN,a.example.com","target":"DIRECT","hits":5,"last_hit_at_ms":1000},
        {"rule":"GEOIP,CN","target":"DIRECT","hits":0},
        {"rule":"DOMAIN-KEYWORD,ad","target":"REJECT","hits":12,"last_hit_at_ms":2000}],
        "final":{"rule":"FINAL","target":"PROXY","hits":3}}
        """));

    [Fact]
    public void TheHitCountsBelongToTheRulesInTheirOrder()
    {
        var document = RuleDocument.Parse(Text);
        var hits = Hits();
        Assert.True(hits.Fits(document));
        var rows = RuleCommands.Rows(document, hits, "");
        Assert.Equal(new[] { "5", "0", "12" }, rows.Select(row => row.Hits));
        Assert.Equal(new[] { "DOMAIN-KEYWORD,ad", "DOMAIN,a.example.com" }, hits.Busiest(8).Select(hit => hit.Rule));
        Assert.Equal(1, hits.Unused);
        var shown = RuleRows.Hits(hits);
        Assert.Equal(new[] { "12", "5", "3" }, shown.Select(row => row.Count));
        Assert.Equal("FINAL", shown[^1].Rule);
    }

    [Fact]
    public void CountsForOtherRulesAreNotShownAgainstTheseRows()
    {
        var document = RuleDocument.Parse("DOMAIN,other.example.com,DIRECT\n");
        Assert.False(Hits().Fits(document));
        Assert.Equal(new[] { "—" }, RuleCommands.Rows(document, Hits(), "").Select(row => row.Hits));
        Assert.Equal(new[] { "—" }, RuleCommands.Rows(document, null, "").Select(row => row.Hits));
    }

    [Fact]
    public void TheFilterMatchesAnyColumnAndKeepsTheRulesNumber()
    {
        var document = RuleDocument.Parse(Text);
        var rows = RuleCommands.Rows(document, null, "geoip");
        Assert.Single(rows);
        Assert.Equal(1, rows[0].Index);
        Assert.Equal(2, RuleCommands.Rows(document, null, "direct").Count);
        Assert.Empty(RuleCommands.Rows(document, null, "nothing like it"));
    }

    [Fact]
    public void CountsAreGroupedAndAgoNamesTheNearestUnit()
    {
        Assert.Equal("1,204", RuleCommands.Count(1204));
        Assert.Equal("—", RuleCommands.Count(null));
        Assert.Equal("5 s ago", RuleCommands.Ago(English, 6000, 1000));
        Assert.Equal("3 min ago", RuleCommands.Ago(English, 181_000, 1000));
        Assert.Equal("2 h ago", RuleCommands.Ago(English, 7_201_000, 1000));
        Assert.Equal("2 d ago", RuleCommands.Ago(English, 172_801_000, 1000));
        Assert.Equal("0 s ago", RuleCommands.Ago(English, 1, 5000));
    }

    [Fact]
    public void TheTesterAsksTheEngineAndReadsTheAnswer()
    {
        var question = new RuleTest(" files.example.com ", "", Udp: true, " app.exe ");
        Assert.Null(question.Problem);
        Assert.Equal(
            """{"request":{"cmd":"test_route","host":"files.example.com","port":443,"network":"udp","process":"app.exe"}}""",
            question.Request.GetRawText());
        Assert.Equal("rules.value.empty", new RuleTest(" ", "", false, "").Problem);
        Assert.Equal("rules.test.port_invalid", new RuleTest("a", "0", false, "").Problem);
        Assert.Equal("rules.test.port_invalid", new RuleTest("a", "70000", false, "").Problem);
        Assert.Equal("rules.test.port_invalid", new RuleTest("a", "x", false, "").Problem);
        Assert.Null(new RuleTest("a", "8080", false, "").Problem);
        var lines = RuleTest.Read(
            Json("""{"mode":"global","test":{"rule":"GEOIP,CN","chain":["Proxy"],"outbound":"Node 1","needs_address":true}}"""),
            English);
        Assert.Equal("Matched rule: GEOIP,CN", lines[0]);
        Assert.Equal("Route: Proxy → Node 1", lines[1]);
        Assert.Equal(English["rules.test.needs_address"], lines[2]);
        Assert.Equal(English["rules.test.mode_global"], lines[3]);
    }

    [Fact]
    public void RuleSetsAreReadWithWhatTheEngineLeftOut()
    {
        var sets = RuleSets.Read(Json("""
            {"rule_sets":[
            {"name":"a","source":"remote","entries":10,"updated_at_ms":5},
            {"name":"b","source":"local","entries":2,"last_error":"download failed"},
            {"name":"c","source":"remote","entries":3,"skipped":{"IP-ASN":12,"SCRIPT":1}}],
            "missing":["geoip-us",{"url":"x"}]}
            """));
        Assert.Equal(new[] { "a", "b", "c" }, sets.Sets.Select(set => set.Name));
        Assert.Equal(new[] { "geoip-us" }, sets.Missing);
        Assert.Equal("OK", sets.Sets[0].Status(English));
        Assert.Equal("download failed", sets.Sets[1].Status(English));
        Assert.Equal("Skipped 13: IP-ASN ×12, SCRIPT ×1", sets.Sets[2].Status(English));
        Assert.Equal("Not updated yet", sets.Sets[1].UpdatedLabel(English, 10_000));
        Assert.Equal("Remote", sets.Sets[0].SourceLabel(English));
        Assert.Empty(RuleSets.Read(Json("null")).Sets);
    }

    [Fact]
    public void DataListsAndDeviceNamesAreReadAndRemovedByTheirKey()
    {
        var lists = RuleCommands.ReadDataLists(Json("""[{"name":"geoip-cn","url":"https://a.example/x"},{"name":1}]"""));
        Assert.Equal(new[] { new DataList("geoip-cn", "https://a.example/x") }, lists);
        var rows = RuleRows.DataLists(lists, English);
        Assert.Equal("geoip-cn", rows[0].Key);
        Assert.Equal("Remove geoip-cn", rows[0].RemoveName);
        var devices = RuleCommands.ReadDevices(Json("""[{"address":"192.168.1.2","name":"Printer"}]"""));
        Assert.Equal("192.168.1.2", RuleRows.Devices(devices, English)[0].Key);
        Assert.Empty(RuleCommands.ReadDevices(Json("{}")));
    }

    [Fact]
    public void TheDnsChoiceAndTheCustomTextAreReadAndSent()
    {
        Assert.Equal(DnsPreset.Encrypted, RuleCommands.ReadPreset(Json("""{"dnsPreset":"encrypted"}""")));
        Assert.Equal(DnsPreset.System, RuleCommands.ReadPreset(Json("""{"dnsPreset":"whatever"}""")));
        Assert.Equal("""{"preset":"custom"}""", RuleCommands.PresetArgs(DnsPreset.Custom).GetRawText());
        var dns = CustomDns.Read(Json("""{"servers":"a = 1.1.1.1\n","rules":"","hosts":"","fake_ip":true}"""));
        Assert.True(dns.FakeIp);
        Assert.Equal("""{"text":{"servers":"a = 1.1.1.1\n","rules":"","hosts":"","fake_ip":true}}""", dns.Args.GetRawText());
    }

    [Fact]
    public void TheTabsHaveTheirIds()
    {
        foreach (var tab in Enum.GetValues<RulesTab>())
        {
            Assert.Equal(tab, RuleCommands.TabFromId(RuleCommands.TabId(tab)));
        }
        Assert.Null(RuleCommands.TabFromId("other"));
        Assert.Null(RuleCommands.TabFromId(null));
    }

    [Fact]
    public void TheDemoAnswersAreTheOnesThePageReads()
    {
        var document = RuleDocument.Parse(RuleCommands.ReadText(RuleCommands.Demo.Answer(RuleCommands.MyRules, RuleCommands.NoArgs)));
        Assert.Equal(7, document.Count);
        var hits = RuleHits.Read(RuleCommands.Demo.Answer(RuleCommands.RuntimeControl, RuleHits.Request));
        Assert.True(hits.Fits(document));
        Assert.Equal(2, RuleSets.Read(RuleCommands.Demo.Answer(RuleCommands.RuntimeControl, RuleSets.Request)).Sets.Count);
        Assert.Equal(2, RuleCommands.ReadWarnings(RuleCommands.Demo.Answer(RuleCommands.RoutingWarnings, RuleCommands.NoArgs)).Count);
        Assert.Equal(2, RuleCommands.ReadDataLists(RuleCommands.Demo.Answer(RuleCommands.DataSources, RuleCommands.NoArgs)).Count);
        Assert.Equal(2, RuleCommands.ReadDevices(RuleCommands.Demo.Answer(RuleCommands.Devices, RuleCommands.NoArgs)).Count);
    }

    [Fact]
    public void EveryWordingTheRulesPageUsesExistsInEveryLanguage()
    {
        string[] ids =
        [
            "rules.tabs", "rules.add", "rules.test", "rules.my_edit", "rules.hits_clear", "rules.inspector", "rules.rule_sets_update",
            "rules.data_list_add", "rules.col.enabled", "rules.row.enable", "rules.my_edit.disabled", "rules.save.changed",
            "rules.save.line_unread", "rules.device_add", "rules.search", "rules.list", "rules.hits", "rules.my_rules", "rules.my_save",
            "rules.my_revert", "rules.test_input", "rules.test_run", "rules.test_result", "rules.dns_preset", "rules.fake_ip",
            "rules.saved", "rules.unavailable", "rules.value.empty", "rules.test.port_invalid", "rules.remove", "rules.row.remove",
        ];
        foreach (var language in Languages)
        {
            foreach (var id in ids.Concat(Enum.GetValues<RulesTab>().Select(RuleCommands.TabWording))
                .Concat(Enum.GetValues<DnsPreset>().SelectMany(preset => new[] { RuleCommands.Wording(preset), RuleCommands.NoteWording(preset) })))
            {
                Assert.False(string.IsNullOrWhiteSpace(language[id]), $"{language.Language}: {id}");
            }
        }
    }

    [Fact]
    public void TheLaunchOptionsOfTheDemoAreParsed()
    {
        var launch = Launch.Parse(["--demo-rules", "--rules-tab", "sets"]);
        Assert.True(launch.DemoRules);
        Assert.Equal("sets", launch.RulesTab);
        Assert.Null(Launch.Parse(["--rules-tab", "nothing"]).RulesTab);
        Assert.False(Launch.Parse([]).DemoRules);
    }

    [Fact]
    public void SwitchedOffRulesAreRowsWithoutHits()
    {
        const string text = "#~ DOMAIN,off.test,REJECT\n#~ not a rule\nDOMAIN,on.test,DIRECT\n";
        var document = RuleDocument.Parse(text);
        Assert.Equal(2, document.Count);
        Assert.Single(document.EnabledRules);
        Assert.Null(document.HitPlace(0));
        Assert.Equal(0, document.HitPlace(1));
        Assert.False(RuleCommands.Rows(document, null, "")[0].Enabled);
        Assert.Equal(text, document.Text);
        Assert.True(document.SetEnabled(0, true));
        Assert.True(document.SetEnabled(1, false));
        Assert.Equal("DOMAIN,off.test,REJECT\n#~ not a rule\n#~ DOMAIN,on.test,DIRECT\n", document.Text);
    }

    [Fact]
    public void ABareCarriageReturnEndsALine()
    {
        var document = RuleDocument.Parse("# a\rDOMAIN,b.test,DIRECT");
        Assert.Equal("b.test", Assert.Single(document.Rules).Value);
        Assert.Equal("# a\nDOMAIN,b.test,DIRECT\n", document.Text);
    }
}

internal static class RulesTestExtensions
{
    public static T Also<T>(this T value, Action<T> change)
    {
        change(value);
        return value;
    }
}

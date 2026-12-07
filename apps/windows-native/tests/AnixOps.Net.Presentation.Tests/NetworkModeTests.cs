using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The routing mode and the TUN switch of the overview page without a window. The same checks as the Linux
/// window's (apps/linux-native/src/network.rs).
/// </summary>
public sealed class NetworkModeTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private static JsonElement Snapshot(string json) => JsonDocument.Parse(json).RootElement.Clone();

    [Fact]
    public void TheTunRefusalCodesAreShownInTheInterfaceLanguageWithTheEnglishAsDetail()
    {
        const string detail = "TUN mode could not be turned on, the connection is as before: no device";
        Assert.Equal("TUN 模式开启失败，连接保持原状。\n" + detail, NetworkMode.FailureText(Chinese, "error.tun_on_failed: " + detail));
        Assert.Equal(
            "TUN 模式關閉失敗，連線保持原狀。\nx",
            NetworkMode.FailureText(Strings.For(Strings.TraditionalChinese), "error.tun_off_failed: x"));
        Assert.Equal(
            "TUN mode could not be switched and the connection did not come back. Connect again.\nx",
            NetworkMode.FailureText(English, "error.tun_switch_lost: x"));
        var shown = NetworkMode.Show(Chinese, true, new NetworkMode(RoutingMode.Rule, false), busy: false, failure: "error.tun_on_failed: " + detail);
        Assert.StartsWith("TUN 模式开启失败", shown.Error);
        // A code the window does not know, and a plain refusal, stay as the core wrote them.
        Assert.Equal("error.other: x", NetworkMode.FailureText(Chinese, "error.other: x"));
        Assert.Equal("no device", NetworkMode.FailureText(Chinese, "no device"));
    }

    [Fact]
    public void TheCoreSnapshotIsRead()
    {
        var read = NetworkMode.Read(Snapshot("""{ "routingMode": "global", "tunModeEnabled": true, "platform": "windows" }"""));
        Assert.Equal(new NetworkMode(RoutingMode.Global, Tun: true), read);
        Assert.Equal(RoutingMode.Direct, NetworkMode.Read(Snapshot("""{ "routingMode": "direct", "tunModeEnabled": false }""")).Routing);
        Assert.False(NetworkMode.Read(Snapshot("""{ "routingMode": "direct", "tunModeEnabled": false }""")).Tun);
    }

    [Fact]
    public void WhatIsMissingReadsAsTheDefaults()
    {
        // The rule mode is the core's own default, and TUN mode is off until it says so.
        var expected = new NetworkMode(RoutingMode.Rule, Tun: false);
        Assert.Equal(expected, NetworkMode.Read(Snapshot("{}")));
        Assert.Equal(expected, NetworkMode.Read(Snapshot("null")));
        Assert.Equal(expected, NetworkMode.Read(Snapshot("""{ "routingMode": "whatever", "tunModeEnabled": "yes" }""")));
    }

    [Fact]
    public void TheCommandsCarryTheNamesTheCoreAccepts()
    {
        Assert.Equal("runtime_snapshot", NetworkMode.Command);
        Assert.Equal("set_routing_mode", NetworkMode.SetRoutingCommand);
        Assert.Equal("set_tun_mode", NetworkMode.SetTunCommand);
        Assert.Equal("""{"mode":"rule"}""", NetworkMode.RoutingArgs(RoutingMode.Rule).GetRawText());
        Assert.Equal("""{"mode":"global"}""", NetworkMode.RoutingArgs(RoutingMode.Global).GetRawText());
        Assert.Equal("""{"mode":"direct"}""", NetworkMode.RoutingArgs(RoutingMode.Direct).GetRawText());
        Assert.Equal("""{"enabled":true}""", NetworkMode.TunArgs(true).GetRawText());
        Assert.Equal("""{"enabled":false}""", NetworkMode.TunArgs(false).GetRawText());
    }

    [Fact]
    public void TheModesAreOfferedInOrderInTheInterfaceLanguage()
    {
        var shown = NetworkMode.Show(Chinese, true, new NetworkMode(RoutingMode.Global, false), busy: false, failure: null);
        Assert.Equal("分流模式", shown.RoutingTitle);
        Assert.Equal(["规则", "全局", "直连"], shown.Choices.Select(choice => choice.Name));
        Assert.Equal([RoutingMode.Rule, RoutingMode.Global, RoutingMode.Direct], shown.Choices.Select(choice => choice.Mode));
        Assert.Equal(RoutingMode.Global, shown.Routing);
        Assert.Equal("TUN 模式", shown.TunTitle);
        Assert.Equal("TUN 模式接管所有应用的流量；关闭时只设置系统代理。", shown.TunNote);

        var english = NetworkMode.Show(English, true, new NetworkMode(RoutingMode.Rule, true), busy: false, failure: null);
        Assert.Equal(["Rule", "Global", "Direct"], english.Choices.Select(choice => choice.Name));
        Assert.True(english.TunOn);
    }

    [Fact]
    public void WithoutTheCoreNothingCanBeChanged()
    {
        var shown = NetworkMode.Show(English, false, null, busy: false, failure: null);
        Assert.False(shown.RoutingEnabled);
        Assert.False(shown.TunEnabled);
        Assert.Null(shown.Routing);
        Assert.False(shown.TunOn);

        // Answering, but the first answer has not come yet.
        var waiting = NetworkMode.Show(English, true, null, busy: false, failure: null);
        Assert.False(waiting.RoutingEnabled);
        Assert.False(waiting.TunEnabled);
    }

    [Fact]
    public void WhileAChangeIsOutNothingElseCanBeChanged()
    {
        var shown = NetworkMode.Show(English, true, new NetworkMode(RoutingMode.Rule, false), busy: true, failure: null);
        Assert.False(shown.RoutingEnabled);
        Assert.False(shown.TunEnabled);
    }

    [Fact]
    public void TunModeAndTheRoutingModeAreSwitchedConnectedOrNot()
    {
        // The page does not tell connected from not: the core reconnects for a TUN change itself.
        var shown = NetworkMode.Show(English, true, new NetworkMode(RoutingMode.Rule, true), busy: false, failure: null);
        Assert.True(shown.RoutingEnabled);
        Assert.True(shown.TunEnabled);
        Assert.True(shown.TunOn);
    }

    [Fact]
    public void TheCoresRefusalIsShownAsItIs()
    {
        var refusal = "wintun.dll is missing";
        var shown = NetworkMode.Show(English, true, new NetworkMode(RoutingMode.Rule, false), busy: false, failure: refusal);
        Assert.Equal(refusal, shown.Error);
        Assert.Null(NetworkMode.Show(English, true, new NetworkMode(RoutingMode.Rule, false), busy: false, failure: null).Error);
    }
}

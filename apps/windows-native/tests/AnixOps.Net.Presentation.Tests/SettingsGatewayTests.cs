using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>Gateway mode of the Network tab without a window. The same checks as the Linux window's (settings_gateway.rs).</summary>
public sealed class SettingsGatewayTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private static JsonElement Answer(bool on, bool available, string? reason, string firewall = "ok", string? hint = null, string? ended = null) =>
        JsonDocument.Parse(JsonSerializer.Serialize(new Dictionary<string, object?>
        {
            ["on"] = on,
            ["available"] = available,
            ["reason"] = reason,
            ["lanAddresses"] = new[] { "192.168.1.10", "10.0.0.5" },
            ["dns"] = "198.18.0.2",
            ["forwarding"] = on ? "on" : "off",
            ["firewall"] = firewall,
            ["firewallHint"] = hint,
            ["ended"] = ended,
        })).RootElement.Clone();

    [Fact]
    public void TheAnswerIsReadAndAMissingOneIsOffAndUnavailable()
    {
        var read = SettingsGateway.Read(Answer(true, true, null));
        Assert.True(read.On && read.Available && read.ForwardingOn && !read.FirewallBlocks);
        Assert.Equal(new[] { "192.168.1.10", "10.0.0.5" }, read.LanAddresses);
        Assert.Equal("198.18.0.2", read.Dns);
        Assert.Equal(SettingsGateway.Off, SettingsGateway.Read(default));
    }

    [Fact]
    public void TheCoreTurningItOffByItselfIsSaidOnlyWhileOff()
    {
        var off = SettingsGateway.Read(Answer(false, true, null, ended: "settings_changed"));
        Assert.Equal("settings_changed", off.Ended);
        Assert.Equal("其他程序修改了转发设置，网关模式已关闭。", off.Show(Chinese).Ended);
        Assert.Equal("Another program changed the forwarding settings. Gateway mode is off.", off.Show(English).Ended);
        // On again, a reason this window does not know, or no `ended` at all: nothing is said.
        Assert.Equal("", SettingsGateway.Read(Answer(true, true, null, ended: "settings_changed")).Show(Chinese).Ended);
        Assert.Equal("", SettingsGateway.Read(Answer(false, true, null, ended: "something_new")).Show(Chinese).Ended);
        var none = SettingsGateway.Read(Answer(false, true, null));
        Assert.Null(none.Ended);
        Assert.Equal("", none.Show(Chinese).Ended);
    }

    [Fact]
    public void OffAndDisconnectedTheSwitchWaitsAndSaysWhy()
    {
        var page = SettingsGateway.Read(Answer(false, false, "not_connected")).Show(Chinese);
        Assert.False(page.Sensitive);
        Assert.False(page.Details);
        Assert.Equal("请先连接。", page.Reason);
        Assert.Equal("Gateway mode needs TUN mode.", SettingsGateway.Read(Answer(false, false, "needs_tun")).Show(English).Reason);
        Assert.Equal(
            "沒有修改轉送設定的權限。",
            SettingsGateway.Read(Answer(false, false, "no_privilege")).Show(Strings.For(Strings.TraditionalChinese)).Reason);
    }

    [Fact]
    public void AvailableTheSwitchWorksWithNoReason()
    {
        var page = SettingsGateway.Read(Answer(false, true, null)).Show(Chinese);
        Assert.True(page.Sensitive);
        Assert.Equal("", page.Reason);
        Assert.False(page.Details);
    }

    [Fact]
    public void OnItShowsTheAddressesTheDevicesEnter()
    {
        var page = SettingsGateway.Read(Answer(true, true, null)).Show(Chinese);
        Assert.True(page.On && page.Sensitive && page.Details);
        Assert.Equal("192.168.1.10或10.0.0.5", page.Router);
        Assert.Equal("198.18.0.2", page.Dns);
        Assert.Equal("已开启", page.Forwarding);
        var english = SettingsGateway.Read(Answer(true, true, null)).Show(English);
        Assert.Equal("192.168.1.10 or 10.0.0.5", english.Router);
        Assert.Equal("On", english.Forwarding);
    }

    [Fact]
    public void AGatewayThatIsOnCanStillBeTurnedOffWhenTheConnectionWent()
    {
        var page = SettingsGateway.Read(Answer(true, false, "not_connected")).Show(Chinese);
        Assert.True(page.Sensitive);
        Assert.Equal("", page.Reason);
    }

    [Fact]
    public void TheFirewallWarningShowsOnlyWhileOn()
    {
        const string command = "sudo ufw route allow in on eth0 out on anxtun0";
        var on = SettingsGateway.Read(Answer(true, true, null, "may_block", command)).Show(Chinese);
        Assert.Contains("防火墙", on.Firewall);
        Assert.Equal(command, on.Hint);
        var off = SettingsGateway.Read(Answer(false, true, null, "may_block", command)).Show(Chinese);
        Assert.Equal("", off.Firewall);
        Assert.Equal("", off.Hint);
    }

    [Fact]
    public void RefusalsAreWordedInTheInterfaceLanguageWithTheEnglishAsDetail()
    {
        Assert.Equal(
            "未获得管理员授权，网关模式未开启。\nthe administrator did not allow it",
            SettingsGateway.FailureText(Chinese, "error.gateway_not_authorized: the administrator did not allow it"));
        Assert.Equal(
            "Gateway mode needs TUN mode.\nneeds tun",
            SettingsGateway.FailureText(English, "error.gateway_needs_tun: needs tun"));
        Assert.Equal("something else", SettingsGateway.FailureText(Chinese, "something else"));
        Assert.Equal("error.other: x", SettingsGateway.FailureText(Chinese, "error.other: x"));
    }

    [Fact]
    public void TheSwitchSendsTheCommandTheCoreTakes()
    {
        Assert.Equal("""{"enabled":true}""", SettingsGateway.SetArgs(true).GetRawText());
        Assert.Equal("set_gateway", SettingsGateway.Set);
        Assert.Equal("gateway_status", SettingsGateway.Status);
    }
}

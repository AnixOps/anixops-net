using System;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Automation;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>The extensions page: it shows what the core holds, and its switches are the core's.</summary>
public sealed class ExtensionsTests
{
    private static readonly TimeSpan Patience = TimeSpan.FromSeconds(90);

    private static void Wait(Func<bool> done, Func<string> otherwise)
    {
        var deadline = DateTime.UtcNow + Patience;
        while (true)
        {
            try
            {
                if (done())
                {
                    return;
                }
            }
            catch (ElementNotAvailableException)
            {
                // The page redrew under the question; ask again.
            }
            Assert.True(DateTime.UtcNow < deadline, otherwise());
            Thread.Sleep(100);
        }
    }

    private static void Toggle(AppSession app, string automationId)
    {
        var element = app.Find(automationId);
        Assert.True(element.TryGetCurrentPattern(TogglePattern.Pattern, out var pattern), $"'{automationId}' cannot be toggled");
        ((TogglePattern)pattern).Toggle();
    }

    private static bool IsOn(AppSession app, string automationId) =>
        ((TogglePattern)app.Find(automationId).GetCurrentPattern(TogglePattern.Pattern)).Current.ToggleState == ToggleState.On;

    private static void Press(AppSession app, string automationId)
    {
        var element = app.Find(automationId);
        Assert.True(element.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke), $"'{automationId}' cannot be pressed");
        ((InvokePattern)invoke).Invoke();
    }

    [Theory]
    [InlineData(Strings.Chinese)]
    [InlineData(Strings.English)]
    public void WithoutTheServiceTheControlsAreThereAndOff(string language)
    {
        var strings = Strings.For(language);
        using var app = AppSession.Start(
            "--language", language, "--page", Sections.Extensions, "--pipe", "AnixOpsNet.Test." + Guid.NewGuid().ToString("N"));
        Assert.Equal(strings["nav.extensions"], app.Find("Page.Title").Current.Name);
        app.WaitForName("Extensions.Summary", strings["extensions.empty.core"]);
        Assert.Equal(strings["extensions.decrypt"], app.Find("Extensions.Decrypt").Current.Name);
        Assert.False(app.Find("Extensions.Decrypt").Current.IsEnabled);
        Assert.Equal(strings["extensions.plugin_import"], app.Find("Extensions.PluginImport").Current.Name);
        Assert.False(app.Find("Extensions.PluginImport").Current.IsEnabled);
        foreach (var id in new[]
        {
            "Extensions.RootStatus", "Extensions.RootTrust", "Extensions.RootRemove", "Extensions.CustomRootImport",
            "Extensions.CustomRootFingerprint", "Extensions.Plugins", "Extensions.DecryptHosts", "Extensions.DecryptHostAdd",
            "Extensions.DecryptResults", "Extensions.DecryptResultsClear", "Extensions.Mappings", "Extensions.MappingAdd",
            "Extensions.Redirects", "Extensions.RedirectAdd", "Extensions.LanAuthUser", "Extensions.LanAuthPassword",
            "Extensions.LanAuthCopy", "Extensions.LanAuthRegenerate", "Extensions.LanAuthRequired", "Extensions.PhoneQr",
            "Extensions.DebugSetup",
        })
        {
            app.Find(id);
        }
    }

    [Theory]
    [InlineData(Strings.Chinese, "light")]
    [InlineData(Strings.English, "dark")]
    public async Task WhatTheCoreHoldsIsOnThePageAndTheSwitchesAreTheCores(string language, string theme)
    {
        if (!ServiceProcess.Available())
        {
            return;
        }
        var strings = Strings.For(language);
        using var service = ServiceProcess.Start();
        using var app = AppSession.Start(
            "--language", language, "--theme", theme, "--page", Sections.Extensions, "--pipe", service.PipeName);
        await using var second = await SecondWindow.JoinAsync(service.PipeName);

        // A domain, a mapping and the credentials the core keeps are on the page.
        await second.AskAsync(Extensions.AddDomainCommand, JsonSerializer.Serialize(new { host = "ui.example.com", exclude = false }));
        Wait(() => app.Find("Extensions.Domain.Enabled.ui.example.com").Current.Name.Contains("ui.example.com"), () => "the domain is not on the page");
        await second.AskAsync(
            Extensions.SaveMappingCommand,
            JsonSerializer.Serialize(new { entry = new { kind = "remote", match = "prefix", pattern = "https://map.example.com/", target = "https://other.example.com/" } }));
        Wait(() => FindByName(app, "https://map.example.com/"), () => "the mapping is not on the page");
        var auth = await second.AskAsync(Extensions.AuthCommand);
        var user = auth.GetProperty("username").GetString()!;
        Wait(() => app.Find("Extensions.LanAuthUser").Current.Name == user, () => "the proxy user name is not on the page");

        // The password switch is the core's.
        Assert.True(IsOn(app, "Extensions.LanAuthRequired"));
        Toggle(app, "Extensions.LanAuthRequired");
        Wait(() => !second.AskAsync(Extensions.AuthCommand).GetAwaiter().GetResult().GetProperty("required").GetBoolean(), () => "the core still requires the password");
        Toggle(app, "Extensions.LanAuthRequired");
        Wait(() => second.AskAsync(Extensions.AuthCommand).GetAwaiter().GetResult().GetProperty("required").GetBoolean(), () => "the core does not require the password again");

        // HTTPS decryption asks first; the dialog's own button turns it on.
        Toggle(app, "Extensions.Decrypt");
        Wait(() => FindByName(app, strings["extensions.consent.accept"]), () => "the confirmation did not open");
        PressNamed(app, strings["extensions.consent.accept"]);
        Wait(() => Decrypting(second).GetAwaiter().GetResult(), () => "the core did not turn decryption on");
        Wait(() => IsOn(app, "Extensions.Decrypt"), () => "the switch does not show decryption");
        app.Screenshot($"extensions-{language}-{theme}");
        Toggle(app, "Extensions.Decrypt");
        Wait(() => !Decrypting(second).GetAwaiter().GetResult(), () => "the core did not turn decryption off");
    }

    private static async Task<bool> Decrypting(SecondWindow second) =>
        Extensions.Decrypting(await second.AskAsync(Extensions.SnapshotCommand));

    private static void PressNamed(AppSession app, string name)
    {
        foreach (var element in app.Elements())
        {
            try
            {
                if (element.Current.Name == name && element.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke))
                {
                    ((InvokePattern)invoke).Invoke();
                    return;
                }
            }
            catch (ElementNotAvailableException)
            {
                // Gone while it was looked at.
            }
        }
        Assert.Fail($"no button named '{name}'");
    }

    private static bool FindByName(AppSession app, string name)
    {
        foreach (var element in app.Elements())
        {
            try
            {
                if (element.Current.Name == name)
                {
                    return true;
                }
            }
            catch (ElementNotAvailableException)
            {
                // Gone while it was looked at.
            }
        }
        return false;
    }
}

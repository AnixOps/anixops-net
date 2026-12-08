using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Automation;
using AnixOps.Net.Ipc;
using AnixOps.Net.Presentation;
using AnixOps.Net.Testing;
using Microsoft.Win32;
using Xunit;

namespace AnixOps.Net.App.UiTests;

/// <summary>
/// The feature-parity gate on Windows (docs/release-gate-parity.md). It walks every entry that docs/parity/features.json
/// lists for the "windows" platform in the app and writes what it found to a JSON report: the entry is there, it is enabled
/// and reachable by assistive technology and the keyboard, and for a switch the core really took the command (the state
/// comes back from the core, also after the app is started again). The report is judged by .github/scripts/parity_gate.py;
/// this test never fails on a missing entry itself, because a missing entry is what the report is for.
///
/// It runs only when ANIXOPS_NET_PARITY_REPORT names the report file. ANIXOPS_NET_PARITY_MANIFEST names the manifest.
/// With ANIXOPS_NET_INSTALLED=1 it runs against the installed app and the installed service (the packaged MSI, in the
/// release workflow); otherwise against the app this solution built and a service of its own (ANIXOPS_NET_SERVICE_EXE).
/// </summary>
public sealed class ParityGateTests
{
    public const string ReportVariable = "ANIXOPS_NET_PARITY_REPORT";
    public const string ManifestVariable = "ANIXOPS_NET_PARITY_MANIFEST";

    private const string FirstNode = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.9:11111#Test";
    // A subscription with rules and policy groups.
    private const string Routed = """
        proxies:
          - name: HK
            type: ss
            server: 203.0.113.30
            port: 11111
            cipher: aes-256-gcm
            password: f43c0eee-13b9-4f07-bec9-d4b744141503
          - name: JP
            type: ss
            server: 203.0.113.31
            port: 11112
            cipher: aes-256-gcm
            password: f43c0eee-13b9-4f07-bec9-d4b744141504
        proxy-groups:
          - name: Proxy
            type: select
            proxies:
              - Auto
              - HK
              - DIRECT
          - name: Auto
            type: url-test
            proxies:
              - JP
              - HK
            url: http://www.gstatic.com/generate_204
            interval: 300
        rules:
          - DOMAIN-SUFFIX,example.org,DIRECT
          - MATCH,Proxy

        """;

    private const string SecondNode = "ss://YWVzLTI1Ni1nY206ZjQzYzBlZWUtMTNiOS00ZjA3LWJlYzktZDRiNzQ0MTQxNTAz@203.0.113.10:11111#Second";

    private static readonly TimeSpan Settle = TimeSpan.FromSeconds(8);
    private static readonly TimeSpan CoreWait = TimeSpan.FromSeconds(90);
    private static readonly TimeSpan EnableWait = TimeSpan.FromSeconds(15);

    /// <summary>One entry of the manifest for this platform, with the feature it belongs to.</summary>
    private sealed record Entry(
        string Feature,
        string Locator,
        string Kind,
        string Page,
        string Enabled,
        string Verify,
        string Accelerator,
        string[] Open,
        string[] Needs,
        string AckType,
        string AckTarget,
        string AckExpect,
        bool AckPersist);

    private sealed record Outcome(Entry Entry, List<string> Problems);

    [Fact]
    public async Task EveryEntryOfTheManifestIsInTheApp()
    {
        var reportPath = Environment.GetEnvironmentVariable(ReportVariable);
        if (string.IsNullOrEmpty(reportPath))
        {
            return;
        }
        var manifestPath = Environment.GetEnvironmentVariable(ManifestVariable)
            ?? throw new InvalidOperationException($"{ManifestVariable} is not set");

        var outcomes = new List<Outcome>();
        var placeholders = new List<(string Where, string Marker)>();
        string? harness = null;
        try
        {
            using var manifest = JsonDocument.Parse(File.ReadAllText(manifestPath));
            var markers = PlaceholderMarkers(manifest.RootElement);
            var entries = ReadEntries(manifest.RootElement).ToList();
            var installed = Environment.GetEnvironmentVariable("ANIXOPS_NET_INSTALLED") == "1";
            ServiceProcess? service = installed || !ServiceProcess.Available() ? null : ServiceProcess.Start();
            try
            {
                var pipe = installed ? Channel.DefaultPipeName : service?.PipeName
                    ?? throw new InvalidOperationException("no service to test against");
                var groups = entries
                    .Where(entry => entry.Verify == "runtime" && entry.Kind != "protocol")
                    .GroupBy(entry => $"{entry.Page}|{string.Join(",", entry.Open)}|{string.Join(",", entry.Needs.OrderBy(need => need, StringComparer.Ordinal))}");
                foreach (var group in groups)
                {
                    var members = group.ToList();
                    try
                    {
                        await CheckGroupAsync(pipe, members, markers, outcomes, placeholders);
                    }
                    catch (Exception problem) when (problem is not OutOfMemoryException)
                    {
                        foreach (var entry in members.Where(candidate => outcomes.All(done => done.Entry != candidate)))
                        {
                            outcomes.Add(new Outcome(entry, [$"the check stopped: {problem.GetType().Name}: {problem.Message}"]));
                        }
                    }
                }
                foreach (var entry in entries.Where(candidate => candidate.Kind == "protocol"))
                {
                    outcomes.Add(new Outcome(entry, CheckProtocol(entry)));
                }
            }
            finally
            {
                service?.Dispose();
            }
        }
        catch (Exception problem) when (problem is not OutOfMemoryException)
        {
            harness = $"{problem.GetType().Name}: {problem.Message}";
        }

        var results = new JsonArray();
        foreach (var outcome in outcomes)
        {
            results.Add(new JsonObject
            {
                ["feature"] = outcome.Entry.Feature,
                ["locator"] = outcome.Entry.Locator,
                ["result"] = outcome.Problems.Count == 0 ? "pass" : "fail",
                ["problems"] = new JsonArray(outcome.Problems.Select(text => (JsonNode?)JsonValue.Create(text)).ToArray()),
            });
        }
        var hits = new JsonArray();
        foreach (var (where, marker) in placeholders.Distinct())
        {
            hits.Add(new JsonObject { ["file"] = where, ["marker"] = marker });
        }
        var report = new JsonObject
        {
            ["platform"] = "windows",
            ["results"] = results,
            ["placeholder_hits"] = hits,
            ["harness_error"] = harness,
        };
        Directory.CreateDirectory(Path.GetDirectoryName(Path.GetFullPath(reportPath))!);
        File.WriteAllText(reportPath, report.ToJsonString(new JsonSerializerOptions { WriteIndented = true }));
    }

    // ---- the manifest

    private static string[] PlaceholderMarkers(JsonElement root)
    {
        var found = new List<string>();
        var placeholders = root.GetProperty("placeholders");
        foreach (var name in new[] { "texts", "automation_ids" })
        {
            if (placeholders.TryGetProperty(name, out var list))
            {
                found.AddRange(list.EnumerateArray().Select(item => item.GetString() ?? ""));
            }
        }
        return found.Where(text => text.Length > 0).ToArray();
    }

    private static IEnumerable<Entry> ReadEntries(JsonElement root)
    {
        foreach (var feature in root.GetProperty("features").EnumerateArray())
        {
            var block = feature.GetProperty("windows");
            if (block.TryGetProperty("applicable", out var applicable) && applicable.ValueKind == JsonValueKind.False)
            {
                continue;
            }
            foreach (var entry in block.GetProperty("entries").EnumerateArray())
            {
                var ack = entry.TryGetProperty("ack", out var found) ? found : default;
                yield return new Entry(
                    feature.GetProperty("id").GetString() ?? "",
                    entry.GetProperty("locator").GetString() ?? "",
                    entry.GetProperty("kind").GetString() ?? "",
                    entry.GetProperty("page").GetString() ?? "",
                    ReadText(entry, "enabled", "yes"),
                    ReadText(entry, "verify", "runtime"),
                    ReadText(entry, "accelerator", ""),
                    ReadList(entry, "open"),
                    ReadList(entry, "needs"),
                    ack.ValueKind == JsonValueKind.Object ? ReadText(ack, "type", "none") : "none",
                    ack.ValueKind == JsonValueKind.Object ? ReadText(ack, "target", "") : "",
                    ack.ValueKind == JsonValueKind.Object ? ReadText(ack, "expect_after", "") : "",
                    ack.ValueKind == JsonValueKind.Object && ack.TryGetProperty("persist", out var persist) && persist.ValueKind == JsonValueKind.True);
            }
        }
    }

    private static string ReadText(JsonElement owner, string name, string fallback) =>
        owner.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() ?? fallback : fallback;

    private static string[] ReadList(JsonElement owner, string name) =>
        owner.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.Array
            ? value.EnumerateArray().Select(item => item.GetString() ?? "").ToArray()
            : [];

    // ---- one start of the app: the entries that are on the same page after the same steps

    private sealed class Run : IAsyncDisposable
    {
        public Run(string pipe, string page)
        {
            Pipe = pipe;
            Page = page;
        }

        public string Pipe { get; }

        public string Page { get; }

        public AppSession? App { get; set; }

        /// <summary>The steps that open the entries of the group (a tab of the settings window); taken again after the app is started again.</summary>
        public string[] Open { get; set; } = [];

        public SecondWindow? Second { get; set; }

        public SubscriptionServer? Server { get; set; }

        /// <summary>The server and the connections held open through the engine (the list of connections is searchable only with some).</summary>
        public List<IDisposable> Held { get; } = [];

        public async ValueTask DisposeAsync()
        {
            foreach (var item in Held)
            {
                try
                {
                    item.Dispose();
                }
                catch (Exception error) when (error is SocketException or ObjectDisposedException)
                {
                    // Closed already.
                }
            }
            App?.Dispose();
            if (Second is not null)
            {
                await Second.DisposeAsync();
            }
            Server?.Dispose();
        }
    }

    /// <summary>Stops a listener or closes the connections a group holds open.</summary>
    private sealed class Stopper : IDisposable
    {
        private readonly object target;

        public Stopper(object target) => this.target = target;

        public void Dispose()
        {
            if (target is TcpListener listener)
            {
                listener.Stop();
            }
            else if (target is List<TcpClient> clients)
            {
                lock (clients)
                {
                    foreach (var client in clients)
                    {
                        client.Dispose();
                    }
                }
            }
        }
    }

    private static AppSession StartApp(Run run)
    {
        // The pages the app has no section for (first start, system) are looked at from the first page.
        // The settings are a window of their own: the app opens it over the main window for this page.
        var page = run.Page == Sections.Settings || Sections.Find(run.Page) is not null ? run.Page : Sections.Overview;
        return AppSession.Start("--language", "en", "--page", page, "--pipe", run.Pipe);
    }

    /// <summary>Presses the buttons that open the entries of a group, one after the other.</summary>
    private static void TakeSteps(AppSession app, string[] steps)
    {
        foreach (var step in steps)
        {
            var button = WaitForElement(app, step);
            if (button is not null && button.TryGetCurrentPattern(SelectionItemPattern.Pattern, out var selection))
            {
                // A tab of a selector bar is chosen, not pressed.
                ((SelectionItemPattern)selection).Select();
            }
            else if (button is not null && button.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke))
            {
                ((InvokePattern)invoke).Invoke();
            }
            else
            {
                throw new InvalidOperationException($"the step '{step}' that opens the entries could not be taken");
            }
            Thread.Sleep(500);
        }
    }

    private static async Task CheckGroupAsync(
        string pipe,
        List<Entry> members,
        string[] markers,
        List<Outcome> outcomes,
        List<(string Where, string Marker)> placeholders)
    {
        var first = members[0];
        var strings = Strings.For(Strings.English);
        await using var run = new Run(pipe, first.Page);
        // "no_core": a pipe nobody listens on, so the page shows what it says when there is no service (Overview.Detail).
        var noCore = first.Needs.Contains("no_core");
        var run2 = noCore ? new Run("AnixOpsNet.Parity." + Guid.NewGuid().ToString("N"), first.Page) : run;
        var app = StartApp(run2);
        run.App = app;
        SecondWindow? second = null;
        if (!noCore)
        {
            WaitUntil(() => Snapshot(app).TryGetValue("Core.Status", out var status)
                && status.Current.Name.StartsWith(CoreTests.ConnectedPrefix(strings), StringComparison.Ordinal), CoreWait);

            // Opened after the app, so that the service asks this window, not the app, to change the user's proxy settings.
            second = await SecondWindow.JoinAsync(pipe);
            run.Second = second;
        }
        var needs = first.Needs;
        run.Open = first.Open;
        try
        {
            if (second is not null && (needs.Contains("direct_egress") || needs.Contains("connected") || needs.Contains("tun")))
            {
                await second.AskAsync("set_direct_egress", """{ "enabled": true }""");
            }
            if (second is not null && needs.Contains("nodes"))
            {
                await second.AskAsync("import_subscription", JsonSerializer.Serialize(new { location = FirstNode + "\n" + SecondNode }));
            }
            if (second is not null && needs.Contains("subscription"))
            {
                var server = new SubscriptionServer(_ => FirstNode + "\n" + SecondNode);
                run.Server = server;
                await second.AskAsync("import_subscription", JsonSerializer.Serialize(new { location = server.Link }));
            }
            if (second is not null && needs.Contains("groups"))
            {
                // The button of the policy groups is only on the page when the subscription in use has groups.
                var routed = new SubscriptionServer(_ => Routed);
                run.Server = routed;
                await second.AskAsync("import_subscription", JsonSerializer.Serialize(new { location = routed.Link }));
            }
            if (second is not null && (needs.Contains("connected") || needs.Contains("tun")))
            {
                await second.AskAsync("connect");
            }
            if (second is not null && first.Open.Contains("overview.connections.open"))
            {
                // The list of connections turns its search off while the core lists none: a connected engine alone is
                // not enough. Hold two connections open through it (as ConnectionsTests does) and wait until the core
                // lists them, before the dialog is opened.
                var proxy = IPEndPoint.Parse(second.Proxy.Read().Server);
                var listener = new TcpListener(IPAddress.Loopback, 0);
                listener.Start();
                run.Held.Add(new Stopper(listener));
                var accepted = new List<TcpClient>();
                run.Held.Add(new Stopper(accepted));
                _ = Task.Run(async () =>
                {
                    try
                    {
                        while (true)
                        {
                            var client = await listener.AcceptTcpClientAsync();
                            lock (accepted)
                            {
                                accepted.Add(client);
                            }
                        }
                    }
                    catch (Exception error) when (error is SocketException or ObjectDisposedException)
                    {
                        // The group is over.
                    }
                });
                var port = ((IPEndPoint)listener.LocalEndpoint).Port;
                run.Held.Add(ConnectionsTests.Through(proxy, "127.0.0.1", port));
                run.Held.Add(ConnectionsTests.Through(proxy, "localhost", port));
                var heldTargets = new[] { $"127.0.0.1:{port}", $"localhost:{port}" };
                var listedBy = DateTime.UtcNow + CoreWait;
                while (true)
                {
                    var targets = Connections.Read(await second.AskAsync(Connections.Command, Connections.Args("").GetRawText()))
                        .Open.Select(connection => connection.Target).ToList();
                    if (heldTargets.All(targets.Contains))
                    {
                        break;
                    }
                    if (DateTime.UtcNow >= listedBy)
                    {
                        throw new InvalidOperationException($"the core lists [{string.Join(", ", targets)}], expected {string.Join(" and ", heldTargets)}");
                    }
                    await Task.Delay(100);
                }
            }
            if (second is not null && needs.Contains("tun"))
            {
                // The state the gateway needs (a connected engine in TUN mode, with the rights to change the forwarding
                // settings, which the service of the runner has): the switch makes the Wintun adapter, as the window's own
                // TUN switch does (OverviewTests). Waited for by the core's own answer, which is what the gateway's page reads.
                await second.AskAsync("set_tun_mode", """{ "enabled": true }""");
                var ready = DateTime.UtcNow + CoreWait;
                while (true)
                {
                    var status = await second.AskAsync("gateway_status");
                    // Available is the connection's side (connected, TUN, rights); the local network is the machine's: turning the
                    // gateway on is refused (error.gateway_no_lan) without a physical adapter with a private IPv4 address.
                    var lan = status.ValueKind == JsonValueKind.Object && status.TryGetProperty("lanAddresses", out var addresses)
                        && addresses.ValueKind == JsonValueKind.Array && addresses.GetArrayLength() > 0;
                    if (status.ValueKind == JsonValueKind.Object && status.TryGetProperty("available", out var available) && available.ValueKind == JsonValueKind.True && lan)
                    {
                        break;
                    }
                    if (DateTime.UtcNow > ready)
                    {
                        throw new TimeoutException($"the gateway never became available in TUN mode with a local network: {status}\n{Adapters()}");
                    }
                    await Task.Delay(500);
                }
            }

            TakeSteps(app, first.Open);

            // Whatever has not appeared within the patience is missing.
            var wanted = members.Select(entry => entry.Locator).ToHashSet(StringComparer.Ordinal);
            Dictionary<string, AutomationElement> seen = Snapshot(app);
            var deadline = DateTime.UtcNow + Settle;
            var pressed = DateTime.UtcNow;
            while (!wanted.IsSubsetOf(seen.Keys) && DateTime.UtcNow < deadline)
            {
                Thread.Sleep(500);
                seen = Snapshot(app);
                // A press on a row's button while the page is still redrawing the rows is not taken (the row it was on is
                // replaced), as the page's own tests know: when none of the entries is there yet, the steps are taken again.
                if (first.Open.Length > 0 && !wanted.Overlaps(seen.Keys) && DateTime.UtcNow - pressed > TimeSpan.FromSeconds(3))
                {
                    TakeSteps(app, first.Open);
                    pressed = DateTime.UtcNow;
                    seen = Snapshot(app);
                }
            }

            var onPage = PlaceholdersOn(app, markers);
            foreach (var marker in onPage)
            {
                placeholders.Add(($"window:{first.Page}", marker));
            }

            var toggles = new List<Entry>();
            foreach (var entry in members)
            {
                var problems = Probe(app, entry, seen);
                if (onPage.Count > 0 && first.Open.Length == 0)
                {
                    problems.Add($"the page shows a placeholder ('{onPage[0]}')");
                }
                outcomes.Add(new Outcome(entry, problems));
                if (problems.Count == 0 && entry.AckType is "toggle" or "watch")
                {
                    toggles.Add(entry);
                }
            }

            // The core's receipt of a command, after everything else was looked at (it restarts the app).
            foreach (var entry in toggles)
            {
                var problem = entry.AckType == "watch"
                    ? AckWatch(run, entry, strings)
                    : AckToggle(run, entry);
                if (problem is not null)
                {
                    outcomes.First(done => done.Entry == entry).Problems.Add(problem);
                }
            }
        }
        finally
        {
            if (second is not null && (needs.Contains("connected") || needs.Contains("direct_egress") || needs.Contains("tun")))
            {
                try
                {
                    await second.AskAsync("disconnect");
                    if (needs.Contains("tun"))
                    {
                        // The service is shared by the groups: TUN mode is saved, so the next group must not start in it.
                        await second.AskAsync("set_tun_mode", """{ "enabled": false }""");
                    }
                }
                catch (Exception problem) when (problem is RefusedException or ChannelClosedException or TimeoutException)
                {
                    // Not connected, or the service is gone: nothing to put back.
                }
            }
        }
    }

    // ---- what is on the screen

    private static Dictionary<string, AutomationElement> Snapshot(AppSession app)
    {
        var map = new Dictionary<string, AutomationElement>(StringComparer.Ordinal);
        foreach (var element in app.Elements())
        {
            string id;
            try
            {
                id = element.Current.AutomationId;
            }
            catch (ElementNotAvailableException)
            {
                continue;
            }
            if (id.Length > 0 && !map.ContainsKey(id))
            {
                map[id] = element;
            }
        }
        return map;
    }

    private static AutomationElement? WaitForElement(AppSession app, string automationId)
    {
        AutomationElement? found = null;
        WaitUntil(() => Snapshot(app).TryGetValue(automationId, out found), TimeSpan.FromSeconds(20), throwOnTimeout: false);
        return found;
    }

    private static void WaitUntil(Func<bool> done, TimeSpan patience, bool throwOnTimeout = true)
    {
        var deadline = DateTime.UtcNow + patience;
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
                // The tree changed under the question; ask again.
            }
            if (DateTime.UtcNow > deadline)
            {
                if (throwOnTimeout)
                {
                    throw new TimeoutException($"nothing happened within {patience.TotalSeconds:0} s");
                }
                return;
            }
            Thread.Sleep(100);
        }
    }

    /// <summary>The placeholder wording the window shows: a notice with the preview sentence, or the notice's own id.</summary>
    private static List<string> PlaceholdersOn(AppSession app, string[] markers)
    {
        var found = new List<string>();
        foreach (var element in app.Elements())
        {
            try
            {
                var name = element.Current.Name ?? "";
                var id = element.Current.AutomationId ?? "";
                foreach (var marker in markers)
                {
                    if ((name == marker || id == marker || (name.Length > 0 && marker.Length > 12 && name.Contains(marker, StringComparison.Ordinal)))
                        && !found.Contains(marker))
                    {
                        found.Add(marker);
                    }
                }
            }
            catch (ElementNotAvailableException)
            {
                // Gone while it was looked at.
            }
        }
        return found;
    }

    // ---- one entry

    private static List<string> Probe(AppSession app, Entry entry, Dictionary<string, AutomationElement> seen)
    {
        var problems = new List<string>();
        if (!seen.TryGetValue(entry.Locator, out var element))
        {
            problems.Add($"no element with the automation id '{entry.Locator}' on the '{entry.Page}' page");
            return problems;
        }
        try
        {
            if (!element.Current.IsEnabled && entry.Enabled != "conditional")
            {
                // A control the window turns off only while the core is busy (a subscription's row is off while it is
                // being downloaded, which the import of the group's data starts) is not a control that is disabled:
                // give the busy period a bounded time to end. One that stays off still fails below.
                AutomationElement? renewed = null;
                WaitUntil(
                    () => Snapshot(app).TryGetValue(entry.Locator, out renewed) && renewed.Current.IsEnabled,
                    EnableWait,
                    throwOnTimeout: false);
                if (renewed is not null && renewed.Current.IsEnabled)
                {
                    element = renewed;
                }
            }
            var current = element.Current;
            var operable = entry.Kind is "button" or "switch" or "field" or "choice" or "link" or "list" or "shortcut";
            if (entry.Kind is "button" or "switch" or "field" or "choice" or "link" && string.IsNullOrWhiteSpace(current.Name))
            {
                problems.Add("it has no accessible name");
            }
            if (!current.IsEnabled)
            {
                if (entry.Enabled != "conditional")
                {
                    problems.Add("it is disabled");
                }
            }
            else if (operable && !current.IsKeyboardFocusable && !HasPattern(element))
            {
                problems.Add("it cannot be reached with the keyboard or through UI Automation");
            }
            if (entry.Kind == "shortcut")
            {
                var accelerator = current.AcceleratorKey ?? "";
                foreach (var key in entry.Accelerator.Split(new[] { ',', '/' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
                {
                    if (!accelerator.Contains(key, StringComparison.OrdinalIgnoreCase))
                    {
                        problems.Add($"its accelerator key '{accelerator}' does not name '{key}'");
                    }
                }
            }
            if (entry.Kind == "switch" && !element.TryGetCurrentPattern(TogglePattern.Pattern, out _))
            {
                problems.Add("a switch must offer the toggle pattern");
            }
        }
        catch (ElementNotAvailableException)
        {
            problems.Add("the element went away while it was checked");
        }
        return problems;
    }

    private static bool HasPattern(AutomationElement element) =>
        element.TryGetCurrentPattern(InvokePattern.Pattern, out _)
        || element.TryGetCurrentPattern(TogglePattern.Pattern, out _)
        || element.TryGetCurrentPattern(ValuePattern.Pattern, out _)
        || element.TryGetCurrentPattern(SelectionItemPattern.Pattern, out _)
        || element.TryGetCurrentPattern(SelectionPattern.Pattern, out _)
        || element.TryGetCurrentPattern(ExpandCollapsePattern.Pattern, out _);

    private static List<string> CheckProtocol(Entry entry)
    {
        // anixops:// links: the installer registers the scheme for the user's links to open the app.
        using var key = Registry.ClassesRoot.OpenSubKey(entry.Locator.Replace("://", "", StringComparison.Ordinal));
        if (key is null || key.GetValue("URL Protocol") is null)
        {
            return [$"the URL scheme '{entry.Locator}' is not registered"];
        }
        return [];
    }

    // ---- the core's receipt

    /// <summary>Presses the control and waits for the state the core answers with, then presses it again.</summary>
    private static string? AckWatch(Run run, Entry entry, Strings strings)
    {
        var app = run.App!;
        var expected = strings[entry.AckExpect];
        WaitUntil(() => Snapshot(app).TryGetValue(entry.Locator, out var button) && button.Current.IsEnabled, CoreWait, throwOnTimeout: false);
        var control = WaitForElement(app, entry.Locator);
        if (control is null || !control.TryGetCurrentPattern(InvokePattern.Pattern, out var invoke))
        {
            return "it cannot be pressed through UI Automation";
        }
        ((InvokePattern)invoke).Invoke();
        var reached = false;
        WaitUntil(
            () => reached = Snapshot(app).TryGetValue(entry.AckTarget, out var watched) && watched.Current.Name == expected,
            CoreWait,
            throwOnTimeout: false);
        if (!reached)
        {
            return $"the core did not answer the command: '{entry.AckTarget}' never read '{expected}'";
        }
        // Put it back so that the next entry starts from the state it found.
        var again = WaitForElement(app, entry.Locator);
        if (again is not null && again.TryGetCurrentPattern(InvokePattern.Pattern, out var undo))
        {
            ((InvokePattern)undo).Invoke();
        }
        return null;
    }

    /// <summary>The notice of the settings window and the core's gateway answer, for a switch that went back.</summary>
    private static string WhatTheWindowSays(Run run)
    {
        try
        {
            var notice = Snapshot(run.App!).TryGetValue("Settings.Notice", out var element) ? element.Current.Name : "(no notice)";
            var status = run.Second is null ? "(no second window)" : run.Second.AskAsync("gateway_status").GetAwaiter().GetResult().ToString();
            return $"notice '{notice}'; gateway_status {status}";
        }
        catch (Exception problem) when (problem is InvalidOperationException or TimeoutException or RefusedException or ChannelClosedException or ElementNotAvailableException)
        {
            return $"(could not read it: {problem.Message})";
        }
    }

    /// <summary>The adapters of the machine, as the gateway would judge them (physical, type, addresses), for the log.</summary>
    private static string Adapters()
    {
        try
        {
            using var shell = System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = "-NoProfile -Command \"Get-NetAdapter -IncludeHidden | Select-Object Name,InterfaceDescription,ifIndex,InterfaceType,HardwareInterface,ConnectorPresent,Status | Format-Table -AutoSize | Out-String -Width 200; Get-NetIPAddress -AddressFamily IPv4 | Select-Object InterfaceAlias,IPAddress | Format-Table -AutoSize | Out-String -Width 200\"",
                RedirectStandardOutput = true,
                UseShellExecute = false,
            })!;
            var text = shell.StandardOutput.ReadToEnd();
            shell.WaitForExit(15000);
            return text;
        }
        catch (Exception problem) when (problem is System.ComponentModel.Win32Exception or InvalidOperationException or IOException)
        {
            return $"(adapters unknown: {problem.Message})";
        }
    }

    private static ToggleState StateOf(AppSession app, string locator)
    {
        // A switch that belongs to the engine is enabled once the page has learned the engine's state; wait for that, as for a button.
        WaitUntil(() => Snapshot(app).TryGetValue(locator, out var found) && found.Current.IsEnabled, TimeSpan.FromSeconds(20), throwOnTimeout: false);
        var element = WaitForElement(app, locator) ?? throw new InvalidOperationException($"'{locator}' is gone");
        if (!element.TryGetCurrentPattern(TogglePattern.Pattern, out var pattern))
        {
            throw new InvalidOperationException($"'{locator}' offers no toggle pattern");
        }
        return ((TogglePattern)pattern).Current.ToggleState;
    }

    private static void Flip(AppSession app, string locator)
    {
        var element = WaitForElement(app, locator) ?? throw new InvalidOperationException($"'{locator}' is gone");
        if (!element.TryGetCurrentPattern(TogglePattern.Pattern, out var pattern))
        {
            throw new InvalidOperationException($"'{locator}' offers no toggle pattern");
        }
        ((TogglePattern)pattern).Toggle();
    }

    /// <summary>What the core says about the gateway: on, off, or nothing it can read.</summary>
    private static bool? GatewayOn(SecondWindow second)
    {
        var status = second.AskAsync("gateway_status").GetAwaiter().GetResult();
        return status.ValueKind == JsonValueKind.Object && status.TryGetProperty("on", out var on)
            && on.ValueKind is JsonValueKind.True or JsonValueKind.False ? on.ValueKind == JsonValueKind.True : null;
    }

    /// <summary>
    /// Switches it, waits for it to show the new state, and, as a window that was started again reads its state from the
    /// core only, checks that the state stayed. Then switches it back.
    /// </summary>
    private static string? AckToggle(Run run, Entry entry)
    {
        try
        {
            var before = StateOf(run.App!, entry.Locator);
            Flip(run.App!, entry.Locator);
            var changed = false;
            WaitUntil(() => changed = StateOf(run.App!, entry.Locator) != before, TimeSpan.FromSeconds(30), throwOnTimeout: false);
            if (!changed)
            {
                return "the switch did not change its state when it was switched: " + WhatTheWindowSays(run);
            }
            if (entry.Needs.Contains("tun"))
            {
                if (run.Second is not { } second)
                {
                    return "no window to ask the core whether the gateway is on";
                }
                // The gateway's switch moves when it is pressed and moves back when the core refuses; its state alone is
                // no proof. The core has to report the gateway on before the press counts.
                var wanted = before != ToggleState.On;
                var reported = false;
                WaitUntil(() => reported = GatewayOn(second) == wanted, CoreWait, throwOnTimeout: false);
                if (!reported)
                {
                    return "the core did not turn the gateway " + (wanted ? "on" : "off") + ": " + WhatTheWindowSays(run);
                }
            }
            if (entry.AckPersist)
            {
                run.App!.Dispose();
                run.App = StartApp(run);
                var strings = Strings.For(Strings.English);
                var restarted = run.App!;
                WaitUntil(() => Snapshot(restarted).TryGetValue("Core.Status", out var status)
                    && status.Current.Name.StartsWith(CoreTests.ConnectedPrefix(strings), StringComparison.Ordinal), CoreWait);
                TakeSteps(restarted, run.Open);
                if (StateOf(restarted, entry.Locator) == before)
                {
                    Flip(restarted, entry.Locator);
                    return "the core did not keep the state: a window started again reads the old one";
                }
            }
            Flip(run.App!, entry.Locator);
            var restored = false;
            WaitUntil(() => restored = StateOf(run.App!, entry.Locator) == before, TimeSpan.FromSeconds(30), throwOnTimeout: false);
            return restored ? null : "the switch could not be put back";
        }
        catch (Exception problem) when (problem is InvalidOperationException or TimeoutException or RefusedException or ChannelClosedException)
        {
            return $"the switch could not be checked: {problem.Message}";
        }
    }
}

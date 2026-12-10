using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The list of subscriptions without a window. The same checks as the Linux window's
/// (apps/linux-native/src/subscriptions.rs), so that both read the core's answer and draw the rows the same
/// way.
/// </summary>
public sealed class SubscriptionsTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);

    private static readonly DateTime Now = new(2026, 12, 8, 4, 9, 0, DateTimeKind.Utc);

    private static List<JsonElement> Cases()
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "cases.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        return document.RootElement.EnumerateArray()
            .Where(sample => sample.GetProperty("command").GetString() == "view.subscriptions")
            .Select(sample => sample.Clone())
            .ToList();
    }

    [Fact]
    public void TheUpdateTimeIsSaidAsHowLongAgoNotAsAUtcStamp()
    {
        var now = new DateTime(2026, 12, 8, 4, 9, 0, DateTimeKind.Utc);
        Assert.Equal("2 h ago", Subscriptions.UpdatedAgo(English, "2026-12-08 02:09 UTC", now));
        Assert.Equal("2 小时前", Subscriptions.UpdatedAgo(Chinese, "2026-12-08 02:09 UTC", now));
        Assert.Equal("2026-11-15 12:00", Subscriptions.UpdatedAgo(English, "2026-11-15 12:00", now));
    }

    [Fact]
    public void ARowSaysWhenItWasUpdatedAsHowLongAgo()
    {
        var one = new Subscription("a", "A", Updated: "2026-12-08 02:09 UTC");
        Assert.Equal("Updated 2 h ago", Subscriptions.Show(English, [one], [], Now)[0].Details);
        Assert.Equal("更新于 2 小时前", Subscriptions.Show(Chinese, [one], [], Now)[0].Details);
    }

    [Fact]
    public void ASubscriptionAnEarlierVersionImportedSaysWhatToDo()
    {
        using var document = JsonDocument.Parse("""
            { "subscriptions": [
                { "id": "a", "refreshable": true, "needsReimport": true },
                { "id": "b", "refreshable": false, "needsReimport": true },
                { "id": "c", "refreshable": true } ] }
            """);
        var read = Subscriptions.Read(document.RootElement);
        Assert.True(read[0].NeedsReimport);
        Assert.False(read[2].NeedsReimport);
        var rows = Subscriptions.Show(Chinese, read, Array.Empty<string>(), Now);
        Assert.Equal("由旧版本导入：更新后证书固定才会生效", rows[0].NeedsReimport);
        Assert.Equal("由旧版本导入：重新导入后证书固定才会生效", rows[1].NeedsReimport);
        Assert.Null(rows[2].NeedsReimport);
    }

    private static IReadOnlyList<Subscription> Sample(int index) => Subscriptions.Read(Cases()[index].GetProperty("answer"));

    private static string? Text(JsonElement row, string name) =>
        row.GetProperty(name).ValueKind == JsonValueKind.String ? row.GetProperty(name).GetString() : null;

    private static ulong? Number(JsonElement row, string name) =>
        row.GetProperty(name).ValueKind == JsonValueKind.Number ? row.GetProperty(name).GetUInt64() : null;

    [Fact]
    public void EverySampleAnswerIsRead()
    {
        var cases = Cases();
        Assert.True(cases.Count >= 3, "the subscription samples are missing");
        foreach (var sample in cases)
        {
            var answer = sample.GetProperty("answer");
            var rows = answer.GetProperty("subscriptions").EnumerateArray().ToList();
            var read = Subscriptions.Read(answer);
            Assert.Equal(rows.Count, read.Count);
            foreach (var (row, subscription) in rows.Zip(read))
            {
                Assert.Equal(row.GetProperty("id").GetString(), subscription.Id);
                Assert.Equal(row.GetProperty("name").GetString(), subscription.Name);
                Assert.Equal(row.GetProperty("pasted").GetBoolean(), subscription.Pasted);
                Assert.Equal(row.GetProperty("refreshable").GetBoolean(), subscription.Refreshable);
                Assert.Equal(Number(row, "nodes"), subscription.Nodes);
                Assert.Equal(Text(row, "updated"), subscription.Updated);
                Assert.Equal(Text(row, "error"), subscription.Error);
                Assert.Equal(Number(row, "used"), subscription.Used);
                Assert.Equal(Number(row, "total"), subscription.Total);
                Assert.Equal(Text(row, "expireDate"), subscription.ExpireDate);
                Assert.Equal(row.GetProperty("expired").GetBoolean(), subscription.Expired);
            }
        }
    }

    [Theory]
    [InlineData("null")]
    [InlineData("{}")]
    [InlineData("[]")]
    [InlineData("""{ "subscriptions": "many" }""")]
    public void AnAnswerThatSaysNothingReadsAsNoSubscriptions(string answer)
    {
        using var document = JsonDocument.Parse(answer);
        Assert.Empty(Subscriptions.Read(document.RootElement));
    }

    [Fact]
    public void ARowThatSaysNothingIsStillARow()
    {
        using var document = JsonDocument.Parse("""{ "subscriptions": [{}] }""");
        Assert.Equal(new[] { new Subscription("", "") }, Subscriptions.Read(document.RootElement));
    }

    [Fact]
    public void ARowSaysWhatIsKnownInOneLine()
    {
        var before = Sample(0);
        var rows = Subscriptions.Show(English, before, [], Now);
        Assert.Equal(
            new SubscriptionRow(
                "s1",
                "One",
                "12 nodes · Updated 2026-11-15 12:00 · 1000 B of 4.9 KB used · Expires 2033-05-18",
                Error: null,
                Update: "Update",
                Enabled: true,
                Name: "One",
                Selected: true,
                IntervalHours: 24,
                CanSetInterval: true),
            rows[0]);
        // Nothing known but why the last update did not work.
        Assert.Equal("other.example", rows[1].Title);
        Assert.Equal("", rows[1].Details);
        Assert.Equal("The last update did not work: the server answered 403", rows[1].Error);
        // Pasted links: this window's wording for the name, nothing to download again, and no name of
        // their own to start a new one from.
        Assert.Equal("Pasted links", rows[2].Title);
        Assert.Equal("2 nodes · Updated 2026-11-15 12:02 · 7 B used", rows[2].Details);
        Assert.Null(rows[2].Update);
        Assert.Equal("", rows[2].Name);
        Assert.Equal("粘贴的链接", Subscriptions.Show(Chinese, before, [], Now)[2].Title);

        // The same subscription one second later: the day has come.
        var after = Sample(1);
        Assert.Equal(
            "12 个节点 · 更新于 2026-11-15 12:00 · 已用 1000 B / 4.9 KB · 已到期",
            Subscriptions.Show(Chinese, after, [], Now)[0].Details);
    }

    [Fact]
    public void ASubscriptionTheCoreIsWorkingOnCannotBeAskedAgain()
    {
        var rows = Subscriptions.Show(English, Sample(0), ["s1"], Now);
        Assert.Equal("Updating", rows[0].Update);
        Assert.False(rows[0].Enabled);
        // The others do not wait for it.
        Assert.Equal("Update", rows[1].Update);
        Assert.True(rows[1].Enabled);
        Assert.True(rows[2].Enabled);
    }

    [Fact]
    public void ChangesNameTheCoresCommands()
    {
        var update = new SubscriptionChange(SubscriptionChangeKind.Update, "s1");
        Assert.Equal("update_subscription_source", update.Command);
        Assert.Equal("""{"id":"s1"}""", update.Args().GetRawText());
        var rename = new SubscriptionChange(SubscriptionChangeKind.Rename, "s1", "Work");
        Assert.Equal("rename_subscription", rename.Command);
        Assert.Equal("""{"id":"s1","name":"Work"}""", rename.Args().GetRawText());
        var remove = new SubscriptionChange(SubscriptionChangeKind.Remove, "s1");
        Assert.Equal("remove_subscription", remove.Command);
        Assert.Equal("""{"id":"s1"}""", remove.Args().GetRawText());
    }

    [Fact]
    public void UsingASubscriptionAndSettingItsIntervalNameTheCoresCommands()
    {
        var use = new SubscriptionChange(SubscriptionChangeKind.Use, "s1");
        Assert.Equal("select_subscription", use.Command);
        Assert.Equal("""{"id":"s1"}""", use.Args().GetRawText());
        var interval = new SubscriptionChange(SubscriptionChangeKind.Interval, "s1", Hours: 12);
        Assert.Equal("set_subscription_interval", interval.Command);
        Assert.Equal("""{"id":"s1","hours":12}""", interval.Args().GetRawText());
    }

    [Fact]
    public void TheIntervalsOfferedKeepAServerChosenOne()
    {
        Assert.Equal(Subscriptions.IntervalPresets, Subscriptions.IntervalChoices(24));
        Assert.Equal(new uint[] { 0, 1, 3, 5, 6, 12, 24, 48, 72, 168 }, Subscriptions.IntervalChoices(5));
        Assert.Equal("By hand", Subscriptions.IntervalLabel(English, 0));
        Assert.Equal("Every 6 hours", Subscriptions.IntervalLabel(English, 6));
        Assert.Equal("Every 2 days", Subscriptions.IntervalLabel(English, 48));
        Assert.Equal("Every hour", Subscriptions.IntervalLabel(English, 1));
        Assert.Equal("Every day", Subscriptions.IntervalLabel(English, 24));
        Assert.Equal("Every week", Subscriptions.IntervalLabel(English, 168));
    }
}

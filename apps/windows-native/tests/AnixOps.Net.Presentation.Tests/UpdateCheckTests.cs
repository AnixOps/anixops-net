using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

public sealed class UpdateCheckTests
{
    private static JsonElement Json(string text)
    {
        using var document = JsonDocument.Parse(text);
        return document.RootElement.Clone();
    }

    private const string Pages = "https://anixops.github.io/anixops-net/";

    [Fact]
    public void ANewerVersionIsAvailableWithTheDownloadPage()
    {
        var state = UpdateCheck.Read(Json($$"""{"current":"1.2.0","latest":"1.3.0","newer":true,"downloadPage":"{{Pages}}"}"""));
        Assert.Equal(new UpdateState(UpdateKind.Available, "1.3.0", Pages), state);
    }

    [Fact]
    public void TheSameVersionIsCurrent()
    {
        var state = UpdateCheck.Read(Json("""{"latest":"1.2.0","newer":false}"""));
        Assert.Equal(new UpdateState(UpdateKind.Current, "1.2.0"), state);
    }

    [Theory]
    [InlineData("{}")]
    [InlineData("null")]
    [InlineData("[]")]
    [InlineData("""{"latest":"1.3.0"}""")]
    [InlineData("""{"latest":"","newer":true}""")]
    [InlineData("""{"latest":"1.3.0","newer":"yes"}""")]
    [InlineData("""{"latest":"1.3.0","newer":true}""")]
    [InlineData("""{"latest":"1.3.0","newer":true,"downloadPage":"https://evil.example/anixops-net/"}""")]
    public void AnAnswerThatIsNotOneFails(string answer)
    {
        Assert.Equal(UpdateKind.Failed, UpdateCheck.Read(Json(answer)).Kind);
    }

    [Theory]
    [InlineData("https://anixops.github.io/anixops-net/", true)]
    [InlineData("https://github.com/AnixOps/anixops-net/releases/tag/v1.3.0", true)]
    [InlineData("http://anixops.github.io/anixops-net/", false)]
    [InlineData("https://github.com/AnixOps/anixops-net/issues", false)]
    [InlineData("https://anixops.github.io/anixops-net-evil/", false)]
    [InlineData("https://anixops.github.io/anixops-net/a b", false)]
    [InlineData("https://anixops.github.io/anixops-net/\\x", false)]
    [InlineData("file:///C:/Windows/System32/calc.exe", false)]
    [InlineData("", false)]
    [InlineData(null, false)]
    public void OnlyTheProjectsPagesMayBeOpened(string? page, bool allowed)
    {
        Assert.Equal(allowed, UpdateCheck.AllowedPage(page));
    }

    [Fact]
    public void EveryStateHasWordsInEveryLanguage()
    {
        var states = new[]
        {
            new UpdateState(UpdateKind.Checking),
            new UpdateState(UpdateKind.Current, "1.2.0"),
            new UpdateState(UpdateKind.Available, "1.3.0", Pages),
            new UpdateState(UpdateKind.Failed, Error: "update.timeout: x"),
            new UpdateState(UpdateKind.Failed, Error: "update.server: x"),
            new UpdateState(UpdateKind.Failed, Error: "update.invalid: x"),
            new UpdateState(UpdateKind.Failed, Error: "update.too_large: x"),
            new UpdateState(UpdateKind.Failed, Error: "update.unreachable: x"),
            new UpdateState(UpdateKind.Failed, Error: "something else"),
        };
        foreach (var language in Strings.Languages)
        {
            var strings = Strings.For(language);
            Assert.Equal("", UpdateCheck.Words(strings, new UpdateState(UpdateKind.Idle)));
            foreach (var state in states)
            {
                var words = UpdateCheck.Words(strings, state);
                Assert.NotEmpty(words);
                Assert.DoesNotContain("{", words);
            }
            foreach (var id in new[]
            {
                "settings.update", "settings.update_check", "settings.update.status", "settings.update.open",
                "settings.update.page", "settings.update.unsigned",
            })
            {
                Assert.NotEmpty(strings[id]);
            }
        }
        var english = Strings.For(Strings.English);
        Assert.Equal("Version 1.3.0 is available", UpdateCheck.Words(english, states[2]));
        Assert.Equal("The check failed: the request timed out", UpdateCheck.Words(english, states[3]));
    }
}

using System.Text.Json;
using AnixOps.Net.Ipc;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// Whether the core service is the version of the window, and how a command that failed is worded. A portable window next
/// to an older installed service must say so instead of leaving the switches without effect.
/// </summary>
public sealed class CoreCompatTests
{
    public static IEnumerable<object[]> Languages() => Strings.Languages.Select(language => new object[] { language });

    [Theory]
    [InlineData("1.2.1", "1.2.1", false)]
    [InlineData("1.2.1", "1.2.0", true)]
    [InlineData("1.2.1", "1.2.1-rc.1", true)]
    [InlineData("1.2.1-rc.1", "1.2.1", true)]
    [InlineData("1.2.1", "1.2.10", true)]
    [InlineData("1.2.1", "1.2.1 ", true)]
    [InlineData("1.2.1", "V1.2.1", true)]
    public void VersionsAreComparedExactly(string app, string core, bool mismatch)
    {
        Assert.Equal(mismatch, CoreCompat.Mismatch(app, core));
    }

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("  ")]
    public void AnUnknownCoreVersionIsNoMismatch(string? core)
    {
        Assert.False(CoreCompat.Mismatch("1.2.1", core));
        Assert.Null(CoreCompat.WindowsNotice(Strings.For(Strings.English), "1.2.1", core));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void TheStatusLineKeepsTheCoreVersionAndMarksAMismatch(string language)
    {
        var strings = Strings.For(language);
        var agreed = CoreCompat.ConnectedText(strings, "1.2.1", "1.2.1");
        Assert.Equal(strings.Format("core.connected", "1.2.1"), agreed);

        var differs = CoreCompat.ConnectedText(strings, "1.2.1", "1.2.0");
        // Starts as the plain line does (the tests and screen readers read the prefix), and names both versions.
        Assert.StartsWith(strings.Format("core.connected", "1.2.0"), differs, StringComparison.Ordinal);
        Assert.Contains("1.2.1", differs);
        Assert.NotEqual(agreed, differs);
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void TheNoticeNamesBothVersionsAndTheWayOut(string language)
    {
        var strings = Strings.For(language);
        Assert.Null(CoreCompat.WindowsNotice(strings, "1.2.1", "1.2.1"));

        var notice = CoreCompat.WindowsNotice(strings, "1.2.1", "1.2.0");
        Assert.NotNull(notice);
        Assert.Equal(strings["core.mismatch.title"], notice.Title);
        Assert.Contains("1.2.0", notice.Message);
        Assert.Contains("1.2.1", notice.Message);
        // The installed service is updated with the matching installer; the portable window starts a core of its own.
        Assert.Contains("MSI", notice.Message);
        Assert.Contains("--pipe", notice.Message);
        Assert.Contains("README.txt", notice.Message);
    }

    [Fact]
    public void AReleaseCandidateCoreIsNotTheReleaseWindow()
    {
        // The notice says what the core reported, the suffix included.
        var notice = CoreCompat.WindowsNotice(Strings.For(Strings.English), "1.2.1", "1.2.1-rc.1");
        Assert.NotNull(notice);
        Assert.Contains("1.2.1-rc.1", notice.Message);
    }

    [Fact]
    public void EveryFailureOfAQuestionIsCaughtAndAnythingElseIsNot()
    {
        Exception[] caught =
        [
            new RefusedException("no"),
            new IOException(),
            new ChannelClosedException("closed"),
            new TimeoutException(),
            new OperationCanceledException(),
            new ObjectDisposedException("x"),
            new JsonException("shape"),
            new InvalidOperationException(),
            new KeyNotFoundException(),
            new FormatException(),
        ];
        foreach (var error in caught)
        {
            Assert.True(CoreCompat.Caught(error), error.GetType().Name);
        }
        Assert.False(CoreCompat.Caught(new NullReferenceException()));
        Assert.False(CoreCompat.Caught(new ArgumentException()));
    }

    [Fact]
    public void OnlyARefusalOrAnotherShapeStands()
    {
        Assert.True(CoreCompat.Standing(new RefusedException("no")));
        Assert.True(CoreCompat.Standing(new JsonException("shape")));
        Assert.True(CoreCompat.Standing(new KeyNotFoundException()));
        Assert.False(CoreCompat.Standing(new TimeoutException()));
        Assert.False(CoreCompat.Standing(new ChannelClosedException("closed")));
        Assert.False(CoreCompat.Standing(new OperationCanceledException()));
    }

    [Fact]
    public void OnlyAnUnknownCommandOrAnotherShapeIsAnotherVersion()
    {
        Assert.True(CoreCompat.Incompatible(new RefusedException("unknown command mitm_status")));
        Assert.True(CoreCompat.Incompatible(new JsonException("shape")));
        // The core's own reason (a feature it was built without) is not a mismatch.
        Assert.False(CoreCompat.Incompatible(new RefusedException("the mesh is not built in")));
        Assert.False(CoreCompat.Incompatible(new TimeoutException()));
    }

    [Theory]
    [MemberData(nameof(Languages))]
    public void AFailureIsWordedInTheLanguageOfTheWindow(string language)
    {
        var strings = Strings.For(language);
        Assert.Equal(strings["core.failure.unsupported"], CoreCompat.Describe(strings, new RefusedException("unknown command connect")));
        Assert.Equal(strings.Format("core.failure", "node is gone"), CoreCompat.Describe(strings, new RefusedException("node is gone")));
        Assert.Equal(strings["core.failure.timeout"], CoreCompat.Describe(strings, new TimeoutException()));
        Assert.Equal(strings["core.failure.timeout"], CoreCompat.Describe(strings, new OperationCanceledException()));
        Assert.Equal(strings["core.failure.closed"], CoreCompat.Describe(strings, new ChannelClosedException("closed")));
        Assert.Equal(strings["core.failure.closed"], CoreCompat.Describe(strings, new ObjectDisposedException("x")));
        Assert.Equal(strings["core.failure.unreadable"], CoreCompat.Describe(strings, new JsonException("shape")));
        Assert.Equal(strings["core.failure.unreadable"], CoreCompat.Describe(strings, new KeyNotFoundException()));
    }

    [Fact]
    public void AReasonHasNoLeadInOfItsOwn()
    {
        var strings = Strings.For(Strings.English);
        Assert.Equal("node is gone", CoreCompat.Reason(strings, new RefusedException("node is gone")));
        Assert.Equal(strings["core.failure.unsupported"], CoreCompat.Reason(strings, new RefusedException("unknown command x")));
    }

    [Fact]
    public void AnAnswerOfAnotherShapeReadsAsNothingKnownAndThrowsNothing()
    {
        // What an older core answers in place of the overview: the reader keeps to what it knows.
        using var document = JsonDocument.Parse("""{"unexpected": [1, 2, 3]}""");
        var read = Overview.Read(document.RootElement);
        Assert.Equal(ConnectionState.Disconnected, read.State);
        Assert.False(read.CanConnect);
        using var list = JsonDocument.Parse("[]");
        Assert.Equal(ConnectionState.Disconnected, Overview.Read(list.RootElement).State);
        using var text = JsonDocument.Parse("\"nonsense\"");
        Assert.Equal(ConnectionState.Disconnected, Overview.Read(text.RootElement).State);
    }
}

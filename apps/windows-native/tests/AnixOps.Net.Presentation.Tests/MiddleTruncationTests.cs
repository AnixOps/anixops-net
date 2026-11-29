using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The split of a host cut in the middle (AnixOps Design N12). The window's measuring and the re-cutting when it is
/// resized (AnixOps.Net.App/Controls/MiddleEllipsis.cs) are UI code and are not covered here: the UI tests see them.
/// </summary>
public sealed class MiddleTruncationTests
{
    private static Func<string, bool> Room(int characters) => candidate => candidate.Length <= characters;

    [Fact]
    public void ShortTextIsUnchanged()
    {
        Assert.Equal("par-phone.eu.mesh.internal", MiddleTruncation.Fit("par-phone.eu.mesh.internal", Room(40)));
        Assert.Equal("", MiddleTruncation.Fit("", Room(0)));
    }

    [Fact]
    public void LongTextKeepsHeadAndTail()
    {
        // Room for 11 characters: the mark and ten of the text, five from each end.
        Assert.Equal("par-p…ernal", MiddleTruncation.Fit("par-phone.eu.mesh.internal", Room(11)));
        // The head gets the odd one.
        Assert.Equal("par-p…rnal", MiddleTruncation.Fit("par-phone.eu.mesh.internal", Room(10)));
    }

    [Fact]
    public void NothingFitsLeavesTheMark()
    {
        Assert.Equal("…", MiddleTruncation.Fit("par-phone.eu.mesh.internal", Room(1)));
    }

    [Fact]
    public void ChineseIsCutBetweenCharacters()
    {
        Assert.Equal("欧洲区…称很长", MiddleTruncation.Fit("欧洲区域内网主机名称很长", Room(7)));
    }

    [Fact]
    public void NeverSplitsASurrogatePair()
    {
        // Each "𠮷" is two UTF-16 units; a room of 6 units keeps two of them and the mark, not a half.
        Assert.Equal("𠮷…𠮷", MiddleTruncation.Fit("𠮷𠮷𠮷𠮷𠮷𠮷", Room(6)));
        // A letter with a combining mark is one character too.
        Assert.Equal("e\u0301…e\u0301", MiddleTruncation.Fit("e\u0301e\u0301e\u0301e\u0301", Room(5)));
    }
}

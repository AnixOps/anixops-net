using System.Globalization;
using System.Text;

namespace AnixOps.Net.Presentation;

/// <summary>
/// Truncation in the middle for hosts, addresses and paths (AnixOps Design N12): the start tells which one it is and
/// the end tells which of a family, so both are kept and the middle is dropped. Names are cut at the end instead.
/// The window measures the text; this decides what to keep, so it can be tested without a window.
/// </summary>
public static class MiddleTruncation
{
    /// <summary>The mark that stands for what was left out.</summary>
    public const string Mark = "…";

    /// <summary>
    /// The text itself when it fits; otherwise its head and its tail with <see cref="Mark"/> between them, as many
    /// characters as still fit, the head getting the odd one. Never splits a user-perceived character (a surrogate
    /// pair, a combined sequence), so the result is valid text. Shows only <see cref="Mark"/> when nothing else fits.
    /// <paramref name="fits"/> says whether a candidate fits the room; a longer candidate fits no better than a shorter one.
    /// </summary>
    public static string Fit(string text, Func<string, bool> fits)
    {
        if (text.Length == 0 || fits(text))
        {
            return text;
        }
        var parts = Elements(text);
        // The most characters to keep (all but one) that still fit; 0 keeps none.
        int low = 0, high = parts.Count - 1;
        while (low < high)
        {
            var middle = (low + high + 1) / 2;
            if (fits(Join(parts, middle)))
            {
                low = middle;
            }
            else
            {
                high = middle - 1;
            }
        }
        return Join(parts, low);
    }

    private static string Join(List<string> parts, int keep)
    {
        var head = (keep + 1) / 2;
        var tail = keep - head;
        var builder = new StringBuilder();
        for (var index = 0; index < head; index++)
        {
            builder.Append(parts[index]);
        }
        builder.Append(Mark);
        for (var index = parts.Count - tail; index < parts.Count; index++)
        {
            builder.Append(parts[index]);
        }
        return builder.ToString();
    }

    private static List<string> Elements(string text)
    {
        var parts = new List<string>();
        var elements = StringInfo.GetTextElementEnumerator(text);
        while (elements.MoveNext())
        {
            parts.Add((string)elements.Current);
        }
        return parts;
    }
}

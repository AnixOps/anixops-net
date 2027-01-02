using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>受管接入: every state of the shared layer's samples can be shown in every language.</summary>
public sealed class MeshManagedTests
{
    [Fact]
    public void EveryStateOfTheSharedSamplesIsShown()
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "mesh_managed.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        var samples = document.RootElement.EnumerateArray().ToList();
        Assert.NotEmpty(samples);
        foreach (var strings in Strings.Languages.Select(Strings.For))
        {
            foreach (var sample in samples)
            {
                var view = sample.GetProperty("answer");
                var shown = MeshManaged.Read(strings, view);
                Assert.Equal(view.GetProperty("visible").GetBoolean(), shown is not null);
                if (shown is null)
                {
                    continue;
                }
                Assert.NotEmpty(shown.Status);
                Assert.Equal(view.GetProperty("canJoin").GetBoolean(), shown.CanJoin);
                Assert.Equal(view.GetProperty("networks").GetArrayLength(), shown.Networks.Count);
                Assert.All(shown.Networks, network => Assert.NotEmpty(network.Lines));
                Assert.All(shown.Networks, network => Assert.Contains(network.Id, network.Confirm?.Title ?? network.Id));
            }
        }
    }

    [Fact]
    public void EveryDemoVariantFindsItsSample()
    {
        var strings = Strings.For(Strings.English);
        Assert.All(MeshManagedDemo.Variants, variant =>
        {
            Assert.Contains(variant, MeshDemo.Variants);
            Assert.NotNull(MeshManaged.Read(strings, MeshManagedDemo.Answer(variant)!.Value));
        });
    }

    [Fact]
    public void AnUnknownRefusalIsThePlainSentence()
    {
        var strings = Strings.For(Strings.English);
        Assert.Equal(strings["mesh.managed.error.other"], MeshManaged.Refusal(strings, "nope"));
    }
}

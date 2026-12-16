using System.Text.Json;
using System.Text.Json.Nodes;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>
/// The shared layer's samples of the address plan and of the address acquisition, without a window: what the network
/// form sends and reads back, and the banner written from an acquiring device, in Chinese, Traditional Chinese and
/// English. Moved out of <see cref="MeshTests"/> unchanged to keep that file under the size limit.
/// </summary>
public sealed class MeshAddressPlanTests
{
    private static readonly Strings English = Strings.For(Strings.English);
    private static readonly Strings Chinese = Strings.For(Strings.Chinese);
    private static readonly Strings Traditional = Strings.For(Strings.TraditionalChinese);

    private static List<JsonElement> Cases(string command)
    {
        var file = Path.Combine(AppContext.BaseDirectory, "fixtures", "view", "cases.json");
        using var document = JsonDocument.Parse(File.ReadAllText(file));
        return document.RootElement.EnumerateArray()
            .Where(sample => sample.GetProperty("command").GetString() == command)
            .Select(sample => sample.Clone())
            .ToList();
    }

    // The shared layer's own samples of view.address_plan: what the form sends, and what it reads back.
    [Fact]
    public void TheAddressPlanSamplesAreWhatTheFormSendsAndReads()
    {
        var samples = Cases("view.address_plan");
        Assert.NotEmpty(samples);
        foreach (var sample in samples)
        {
            var args = sample.GetProperty("args");
            bool? standard = args.TryGetProperty("standard", out var chosen) ? chosen.GetBoolean() : null;
            var form = new MeshNetworkForm("lab", "s", "a.example", args.GetProperty("address").GetString()!, standard)
            {
                Range = args.GetProperty("range").GetString()!,
            };
            // The two fields go trimmed; the mode only once it is chosen.
            var sent = JsonNode.Parse(args.GetRawText())!.AsObject();
            sent["address"] = form.Address.Trim();
            sent["range"] = form.Range.Trim();
            Assert.True(JsonElement.DeepEquals(MeshControl.Element(sent), MeshControl.Plan(form)), args.GetRawText());

            var answer = sample.GetProperty("answer");
            var plan = MeshAddressPlan.Read(answer);
            Assert.Equal(answer.GetProperty("mode").GetString(), plan.Mode);
            Assert.Equal(answer.GetProperty("hintId").GetString(), plan.HintId);
            Assert.Equal(answer.GetProperty("autoAddress").GetBoolean(), plan.AutoAddress);
            var judged = form with { Plan = plan };
            if (plan.Problem is { } problem)
            {
                var expected = problem switch
                {
                    "address_missing" => MeshFormProblem.AddressMissing,
                    "range" => MeshFormProblem.Range,
                    "range_with_address" => MeshFormProblem.RangeWithAddress,
                    "auto_needs_standard" => MeshFormProblem.AutoNeedsStandard,
                    _ => MeshFormProblem.Address,
                };
                Assert.Equal(expected, judged.Validate(out _));
                Assert.Null(judged.Config());
                continue;
            }
            Assert.Equal(standard is null ? MeshFormProblem.EncryptionMissing : null, judged.Validate(out _));
            if (standard is null)
            {
                continue;
            }
            var node = judged.Config()!.Value.GetProperty("node");
            Assert.Equal(plan.Address, node.TryGetProperty("address", out var address) ? address.GetString() : null);
            Assert.Equal(plan.Range, node.TryGetProperty("auto_network", out var range) ? range.GetString() : null);
        }
    }

    [Fact]
    public void TheAcquiringSamplesAreReadIntoTheBanner()
    {
        var samples = Cases("view.address_acquiring");
        Assert.NotEmpty(samples);
        foreach (var sample in samples)
        {
            var answer = sample.GetProperty("answer");
            var acquiring = MeshAcquiring.Read(answer);
            if (answer.ValueKind == JsonValueKind.Null)
            {
                Assert.Null(acquiring);
                continue;
            }
            foreach (var strings in new[] { English, Chinese, Traditional })
            {
                var shown = acquiring!.Shown(strings);
                var reason = answer.GetProperty("reasonId").GetString();
                Assert.Equal(reason is null ? strings["mesh.joining.assigning_address"] : strings["mesh.joining.assigning_address"] + "\n" + strings[reason], shown.Text);
                Assert.Equal(answer.GetProperty("action").GetString() == "network_settings", shown.Action is not null);
            }
        }
    }
}

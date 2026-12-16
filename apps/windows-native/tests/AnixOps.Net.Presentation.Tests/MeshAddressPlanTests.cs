using System.Text.Json;
using Xunit;

namespace AnixOps.Net.Presentation.Tests;

/// <summary>What the form of 添加网络 reads from the shared layer's answer about a blank address (<c>view.address_plan</c>).</summary>
public sealed class MeshAddressPlanTests
{
    // A kernel that does not take a blank address: the shared layer says the address is missing, with the sentence for it and the
    // note that it is required; nothing about it is decided here.
    [Fact]
    public void ABlankAddressTheKernelDoesNotTakeIsMissingWithTheRequiredNote()
    {
        var strings = Strings.For(Strings.English);
        var answer = JsonDocument.Parse(
            """{"mode":"auto","address":null,"range":null,"problem":"address_missing","hintId":"mesh.add.address_hint_required","autoAddress":false}""").RootElement;
        var plan = MeshAddressPlan.Read(answer);
        Assert.Equal(MeshFormProblem.AddressMissing, plan.FormProblem);
        Assert.False(plan.AutoAddress);
        Assert.Equal(strings["mesh.add.address_hint_required"], strings[plan.HintId]);
        var form = new MeshNetworkForm("lab", "s", "a.example", "", true) { Plan = plan };
        Assert.Equal(MeshFormProblem.AddressMissing, form.Validate(out _));
        Assert.Null(form.Config());
        Assert.Equal(strings["mesh.add.problem_address_missing"], MeshNetworkForm.Text(strings, MeshFormProblem.AddressMissing, null));
        // A service that names neither the note nor the flag takes no blank address.
        var bare = MeshAddressPlan.Read(JsonDocument.Parse("""{"mode":"fixed","address":"192.0.2.5/24","range":null,"problem":null}""").RootElement);
        Assert.Equal("mesh.add.address_hint_required", bare.HintId);
        Assert.False(bare.AutoAddress);
        var accepted = MeshAddressPlan.Read(JsonDocument.Parse(
            """{"mode":"auto","address":null,"range":null,"problem":null,"hintId":"mesh.add.address_hint","autoAddress":true}""").RootElement);
        Assert.True(accepted.AutoAddress);
        Assert.Equal("mesh.add.address_hint", accepted.HintId);
    }
}

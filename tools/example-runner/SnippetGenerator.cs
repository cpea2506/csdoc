using System;
using System.IO;

namespace ExampleRunner;

/// <summary>
/// Turns each dumped block into its own compilable <c>S_hash</c> class.
/// </summary>
internal static class SnippetGenerator
{
    internal const string TypePrefix = "S_";

    private const string ExampleNamespace = "namespace Examples;";

    internal static int Generate(string blocksPath, string snippetsDirectory)
    {
        Directory.CreateDirectory(snippetsDirectory);

        var written = 0;
        var denied = 0;
        foreach (var block in ResultStore.ReadBlocks(blocksPath))
        {
            if (DenyList.IsDenied(block.Code))
            {
                denied++;
                continue;
            }

            var path = Path.Combine(snippetsDirectory, $"{TypePrefix}{block.Hash}.cs");
            File.WriteAllText(path, BuildSource(block));
            written++;
        }

        Console.WriteLine($"wrote {written} snippets, skipped {denied} on the deny list");
        return 0;
    }

    /// <summary>
    /// Every block is a whole program that starts with <c>namespace Examples;</c>. Giving each one
    /// its own namespace keeps equally named example classes from clashing.
    /// </summary>
    private static string BuildSource(BlockRecord block)
    {
        return block.Code.Replace(ExampleNamespace, $"namespace {TypePrefix}{block.Hash};");
    }
}

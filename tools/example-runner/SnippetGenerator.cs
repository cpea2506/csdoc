using System;
using System.IO;
using System.Linq;
using System.Text;

namespace ExampleRunner;

/// <summary>
/// Turns each dumped block into its own compilable <c>S_hash</c> class.
/// </summary>
internal static class SnippetGenerator
{
    internal const string TypePrefix = "S_";

    internal static int Generate(string blocksPath, string snippetsDirectory)
    {
        Directory.CreateDirectory(snippetsDirectory);

        int written = 0;
        int denied = 0;
        foreach (BlockRecord block in ResultStore.ReadBlocks(blocksPath))
        {
            if (DenyList.IsDenied(block.Code))
            {
                denied++;
                continue;
            }

            string path = Path.Combine(snippetsDirectory, $"{TypePrefix}{block.Hash}.cs");
            File.WriteAllText(path, BuildSource(block));
            written++;
        }

        Console.WriteLine($"wrote {written} snippets, skipped {denied} on the deny list");
        return 0;
    }

    /// <summary>
    /// Leading <c>using</c> lines stay at file level, so one block's directives cannot clash with
    /// another's. The rest becomes the body of an async method, which also allows <c>await</c>.
    /// </summary>
    private static string BuildSource(BlockRecord block)
    {
        string[] lines = block.Code.Replace("\r\n", "\n").Split('\n');

        int bodyStart = 0;
        StringBuilder usings = new();
        while (bodyStart < lines.Length && IsUsingOrBlank(lines[bodyStart]))
        {
            usings.AppendLine(lines[bodyStart]);
            bodyStart++;
        }

        string body = string.Join("\n", lines.Skip(bodyStart));

        return $"using System;\n{usings}\n"
            + $"static class {TypePrefix}{block.Hash}\n"
            + "{\n"
            + "    public static async System.Threading.Tasks.Task Run()\n"
            + "    {\n"
            + $"{body}\n"
            + "    }\n"
            + "}\n";
    }

    private static bool IsUsingOrBlank(string line)
    {
        bool isUsing = line.StartsWith("using ") && line.EndsWith(";");
        return isUsing || line.Length == 0;
    }
}

using System;
using System.IO;
using System.Linq;

namespace ExampleRunner;

/// <summary>
/// Command-line options of the <c>all</c> command.
/// </summary>
internal sealed class OrchestratorOptions
{
    private const int DefaultShardCount = 4;

    private OrchestratorOptions()
    {
    }

    internal string BlocksPath { get; private set; }

    internal string WorkDirectory { get; private set; }

    /// <summary>
    /// Only use the first N blocks (0 means all); for quick trials.
    /// </summary>
    internal int Limit { get; private set; }

    internal int ShardCount { get; private set; }

    /// <summary>
    /// Reuse the compiled snippets already in the work folder.
    /// </summary>
    internal bool Resume { get; private set; }

    /// <summary>
    /// Returns null when the arguments are missing the blocks file.
    /// </summary>
    internal static OrchestratorOptions TryParse(string[] arguments)
    {
        if (arguments.Length == 0)
        {
            return null;
        }

        string defaultWorkDirectory = Path.Combine(Path.GetTempPath(), "csdoc-examples");

        return new OrchestratorOptions
        {
            BlocksPath = Path.GetFullPath(arguments[0]),
            WorkDirectory = Path.GetFullPath(
                ReadValue(arguments, "--work") ?? defaultWorkDirectory),
            Limit = int.Parse(ReadValue(arguments, "--limit") ?? "0"),
            ShardCount = int.Parse(
                ReadValue(arguments, "--shards") ?? DefaultShardCount.ToString()),
            Resume = arguments.Contains("--resume"),
        };
    }

    private static string ReadValue(string[] arguments, string name)
    {
        int position = Array.IndexOf(arguments, name);
        bool hasValue = position >= 0 && position + 1 < arguments.Length;

        return hasValue ? arguments[position + 1] : null;
    }
}

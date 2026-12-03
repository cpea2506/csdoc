using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace ExampleRunner;

/// <summary>
/// Turns two runs into the cache csdoc reads: keeps outputs both runs agree on, and drops empty,
/// long or odd ones and any that mention this machine.
/// </summary>
internal static class OutputMerger
{
    private const int MaximumLines = 25;
    private const int MaximumCharacters = 1500;
    private const int MinimumLeakLength = 3;

    private static readonly Regex LocalPathPattern =
        new(@"[A-Za-z]:\\|/home/|/Users/", RegexOptions.Compiled);

    internal static int Merge(
        string dataPath,
        string forwardResultsPath,
        string reverseResultsPath,
        string blocksPath = null)
    {
        Dictionary<string, string> forward = LoadOkOutputs(forwardResultsPath);
        Dictionary<string, string> reverse = LoadOkOutputs(reverseResultsPath);

        if (blocksPath != null)
        {
            // Results cached from older runs may belong to blocks that no longer exist.
            HashSet<string> currentHashes = ResultStore
                .ReadBlocks(blocksPath)
                .Select(block => block.Hash)
                .ToHashSet();

            forward = forward
                .Where(entry => currentHashes.Contains(entry.Key))
                .ToDictionary(entry => entry.Key, entry => entry.Value);
        }

        string[] localNames = FindLocalNames();
        MergeStatistics statistics = new();
        List<string> dataLines = new();

        foreach (KeyValuePair<string, string> entry in forward.OrderBy(
            pair => pair.Key,
            StringComparer.Ordinal))
        {
            bool agreed = reverse.TryGetValue(entry.Key, out string otherOutput)
                && otherOutput == entry.Value;
            if (!agreed)
            {
                statistics.Nondeterministic++;
                continue;
            }

            string text = Normalize(entry.Value);
            if (string.IsNullOrWhiteSpace(text))
            {
                statistics.Empty++;
            }
            else if (IsTooLongOrOdd(text))
            {
                statistics.TooLongOrOdd++;
            }
            else if (MentionsLocalName(text, localNames))
            {
                statistics.LocalNames++;
            }
            else
            {
                dataLines.Add(JsonSerializer.Serialize(new { h = entry.Key, o = text }));
                statistics.Kept++;
            }
        }

        string content = string.Join("\n", dataLines) + (dataLines.Count > 0 ? "\n" : string.Empty);
        File.WriteAllText(dataPath, content);

        Console.WriteLine(
            $"kept {statistics.Kept}; dropped {statistics.Nondeterministic} nondeterministic or "
            + $"missing in 2nd run, {statistics.Empty} empty, {statistics.TooLongOrOdd} too long "
            + $"or odd, {statistics.LocalNames} with local names");
        return 0;
    }

    private static Dictionary<string, string> LoadOkOutputs(string resultsPath)
    {
        Dictionary<string, string> outputs = new();
        foreach (ResultRecord record in ResultStore.ReadResults(resultsPath))
        {
            if (record.IsOk)
            {
                outputs[record.Hash] = record.Output;
            }
        }

        return outputs;
    }

    /// <summary>
    /// Unix line endings, no trailing blanks, no trailing empty lines.
    /// </summary>
    private static string Normalize(string rawOutput)
    {
        string unixText = rawOutput.Replace("\r\n", "\n").Replace("\r", "\n");
        IEnumerable<string> lines = unixText
            .TrimEnd('\n', ' ', '\t')
            .Split('\n')
            .Select(line => line.TrimEnd());

        return string.Join("\n", lines);
    }

    private static bool IsTooLongOrOdd(string text)
    {
        int lineCount = text.Count(character => character == '\n') + 1;
        bool hasControlCharacter = text.Any(
            character => char.IsControl(character) && character != '\n' && character != '\t');

        return lineCount > MaximumLines
            || text.Length > MaximumCharacters
            || hasControlCharacter
            || text.Contains('�');
    }

    private static bool MentionsLocalName(string text, string[] localNames)
    {
        bool containsKnownName = localNames.Any(
            name => text.Contains(name, StringComparison.OrdinalIgnoreCase));

        return containsKnownName || LocalPathPattern.IsMatch(text);
    }

    private static string[] FindLocalNames()
    {
        string[] candidates =
        {
            Environment.UserName,
            Environment.MachineName,
            Environment.CurrentDirectory,
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
            Path.GetTempPath().TrimEnd('\\', '/'),
            AppContext.BaseDirectory.TrimEnd('\\', '/'),
        };

        return candidates
            .Where(name => !string.IsNullOrWhiteSpace(name) && name.Length >= MinimumLeakLength)
            .ToArray();
    }

    private sealed class MergeStatistics
    {
        internal int Kept { get; set; }

        internal int Nondeterministic { get; set; }

        internal int Empty { get; set; }

        internal int TooLongOrOdd { get; set; }

        internal int LocalNames { get; set; }
    }
}

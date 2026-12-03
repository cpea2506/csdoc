using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace ExampleRunner;

/// <summary>
/// Reads and writes the JSON-lines files the pipeline passes around.
/// </summary>
internal static class ResultStore
{
    private static readonly Regex ShardSuffix = new(@"\.\d+$", RegexOptions.Compiled);

    internal static IEnumerable<BlockRecord> ReadBlocks(string blocksPath)
    {
        foreach (string line in File.ReadLines(blocksPath))
        {
            using JsonDocument document = JsonDocument.Parse(line);
            JsonElement root = document.RootElement;

            yield return new BlockRecord(
                Hash: root.GetProperty("h").GetString(),
                Code: root.GetProperty("code").GetString());
        }
    }

    /// <summary>
    /// Reads results while other shards may still be appending, skipping a half-written last line.
    /// </summary>
    internal static IEnumerable<ResultRecord> ReadResults(string resultsPath)
    {
        using FileStream stream = new(
            resultsPath,
            FileMode.Open,
            FileAccess.Read,
            FileShare.ReadWrite);
        using StreamReader reader = new(stream);

        string line;
        while ((line = reader.ReadLine()) != null)
        {
            ResultRecord record = TryParseResult(line);
            if (record != null)
            {
                yield return record;
            }
        }
    }

    internal static string FormatResult(ResultRecord record)
    {
        return JsonSerializer.Serialize(new
        {
            h = record.Hash,
            status = record.Status,
            @out = record.Output,
        });
    }

    internal static void AppendResult(string resultsPath, ResultRecord record)
    {
        File.AppendAllText(resultsPath, FormatResult(record) + "\n");
    }

    /// <summary>
    /// Hashes that any shard of this pass already decided. Results carry over between runs even
    /// when the set of blocks, and so the sharding, changed.
    /// </summary>
    internal static HashSet<string> ReadDecidedHashes(string shardResultsPath)
    {
        string fullPath = Path.GetFullPath(shardResultsPath);
        string directory = Path.GetDirectoryName(fullPath);
        string stem = ShardSuffix.Replace(Path.GetFileName(fullPath), string.Empty);

        IEnumerable<string> shardFiles = Directory
            .GetFiles(directory, stem + ".*")
            .Where(file => ShardSuffix.IsMatch(file));

        HashSet<string> decided = new();
        foreach (string shardFile in shardFiles)
        {
            foreach (ResultRecord record in ReadResults(shardFile))
            {
                decided.Add(record.Hash);
            }
        }

        return decided;
    }

    private static ResultRecord TryParseResult(string line)
    {
        try
        {
            using JsonDocument document = JsonDocument.Parse(line);
            JsonElement root = document.RootElement;

            return new ResultRecord(
                Hash: root.GetProperty("h").GetString(),
                Status: root.GetProperty("status").GetString(),
                Output: root.GetProperty("out").GetString());
        }
        catch (Exception exception) when (
            exception is JsonException or KeyNotFoundException or InvalidOperationException)
        {
            return null;
        }
    }
}

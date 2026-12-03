using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Threading;
using System.Threading.Tasks;

namespace ExampleRunner;

/// <summary>
/// Runs the compiled snippets one after another in this process and appends each result to a
/// file straight away, so a crash loses at most the snippet that was running.
/// </summary>
internal static class SnippetRunner
{
    /// <summary>
    /// Exit code meaning "a snippet hung; its result is saved, restart me".
    /// </summary>
    internal const int ExitCodeTimeout = 3;

    private const int TimeoutMilliseconds = 5000;
    private const int ProgressInterval = 500;

    private static readonly CultureInfo FixedCulture = CultureInfo.GetCultureInfo("en-US");

    /// <summary>
    /// Holds the hash of the snippet being run; survives a crash of this process.
    /// </summary>
    internal static string CurrentMarkerPath(string resultsPath)
    {
        return resultsPath + ".current";
    }

    /// <summary>
    /// Written only after the last snippet. A snippet can end the process with exit code 0
    /// (VB's <c>End</c>), so the exit code alone does not prove the shard finished.
    /// </summary>
    internal static string DoneMarkerPath(string resultsPath)
    {
        return resultsPath + ".done";
    }

    internal static int Run(string resultsPath, int shard, int shardCount, bool reverse)
    {
        HashSet<string> decided = ResultStore.ReadDecidedHashes(resultsPath);
        List<Type> snippetTypes = FindSnippetTypes(reverse);

        // Exception messages and number formats would otherwise follow this machine's locale.
        CultureInfo.DefaultThreadCurrentCulture = FixedCulture;
        CultureInfo.DefaultThreadCurrentUICulture = FixedCulture;

        using StreamWriter resultsWriter = new(resultsPath, append: true) { AutoFlush = true };

        int completed = 0;
        for (int index = 0; index < snippetTypes.Count; index++)
        {
            if (index % shardCount != shard)
            {
                continue;
            }

            Type snippetType = snippetTypes[index];
            string hash = snippetType.Name.Substring(SnippetGenerator.TypePrefix.Length);
            if (decided.Contains(hash))
            {
                continue;
            }

            File.WriteAllText(CurrentMarkerPath(resultsPath), hash);
            ResultRecord result = Execute(snippetType, hash);
            resultsWriter.WriteLine(ResultStore.FormatResult(result));

            if (result.Status == ResultRecord.StatusTimeout)
            {
                // The hung thread cannot be stopped, so the supervisor restarts this process.
                return ExitCodeTimeout;
            }

            completed++;
            if (completed % ProgressInterval == 0)
            {
                Console.Error.WriteLine($"shard {shard}: {completed}");
            }
        }

        File.Delete(CurrentMarkerPath(resultsPath));
        File.WriteAllText(DoneMarkerPath(resultsPath), string.Empty);
        return 0;
    }

    private static List<Type> FindSnippetTypes(bool reverse)
    {
        List<Type> snippetTypes = Assembly
            .GetExecutingAssembly()
            .GetTypes()
            .Where(type => type.Name.StartsWith(SnippetGenerator.TypePrefix))
            .OrderBy(type => type.Name, StringComparer.Ordinal)
            .ToList();

        if (reverse)
        {
            snippetTypes.Reverse();
        }

        return snippetTypes;
    }

    private static ResultRecord Execute(Type snippetType, string hash)
    {
        MethodInfo runMethod = snippetType.GetMethod("Run");
        CappedWriter capturedOutput = new();
        string status = ResultRecord.StatusOk;

        TextWriter originalOutput = Console.Out;
        Console.SetOut(capturedOutput);
        Console.SetIn(TextReader.Null);

        bool finishedInTime;
        try
        {
            Thread worker = new(() =>
            {
                CultureInfo.CurrentCulture = FixedCulture;
                CultureInfo.CurrentUICulture = FixedCulture;

                try
                {
                    Task task = (Task)runMethod.Invoke(null, null);
                    task.GetAwaiter().GetResult();
                }
                catch (Exception)
                {
                    status = ResultRecord.StatusException;
                }
            })
            {
                IsBackground = true,
            };

            worker.Start();
            finishedInTime = worker.Join(TimeoutMilliseconds);
        }
        finally
        {
            Console.SetOut(originalOutput);
        }

        if (!finishedInTime)
        {
            status = ResultRecord.StatusTimeout;
        }

        return new ResultRecord(hash, status, capturedOutput.ToString());
    }
}

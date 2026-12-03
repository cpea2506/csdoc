using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Text.RegularExpressions;
using System.Threading.Tasks;

namespace ExampleRunner;

/// <summary>
/// The whole pipeline: copy this project to a work folder, generate and compile the snippets
/// there, run them twice under supervision, and merge the results into data/.
/// </summary>
internal static class Orchestrator
{
    private const int MaximumBuildRounds = 20;
    private const int MaximumRestartsPerShard = 5000;
    private const string RunnerAssemblyName = "ExampleRunner.dll";

    private static readonly string[] BuildArguments =
    {
        "build", "-c", "Release", "-nologo", "-v", "q",
    };

    private static readonly Regex SnippetErrorPattern =
        new(@"(S_[0-9a-f]{16})\.cs\(\d+,\d+\): error", RegexOptions.Compiled);

    internal static int Run(string[] arguments)
    {
        OrchestratorOptions options = OrchestratorOptions.TryParse(arguments);
        if (options == null)
        {
            Console.Error.WriteLine(
                "usage: all <blocks.jsonl> [--work dir] [--limit n] [--shards n] [--resume]");
            return 2;
        }

        string projectDirectory = Path.Combine(options.WorkDirectory, "proj");
        string scratchDirectory = Path.Combine(options.WorkDirectory, "cwd");
        string runnerAssembly = Path.Combine(
            projectDirectory, "bin", "Release", "net10.0", RunnerAssemblyName);
        string blocksPath = options.BlocksPath;

        if (!options.Resume)
        {
            PrepareWorkDirectory(options.WorkDirectory, projectDirectory, scratchDirectory);
            if (options.Limit > 0)
            {
                blocksPath = LimitBlocks(blocksPath, options);
            }

            Console.WriteLine("1/4 building the runner");
            DotnetResult initialBuild = DotnetProcess.Run(projectDirectory, BuildArguments);
            if (initialBuild.ExitCode != 0)
            {
                Console.WriteLine(initialBuild.Output);
                return 1;
            }

            string snippetsDirectory = Path.Combine(projectDirectory, "Snippets");
            DotnetResult generation = DotnetProcess.Run(
                projectDirectory,
                new[] { runnerAssembly, "gen", blocksPath, snippetsDirectory });
            Console.Write(generation.Output);

            Console.WriteLine("2/4 compiling snippets (dropping the ones that do not compile)");
            if (!CompileDroppingFailures(projectDirectory, snippetsDirectory))
            {
                return 1;
            }
        }

        Console.WriteLine("3/4 running, forward then reverse");
        string forwardResultsPath = RunPass(
            "forward", reverse: false, options, runnerAssembly, scratchDirectory);
        string reverseResultsPath = RunPass(
            "reverse", reverse: true, options, runnerAssembly, scratchDirectory);

        Console.WriteLine("4/4 merging");
        string dataPath = Path.Combine(RepositoryDirectory(), "data", "example-outputs.jsonl");
        OutputMerger.Merge(dataPath, forwardResultsPath, reverseResultsPath, blocksPath);
        Console.WriteLine($"wrote {dataPath}");
        return 0;
    }

    /// <summary>
    /// The folder holding this source file; only valid when run from the repository.
    /// </summary>
    private static string SourceDirectory([CallerFilePath] string sourceFile = "")
    {
        return Path.GetDirectoryName(sourceFile);
    }

    private static string RepositoryDirectory()
    {
        return Path.GetFullPath(Path.Combine(SourceDirectory(), "..", ".."));
    }

    /// <summary>
    /// Starts from a clean project copy. Results from earlier runs are kept: they are keyed by
    /// block hash and make reruns incremental.
    /// </summary>
    private static void PrepareWorkDirectory(
        string workDirectory,
        string projectDirectory,
        string scratchDirectory)
    {
        foreach (string directory in new[] { projectDirectory, scratchDirectory })
        {
            if (Directory.Exists(directory))
            {
                Directory.Delete(directory, recursive: true);
            }
        }

        Directory.CreateDirectory(projectDirectory);
        Directory.CreateDirectory(scratchDirectory);

        if (Directory.Exists(workDirectory))
        {
            IEnumerable<string> staleMarkers = Directory
                .GetFiles(workDirectory, "results-*")
                .Where(file => file.EndsWith(".current")
                    || file.EndsWith(".done")
                    || file.EndsWith(".log"));

            foreach (string marker in staleMarkers)
            {
                File.Delete(marker);
            }
        }

        string sourceDirectory = SourceDirectory();
        string[] projectFiles = Directory
            .GetFiles(sourceDirectory, "*.cs")
            .Append(Path.Combine(sourceDirectory, "ExampleRunner.csproj"))
            .ToArray();

        foreach (string projectFile in projectFiles)
        {
            File.Copy(projectFile, Path.Combine(projectDirectory, Path.GetFileName(projectFile)));
        }
    }

    private static string LimitBlocks(string blocksPath, OrchestratorOptions options)
    {
        string limitedPath = Path.Combine(options.WorkDirectory, "blocks-limited.jsonl");
        File.WriteAllLines(limitedPath, File.ReadLines(blocksPath).Take(options.Limit));
        return limitedPath;
    }

    /// <summary>
    /// Builds repeatedly, deleting every snippet the compiler rejects, until the rest compiles.
    /// </summary>
    private static bool CompileDroppingFailures(string projectDirectory, string snippetsDirectory)
    {
        int droppedTotal = 0;

        for (int round = 1; round <= MaximumBuildRounds; round++)
        {
            DotnetResult build = DotnetProcess.Run(projectDirectory, BuildArguments);
            if (build.ExitCode == 0)
            {
                int compiled = Directory.GetFiles(snippetsDirectory, "*.cs").Length;
                Console.WriteLine($"  {compiled} snippets compile");
                return true;
            }

            List<string> rejected = SnippetErrorPattern
                .Matches(build.Output)
                .Select(match => match.Groups[1].Value)
                .Distinct()
                .ToList();

            if (rejected.Count == 0)
            {
                Console.WriteLine(build.Output);
                Console.WriteLine("build failed without per-snippet errors");
                return false;
            }

            foreach (string snippetName in rejected)
            {
                File.Delete(Path.Combine(snippetsDirectory, snippetName + ".cs"));
            }

            droppedTotal += rejected.Count;
            Console.WriteLine($"  round {round}: dropped {rejected.Count} (total {droppedTotal})");
        }

        Console.WriteLine($"still not compiling after {MaximumBuildRounds} rounds");
        return false;
    }

    /// <summary>
    /// Runs every shard in parallel and joins their files into one results file.
    /// </summary>
    private static string RunPass(
        string passName,
        bool reverse,
        OrchestratorOptions options,
        string runnerAssembly,
        string scratchDirectory)
    {
        string resultsPath = Path.Combine(options.WorkDirectory, $"results-{passName}.jsonl");

        Task[] shardTasks = Enumerable
            .Range(0, options.ShardCount)
            .Select(shard => Task.Run(() => Supervise(
                runnerAssembly,
                $"{resultsPath}.{shard}",
                shard,
                options.ShardCount,
                scratchDirectory,
                reverse)))
            .ToArray();
        Task.WaitAll(shardTasks);

        IEnumerable<string> allLines = Enumerable
            .Range(0, options.ShardCount)
            .SelectMany(shard => File.ReadLines($"{resultsPath}.{shard}"));
        File.WriteAllLines(resultsPath, allLines);

        return resultsPath;
    }

    /// <summary>
    /// Runs one shard, restarting it after a hang or crash. After a crash the snippet that was
    /// running is recorded as crashed, so the restart skips it.
    /// </summary>
    private static void Supervise(
        string runnerAssembly,
        string shardResultsPath,
        int shard,
        int shardCount,
        string scratchDirectory,
        bool reverse)
    {
        File.Delete(SnippetRunner.DoneMarkerPath(shardResultsPath));

        for (int restart = 0; restart < MaximumRestartsPerShard; restart++)
        {
            List<string> arguments = new()
            {
                runnerAssembly,
                "run",
                shardResultsPath,
                shard.ToString(),
                shardCount.ToString(),
            };
            if (reverse)
            {
                arguments.Add("reverse");
            }

            DotnetResult run = DotnetProcess.RunQuietly(scratchDirectory, arguments);

            bool finished = run.ExitCode == 0
                && File.Exists(SnippetRunner.DoneMarkerPath(shardResultsPath));
            if (finished)
            {
                return;
            }

            string currentMarker = SnippetRunner.CurrentMarkerPath(shardResultsPath);
            bool crashed = run.ExitCode != SnippetRunner.ExitCodeTimeout
                && File.Exists(currentMarker);
            if (crashed)
            {
                string crashedHash = File.ReadAllText(currentMarker).Trim();
                ResultStore.AppendResult(
                    shardResultsPath,
                    new ResultRecord(crashedHash, ResultRecord.StatusCrash, string.Empty));
                File.AppendAllText(
                    shardResultsPath + ".log",
                    $"exit {run.ExitCode} while running {crashedHash}\n");
            }
        }
    }
}

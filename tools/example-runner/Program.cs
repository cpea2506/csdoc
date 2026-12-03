// Compiles and runs csdoc's generated example blocks, then records what they print.
// See "Example output comments" in CONTRIBUTING.md.
//
//   all   <blocks.jsonl> [--work dir] [--limit n] [--shards n] [--resume]   the whole pipeline
//
// Steps `all` runs itself (they can also be run by hand):
//   gen   <blocks.jsonl> <snippetsDir>                           one S_<hash>.cs per block
//   run   <results.jsonl> <shard> <shards> [reverse]             run snippets, append results
using System;
using System.Globalization;
using System.Linq;

namespace ExampleRunner;

internal static class Program
{
    private const string Usage =
        "usage: all <blocks.jsonl> [--work dir] [--limit n] [--shards n] [--resume]";

    internal static int Main(string[] arguments)
    {
        var command = arguments.FirstOrDefault();

        switch (command)
        {
            case "all":
            {
                return Orchestrator.Run([.. arguments.Skip(1)]);
            }

            case "gen":
            {
                return SnippetGenerator.Generate(
                    blocksPath: arguments[1],
                    snippetsDirectory: arguments[2]);
            }

            case "run":
            {
                return SnippetRunner.Run(
                    resultsPath: arguments[1],
                    shard: int.Parse(arguments[2], CultureInfo.InvariantCulture),
                    shardCount: int.Parse(arguments[3], CultureInfo.InvariantCulture),
                    reverse: arguments.Length > 4 && arguments[4] == "reverse");
            }

            default:
            {
                Console.Error.WriteLine(Usage);
                return 2;
            }
        }
    }
}

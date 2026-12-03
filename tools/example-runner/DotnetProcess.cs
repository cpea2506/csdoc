using System.Collections.Generic;
using System.Diagnostics;
using System.Text;

namespace ExampleRunner;

internal sealed record DotnetResult(int ExitCode, string Output);

/// <summary>
/// Starts the <c>dotnet</c> host.
/// </summary>
internal static class DotnetProcess
{
    /// <summary>
    /// Runs to completion, collecting standard output and error together.
    /// </summary>
    internal static DotnetResult Run(string workingDirectory, IEnumerable<string> arguments)
    {
        using var process = Start(workingDirectory, arguments);

        var output = new StringBuilder();
        process.OutputDataReceived += (_, eventArguments) =>
        {
            lock (output)
            {
                output.AppendLine(eventArguments.Data);
            }
        };
        process.ErrorDataReceived += (_, eventArguments) =>
        {
            lock (output)
            {
                output.AppendLine(eventArguments.Data);
            }
        };

        process.BeginOutputReadLine();
        process.BeginErrorReadLine();
        process.WaitForExit();

        return new DotnetResult(process.ExitCode, output.ToString());
    }

    /// <summary>
    /// Runs to completion, discarding standard output and returning standard error.
    /// </summary>
    internal static DotnetResult RunQuietly(string workingDirectory, IEnumerable<string> arguments)
    {
        using var process = Start(workingDirectory, arguments);

        var errors = new StringBuilder();
        process.OutputDataReceived += (_, _) =>
        {
        };
        process.ErrorDataReceived += (_, eventArguments) =>
        {
            lock (errors)
            {
                errors.AppendLine(eventArguments.Data);
            }
        };

        process.BeginOutputReadLine();
        process.BeginErrorReadLine();
        process.WaitForExit();

        return new DotnetResult(process.ExitCode, errors.ToString());
    }

    private static Process Start(string workingDirectory, IEnumerable<string> arguments)
    {
        var startInfo = new ProcessStartInfo("dotnet")
        {
            WorkingDirectory = workingDirectory,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        };

        foreach (var argument in arguments)
        {
            startInfo.ArgumentList.Add(argument);
        }

        startInfo.Environment["DOTNET_CLI_TELEMETRY_OPTOUT"] = "1";
        startInfo.Environment["DOTNET_NOLOGO"] = "1";

        return Process.Start(startInfo);
    }
}

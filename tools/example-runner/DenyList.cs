using System.Text.RegularExpressions;

namespace ExampleRunner;

/// <summary>
/// Decides which generated blocks must never be run on the author's machine.
/// </summary>
internal static partial class DenyList
{
    // Processes, network, registry, native memory, exits and key reads.
    private const string DangerousApis =
        @"\bProcess\b|Registry|System\.Net|HttpClient|Socket|Environment\.(Exit|FailFast)|FailFast"
        + @"|ReadKey|Marshal|NativeLibrary|Microsoft\.Win32|System\.Management|Interop|DllImport"
        + @"|ServiceController|EventLog";

    // Machine- or moment-specific results would be published as if they were the answer.
    private const string MachineSpecificApis =
        @"\bEnvironment\.|RuntimeInformation|TimeZoneInfo\.Local|InstalledUICulture"
        + @"|DateTime(Offset)?\.(Now|UtcNow|Today)|\bGC\.|AppContext\.|GetCurrentDirectory"
        + @"|GetTempPath|GetFolderPath"
        + @"|Path\.(DirectorySeparatorChar|AltDirectorySeparatorChar|PathSeparator|GetInvalid)";

    [GeneratedRegex($"{DangerousApis}|{MachineSpecificApis}", RegexOptions.Compiled)]
    private static partial Regex Pattern { get; }

    internal static bool IsDenied(string code)
    {
        return Pattern.IsMatch(code);
    }
}

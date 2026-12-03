// Compiles and runs csdoc's generated example blocks, then records what they print.
// Driven by tools/run-examples.ps1; see CONTRIBUTING.md.
//
//   gen   <blocks.jsonl> <snippetsDir>                       one S_<hash>.cs per block
//   run   <results.jsonl> <shard> <shards> [reverse]         run snippets, append results
//   merge <data.jsonl> <results-a.jsonl> <results-b.jsonl>   keep outputs both runs agree on
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

static class Program
{
    // Blocks touching these never run: processes, network, registry, native memory, exits, keys.
    static readonly Regex Denied = new(
        @"\bProcess\b|Registry|System\.Net|HttpClient|Socket|Environment\.(Exit|FailFast)|FailFast|ReadKey|Marshal|NativeLibrary|Microsoft\.Win32|System\.Management|Interop|DllImport|ServiceController|EventLog"
        // Machine- or moment-specific results would be published as if they were the answer.
        + @"|\bEnvironment\.|RuntimeInformation|TimeZoneInfo\.Local|InstalledUICulture|DateTime(Offset)?\.(Now|UtcNow|Today)|\bGC\.|AppContext\.|GetCurrentDirectory|GetTempPath|GetFolderPath|Path\.(DirectorySeparatorChar|AltDirectorySeparatorChar|PathSeparator|GetInvalid)",
        RegexOptions.Compiled);

    const int TimeoutMs = 5000;
    const int MaxOutputChars = 1500;
    const int MaxOutputLines = 25;

    static int Main(string[] args)
    {
        switch (args.FirstOrDefault())
        {
            case "gen": return Gen(args[1], args[2]);
            case "run": return Run(args[1], int.Parse(args[2]), int.Parse(args[3]), args.Length > 4 && args[4] == "reverse");
            case "merge": return Merge(args[1], args[2], args[3]);
            case "all": return All(args.Skip(1).ToArray());
            default: Console.Error.WriteLine("usage: all <blocks.jsonl> [--work dir] [--limit n] [--shards n] [--resume]"); return 2;
        }
    }

    // ---- orchestration (cross-platform: Windows, macOS, Linux; needs only the .NET SDK) ----

    static string SourceDir([CallerFilePath] string file = "") => Path.GetDirectoryName(file);

    static int Exec(string dir, string[] args, out string output)
    {
        var psi = new ProcessStartInfo("dotnet") { WorkingDirectory = dir, RedirectStandardOutput = true, RedirectStandardError = true };
        foreach (var a in args) psi.ArgumentList.Add(a);
        psi.Environment["DOTNET_CLI_TELEMETRY_OPTOUT"] = "1";
        psi.Environment["DOTNET_NOLOGO"] = "1";
        using var p = Process.Start(psi);
        var sb = new StringBuilder();
        p.OutputDataReceived += (_, e) => { lock (sb) sb.AppendLine(e.Data); };
        p.ErrorDataReceived += (_, e) => { lock (sb) sb.AppendLine(e.Data); };
        p.BeginOutputReadLine();
        p.BeginErrorReadLine();
        p.WaitForExit();
        output = sb.ToString();
        return p.ExitCode;
    }

    static int All(string[] a)
    {
        if (a.Length == 0) { Console.Error.WriteLine("usage: all <blocks.jsonl> [--work dir] [--limit n] [--shards n] [--resume]"); return 2; }
        string Opt(string name, string dflt) { var i = Array.IndexOf(a, name); return i >= 0 && i + 1 < a.Length ? a[i + 1] : dflt; }
        var blocks = Path.GetFullPath(a[0]);
        var work = Path.GetFullPath(Opt("--work", Path.Combine(Path.GetTempPath(), "csdoc-examples")));
        int limit = int.Parse(Opt("--limit", "0")), shards = int.Parse(Opt("--shards", "4"));
        bool resume = a.Contains("--resume");
        var proj = Path.Combine(work, "proj");
        var cwd = Path.Combine(work, "cwd");
        var dll = Path.Combine(proj, "bin", "Release", "net10.0", "ExampleRunner.dll");
        var repo = Path.GetFullPath(Path.Combine(SourceDir(), "..", ".."));

        if (!resume)
        {
            // Keep results-* from earlier runs (they are keyed by block hash and make reruns incremental).
            foreach (var d in new[] { proj, cwd })
                if (Directory.Exists(d)) Directory.Delete(d, true);
            Directory.CreateDirectory(proj);
            Directory.CreateDirectory(cwd);
            if (Directory.Exists(work))
                foreach (var f in Directory.GetFiles(work, "results-*"))
                    if (f.EndsWith(".current") || f.EndsWith(".done") || f.EndsWith(".log")) File.Delete(f);
            File.Copy(Path.Combine(SourceDir(), "ExampleRunner.csproj"), Path.Combine(proj, "ExampleRunner.csproj"));
            File.Copy(Path.Combine(SourceDir(), "Program.cs"), Path.Combine(proj, "Program.cs"));
            if (limit > 0)
            {
                var limited = Path.Combine(work, "blocks-limited.jsonl");
                File.WriteAllLines(limited, File.ReadLines(blocks).Take(limit));
                blocks = limited;
            }
            Console.WriteLine("1/4 building the runner");
            if (Exec(proj, new[] { "build", "-c", "Release", "-nologo", "-v", "q" }, out var o1) != 0) { Console.WriteLine(o1); return 1; }
            Exec(proj, new[] { dll, "gen", blocks, Path.Combine(proj, "Snippets") }, out var og);
            Console.Write(og);

            Console.WriteLine("2/4 compiling snippets (dropping the ones that do not compile)");
            int dropped = 0, code = 1;
            for (int round = 1; round <= 20 && code != 0; round++)
            {
                code = Exec(proj, new[] { "build", "-c", "Release", "-nologo", "-v", "q" }, out var log);
                if (code == 0) break;
                var bad = Regex.Matches(log, @"(S_[0-9a-f]{16})\.cs\(\d+,\d+\): error").Select(m => m.Groups[1].Value).Distinct().ToList();
                if (bad.Count == 0) { Console.WriteLine(log); Console.WriteLine("build failed without per-snippet errors"); return 1; }
                foreach (var b in bad) File.Delete(Path.Combine(proj, "Snippets", b + ".cs"));
                dropped += bad.Count;
                Console.WriteLine($"  round {round}: dropped {bad.Count} (total {dropped})");
            }
            if (code != 0) { Console.WriteLine("still not compiling after 20 rounds"); return 1; }
            Console.WriteLine($"  {Directory.GetFiles(Path.Combine(proj, "Snippets"), "*.cs").Length} snippets compile");
        }

        Console.WriteLine("3/4 running, forward then reverse");
        string Pass(string name, bool reverse)
        {
            var results = Path.Combine(work, $"results-{name}.jsonl");
            Task.WaitAll(Enumerable.Range(0, shards).Select(s => Task.Run(() => Supervise(dll, $"{results}.{s}", s, shards, cwd, reverse))).ToArray());
            File.WriteAllLines(results, Enumerable.Range(0, shards).SelectMany(s => File.ReadLines($"{results}.{s}")));
            return results;
        }
        var fwd = Pass("forward", false);
        var rev = Pass("reverse", true);

        Console.WriteLine("4/4 merging");
        var target = Path.Combine(repo, "data", "example-outputs.jsonl");
        Merge(target, fwd, rev, blocks);
        Console.WriteLine($"wrote {target}");
        return 0;
    }

    /// Runs one shard, restarting it after a hang or crash and blaming (then skipping) the snippet that was running.
    static void Supervise(string dll, string results, int shard, int shards, string cwd, bool reverse)
    {
        File.Delete(results + ".done");
        for (int restart = 0; restart < 5000; restart++)
        {
            var psi = new ProcessStartInfo("dotnet") { WorkingDirectory = cwd, RedirectStandardOutput = true, RedirectStandardError = true };
            foreach (var x in new[] { dll, "run", results, shard.ToString(), shards.ToString() }) psi.ArgumentList.Add(x);
            if (reverse) psi.ArgumentList.Add("reverse");
            using var p = Process.Start(psi);
            var err = new StringBuilder();
            p.OutputDataReceived += (_, _) => { };
            p.ErrorDataReceived += (_, e) => { lock (err) err.AppendLine(e.Data); };
            p.BeginOutputReadLine();
            p.BeginErrorReadLine();
            p.WaitForExit();
            int code = p.ExitCode;
            // A snippet can end the process with exit code 0 (VB's `End`); only the marker proves we finished.
            if (code == 0 && File.Exists(results + ".done")) return;
            if (code != 3 && File.Exists(results + ".current"))
            {
                var h = File.ReadAllText(results + ".current").Trim();
                File.AppendAllText(results, JsonSerializer.Serialize(new { h, status = "crash", @out = "" }) + "\n");
                File.AppendAllText(results + ".log", $"exit {code} while running {h}\n");
            }
        }
    }

    static int Gen(string blocks, string dir)
    {
        Directory.CreateDirectory(dir);
        int written = 0, denied = 0;
        foreach (var line in File.ReadLines(blocks))
        {
            using var doc = JsonDocument.Parse(line);
            var hash = doc.RootElement.GetProperty("h").GetString();
            var code = doc.RootElement.GetProperty("code").GetString();
            if (Denied.IsMatch(code)) { denied++; continue; }
            var lines = code.Replace("\r\n", "\n").Split('\n');
            int i = 0;
            var usings = new StringBuilder();
            while (i < lines.Length && (lines[i].StartsWith("using ") && lines[i].EndsWith(";") || lines[i].Length == 0))
                usings.AppendLine(lines[i++]);
            var body = string.Join("\n", lines.Skip(i));
            var src = $"using System;\n{usings}\nstatic class S_{hash}\n{{\n    public static async System.Threading.Tasks.Task Run()\n    {{\n{body}\n    }}\n}}\n";
            File.WriteAllText(Path.Combine(dir, $"S_{hash}.cs"), src);
            written++;
        }
        Console.WriteLine($"wrote {written} snippets, skipped {denied} on the deny list");
        return 0;
    }

    sealed class CappedWriter : TextWriter
    {
        readonly StringBuilder sb = new();
        public override Encoding Encoding => Encoding.UTF8;
        public override void Write(char c) { if (sb.Length > 65536) throw new IOException("output cap"); sb.Append(c); }
        public override void Write(string s) { if (s != null) { if (sb.Length + s.Length > 65536) throw new IOException("output cap"); sb.Append(s); } }
        public override string ToString() => sb.ToString();
    }

    static int Run(string results, int shard, int shards, bool reverse)
    {
        var done = new HashSet<string>();
        // Anything any shard of this pass already decided is skipped, so results carry over between
        // runs even when the set of blocks (and so the sharding) changed.
        var stem = Regex.Replace(Path.GetFileName(results), @"\.\d+$", "");
        var dirOfResults = Path.GetDirectoryName(Path.GetFullPath(results));
        foreach (var f in Directory.GetFiles(dirOfResults, stem + ".*").Where(f => Regex.IsMatch(f, @"\.\d+$")))
        {
            using var fs = new FileStream(f, FileMode.Open, FileAccess.Read, FileShare.ReadWrite);
            using var sr = new StreamReader(fs);
            for (string l; (l = sr.ReadLine()) != null;)
                try { done.Add(JsonDocument.Parse(l).RootElement.GetProperty("h").GetString()); } catch { }
        }

        var types = Assembly.GetExecutingAssembly().GetTypes()
            .Where(t => t.Name.StartsWith("S_"))
            .OrderBy(t => t.Name, StringComparer.Ordinal).ToList();
        if (reverse) types.Reverse();
        var current = results + ".current";
        var en = CultureInfo.GetCultureInfo("en-US");
        CultureInfo.DefaultThreadCurrentCulture = en;
        CultureInfo.DefaultThreadCurrentUICulture = en;
        var realOut = Console.Out;
        var n = 0;
        using var sink = new StreamWriter(results, append: true) { AutoFlush = true };

        for (int idx = 0; idx < types.Count; idx++)
        {
            if (idx % shards != shard) continue;
            var hash = types[idx].Name.Substring(2);
            if (done.Contains(hash)) continue;
            File.WriteAllText(current, hash);
            var method = types[idx].GetMethod("Run");
            var cap = new CappedWriter();
            string status = "ok";
            Console.SetOut(cap);
            Console.SetIn(TextReader.Null);
            var t = new Thread(() =>
            {
                CultureInfo.CurrentCulture = en;
                CultureInfo.CurrentUICulture = en;
                try { ((Task)method.Invoke(null, null)).GetAwaiter().GetResult(); }
                catch { status = "ex"; }
            }) { IsBackground = true };
            t.Start();
            bool finished = t.Join(TimeoutMs);
            Console.SetOut(realOut);
            if (!finished) status = "timeout";
            sink.WriteLine(JsonSerializer.Serialize(new { h = hash, status, @out = cap.ToString() }));
            if (!finished) return 3; // the thread cannot be stopped; the driver restarts us
            if (++n % 500 == 0) Console.Error.WriteLine($"shard {shard}: {n}");
        }
        File.Delete(current);
        // A snippet can end the process with exit code 0 (VB's `End`); only this file proves we finished.
        File.WriteAllText(results + ".done", "");
        return 0;
    }

    static Dictionary<string, string> Load(string path)
    {
        var d = new Dictionary<string, string>();
        foreach (var l in File.ReadLines(path))
        {
            using var doc = JsonDocument.Parse(l);
            if (doc.RootElement.GetProperty("status").GetString() == "ok")
                d[doc.RootElement.GetProperty("h").GetString()] = doc.RootElement.GetProperty("out").GetString();
        }
        return d;
    }

    static int Merge(string data, string a, string b, string blocks = null)
    {
        var ra = Load(a); var rb = Load(b);
        if (blocks != null)
        {
            // Results cached from older runs may belong to blocks that no longer exist.
            var current = new HashSet<string>();
            foreach (var l in File.ReadLines(blocks))
                using (var doc = JsonDocument.Parse(l)) current.Add(doc.RootElement.GetProperty("h").GetString());
            ra = ra.Where(k => current.Contains(k.Key)).ToDictionary(k => k.Key, k => k.Value);
        }
        var leaks = new[] { Environment.UserName, Environment.MachineName, Environment.CurrentDirectory,
            Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), Path.GetTempPath().TrimEnd('\\', '/'), AppContext.BaseDirectory.TrimEnd('\\', '/') }
            .Where(s => !string.IsNullOrWhiteSpace(s) && s.Length > 2).ToArray();
        int kept = 0, flaky = 0, empty = 0, big = 0, leak = 0;
        var outLines = new List<string>();
        foreach (var kv in ra.OrderBy(k => k.Key, StringComparer.Ordinal))
        {
            if (!rb.TryGetValue(kv.Key, out var other) || other != kv.Value) { flaky++; continue; }
            var text = kv.Value.Replace("\r\n", "\n").Replace("\r", "\n");
            var lines = text.TrimEnd('\n', ' ', '\t').Split('\n').Select(l => l.TrimEnd()).ToArray();
            text = string.Join("\n", lines);
            if (string.IsNullOrWhiteSpace(text)) { empty++; continue; }
            if (lines.Length > MaxOutputLines || text.Length > MaxOutputChars || text.Any(c => char.IsControl(c) && c != '\n' && c != '\t') || text.Contains('�')) { big++; continue; }
            if (leaks.Any(s => text.Contains(s, StringComparison.OrdinalIgnoreCase)) || Regex.IsMatch(text, @"[A-Za-z]:\\|/home/|/Users/")) { leak++; continue; }
            outLines.Add(JsonSerializer.Serialize(new { h = kv.Key, o = text }));
            kept++;
        }
        File.WriteAllText(data, string.Join("\n", outLines) + (outLines.Count > 0 ? "\n" : ""));
        Console.WriteLine($"kept {kept}; dropped {flaky} nondeterministic or missing in 2nd run, {empty} empty, {big} too long or odd, {leak} with local names");
        return 0;
    }
}

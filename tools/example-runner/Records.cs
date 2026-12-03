namespace ExampleRunner;

/// <summary>
/// One generated example block dumped by csdoc.
/// </summary>
internal sealed record BlockRecord(string Hash, string Code);

/// <summary>
/// What happened when one snippet ran.
/// </summary>
internal sealed record ResultRecord(string Hash, string Status, string Output)
{
    internal const string StatusOk = "ok";
    internal const string StatusException = "ex";
    internal const string StatusTimeout = "timeout";
    internal const string StatusCrash = "crash";

    internal bool IsOk
    {
        get
        {
            return Status == StatusOk;
        }
    }
}

using System.IO;
using System.Text;

namespace ExampleRunner;

/// <summary>
/// Captures console output in memory and throws once a snippet prints too much, so an endless
/// print loop cannot exhaust memory before its timeout.
/// </summary>
internal sealed class CappedWriter : TextWriter
{
    private const int MaximumCharacters = 65536;

    private readonly StringBuilder captured = new();

    /// <summary>
    /// The encoding reported to callers; nothing is encoded, text stays in memory.
    /// </summary>
    public override Encoding Encoding
    {
        get
        {
            return Encoding.UTF8;
        }
    }

    /// <summary>
    /// Captures one character.
    /// </summary>
    /// <exception cref="IOException">The output cap would be exceeded.</exception>
    public override void Write(char value)
    {
        EnsureRoomFor(1);
        captured.Append(value);
    }

    /// <summary>
    /// Captures a string, ignoring null. All console write methods end up here or in the
    /// character overload.
    /// </summary>
    /// <exception cref="IOException">The output cap would be exceeded.</exception>
    public override void Write(string value)
    {
        if (value == null)
        {
            return;
        }

        EnsureRoomFor(value.Length);
        captured.Append(value);
    }

    /// <summary>
    /// Everything captured so far.
    /// </summary>
    public override string ToString()
    {
        return captured.ToString();
    }

    private void EnsureRoomFor(int additionalCharacters)
    {
        if (captured.Length + additionalCharacters > MaximumCharacters)
        {
            throw new IOException("output cap");
        }
    }
}

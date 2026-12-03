//! C# keyword aliases for .NET types: `int` is `System.Int32`.
//!
//! The list comes from the C# language specification, not from the API docs, and never
//! changes. Signatures use it to link `int` to the `Int32` page, as learn.microsoft.com does.

const ALIASES: [(&str, &str); 17] = [
    ("bool", "System.Boolean"),
    ("byte", "System.Byte"),
    ("char", "System.Char"),
    ("decimal", "System.Decimal"),
    ("double", "System.Double"),
    ("float", "System.Single"),
    ("int", "System.Int32"),
    ("long", "System.Int64"),
    ("nint", "System.IntPtr"),
    ("nuint", "System.UIntPtr"),
    ("object", "System.Object"),
    ("sbyte", "System.SByte"),
    ("short", "System.Int16"),
    ("string", "System.String"),
    ("uint", "System.UInt32"),
    ("ulong", "System.UInt64"),
    ("ushort", "System.UInt16"),
];

/// The full type name behind a C# keyword alias, e.g. `int` -> `System.Int32`.
pub fn docid(alias: &str) -> Option<&'static str> {
    ALIASES
        .iter()
        .find(|(keyword, _)| *keyword == alias)
        .map(|(_, docid)| *docid)
}

/// Every alias with its full type name.
pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    ALIASES.iter().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_aliases() {
        assert_eq!(docid("int"), Some("System.Int32"));
        assert_eq!(docid("string"), Some("System.String"));
        assert_eq!(docid("Int32"), None);
        assert_eq!(docid("var"), None);
    }
}

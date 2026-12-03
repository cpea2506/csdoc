//! Item kinds, mirroring rustdoc's struct/enum/trait/fn split for C#.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TypeKind {
    Class,
    Struct,
    Interface,
    Enum,
    Delegate,
    Record,
}

impl TypeKind {
    pub const ALL: [TypeKind; 6] = [
        TypeKind::Class,
        TypeKind::Record,
        TypeKind::Struct,
        TypeKind::Interface,
        TypeKind::Enum,
        TypeKind::Delegate,
    ];

    /// Determine the kind from the C# signature, e.g. `public readonly struct Int32 : …`.
    pub fn from_signature(sig: &str, base: Option<&str>) -> TypeKind {
        // Drop leading attributes like `[System.Flags]`.
        let mut rest = sig.trim_start();

        while rest.starts_with('[') {
            match rest.find(']') {
                Some(close) => rest = rest[close + 1..].trim_start(),
                None => break,
            }
        }

        let head = rest.split(['<', ':', '(']).next().unwrap_or(rest);
        let words: Vec<&str> = head.split_whitespace().collect();
        let has_word = |word: &str| words.contains(&word);

        if has_word("interface") {
            TypeKind::Interface
        } else if has_word("enum") {
            TypeKind::Enum
        } else if has_word("delegate") {
            TypeKind::Delegate
        } else if has_word("record") && has_word("struct") {
            TypeKind::Struct
        } else if has_word("record") {
            TypeKind::Record
        } else if has_word("struct") {
            TypeKind::Struct
        } else if has_word("class") {
            TypeKind::Class
        } else {
            match base {
                Some("System.Enum") => TypeKind::Enum,
                Some("System.ValueType") => TypeKind::Struct,
                Some("System.MulticastDelegate" | "System.Delegate") => TypeKind::Delegate,
                _ => TypeKind::Class,
            }
        }
    }

    /// rustdoc's CSS class for this kind (drives link and heading colors in its themes):
    /// classes and structs are `struct`, interfaces `trait`, delegates `type`.
    pub fn rustdoc_class(self) -> &'static str {
        match self {
            TypeKind::Class | TypeKind::Struct | TypeKind::Record => "struct",
            TypeKind::Interface => "trait",
            TypeKind::Enum => "enum",
            TypeKind::Delegate => "type",
        }
    }

    /// Prefix used in file names: `class.List-1.html`.
    pub fn slug(self) -> &'static str {
        match self {
            TypeKind::Class => "class",
            TypeKind::Struct => "struct",
            TypeKind::Interface => "interface",
            TypeKind::Enum => "enum",
            TypeKind::Delegate => "delegate",
            TypeKind::Record => "record",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            TypeKind::Class => "Class",
            TypeKind::Struct => "Struct",
            TypeKind::Interface => "Interface",
            TypeKind::Enum => "Enum",
            TypeKind::Delegate => "Delegate",
            TypeKind::Record => "Record",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            TypeKind::Class => "Classes",
            TypeKind::Struct => "Structs",
            TypeKind::Interface => "Interfaces",
            TypeKind::Enum => "Enums",
            TypeKind::Delegate => "Delegates",
            TypeKind::Record => "Records",
        }
    }

    /// Section anchor id on namespace pages.
    pub fn section_id(self) -> &'static str {
        match self {
            TypeKind::Class => "classes",
            TypeKind::Struct => "structs",
            TypeKind::Interface => "interfaces",
            TypeKind::Enum => "enums",
            TypeKind::Delegate => "delegates",
            TypeKind::Record => "records",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MemberKind {
    Constructor,
    Field,
    Property,
    Method,
    Event,
    Operator,
}

impl MemberKind {
    pub const ALL: [MemberKind; 6] = [
        MemberKind::Constructor,
        MemberKind::Field,
        MemberKind::Property,
        MemberKind::Method,
        MemberKind::Event,
        MemberKind::Operator,
    ];

    pub fn from_ecma(member_type: &str, name: &str) -> MemberKind {
        match member_type {
            "Constructor" => MemberKind::Constructor,
            "Field" => MemberKind::Field,
            "Property" => MemberKind::Property,
            "Event" => MemberKind::Event,
            _ if name.starts_with("op_") => MemberKind::Operator,
            _ => MemberKind::Method,
        }
    }

    /// Anchor prefix, like rustdoc's `method.push`.
    pub fn anchor_prefix(self) -> &'static str {
        match self {
            MemberKind::Constructor => "ctor",
            MemberKind::Field => "field",
            MemberKind::Property => "prop",
            MemberKind::Method => "method",
            MemberKind::Event => "event",
            MemberKind::Operator => "op",
        }
    }

    pub fn plural(self) -> &'static str {
        match self {
            MemberKind::Constructor => "Constructors",
            MemberKind::Field => "Fields",
            MemberKind::Property => "Properties",
            MemberKind::Method => "Methods",
            MemberKind::Event => "Events",
            MemberKind::Operator => "Operators",
        }
    }

    pub fn section_id(self) -> &'static str {
        match self {
            MemberKind::Constructor => "constructors",
            MemberKind::Field => "fields",
            MemberKind::Property => "properties",
            MemberKind::Method => "methods",
            MemberKind::Event => "events",
            MemberKind::Operator => "operators",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_from_signatures() {
        assert_eq!(
            TypeKind::from_signature("public class List<T> : IList<T>", None),
            TypeKind::Class
        );
        assert_eq!(
            TypeKind::from_signature("public interface IEnumerable<out T> : IEnumerable", None),
            TypeKind::Interface
        );
        assert_eq!(
            TypeKind::from_signature("public enum DayOfWeek", Some("System.Enum")),
            TypeKind::Enum
        );
        assert_eq!(
            TypeKind::from_signature("[System.Flags]\npublic enum FileAccess", None),
            TypeKind::Enum
        );
        assert_eq!(
            TypeKind::from_signature("public delegate void Action();", None),
            TypeKind::Delegate
        );
        assert_eq!(
            TypeKind::from_signature("public readonly struct Int32 : IComparable<int>", None),
            TypeKind::Struct
        );
        assert_eq!(
            TypeKind::from_signature("public static class Enumerable", None),
            TypeKind::Class
        );
        assert_eq!(
            TypeKind::from_signature("public record Person(string Name)", None),
            TypeKind::Record
        );
        assert_eq!(
            TypeKind::from_signature("public readonly record struct P(int X)", None),
            TypeKind::Struct
        );
        assert_eq!(
            TypeKind::from_signature("", Some("System.MulticastDelegate")),
            TypeKind::Delegate
        );
    }

    #[test]
    fn member_kinds() {
        assert_eq!(
            MemberKind::from_ecma("Method", "op_Addition"),
            MemberKind::Operator
        );
        assert_eq!(MemberKind::from_ecma("Method", "Add"), MemberKind::Method);
        assert_eq!(
            MemberKind::from_ecma("Constructor", ".ctor"),
            MemberKind::Constructor
        );
    }
}
